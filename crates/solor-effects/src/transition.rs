//! Built-in GPU WGSL and CPU-parity effects for [`solor::SnapshotTransition`].
//!
//! Each effect produces a [`SnapshotTransitionSpec`] carrying both a WGSL [`LayerShader`]
//! (compatible with `solor-render-gpu`) and a matching [`CpuLayerPair`] pixel compositor
//! (compatible with `solor-render-cpu`).
use std::{sync::OnceLock, time::Duration};

mod page_curl;
pub use page_curl::{
    PageCurl, PageCurlBack, PageCurlDirection, PageCurlHandle, PageCurlLayout, PageCurlPose,
};
mod page_flip;
pub use page_flip::{PageFlip, PageFlipAxis, PageFlipDirection};
mod page_slide;
pub use page_slide::{page_slide, page_slide_with_radius};

use solor::{CpuLayerPair, FilterRegion, LayerShader, SnapshotTransitionSpec, ease_out_cubic};

const CIRCULAR_REVEAL_WGSL: &str = include_str!("transition/circular_reveal.wgsl");
const WAVE_REVEAL_WGSL: &str = include_str!("transition/wave_reveal.wgsl");
const DIRECTIONAL_WIPE_WGSL: &str = include_str!("transition/directional_wipe.wgsl");
const CROSSFADE_WGSL: &str = include_str!("transition/crossfade.wgsl");
const PORTAL_ZOOM_WGSL: &str = include_str!("transition/portal_zoom.wgsl");
const BLINDS_WIPE_WGSL: &str = include_str!("transition/blinds_wipe.wgsl");

#[inline]
fn mix_premul(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let inv = 1.0 - t;
    [
        (f32::from(a[0]) * inv + f32::from(b[0]) * t + 0.5) as u8,
        (f32::from(a[1]) * inv + f32::from(b[1]) * t + 0.5) as u8,
        (f32::from(a[2]) * inv + f32::from(b[2]) * t + 0.5) as u8,
        (f32::from(a[3]) * inv + f32::from(b[3]) * t + 0.5) as u8,
    ]
}

/// Computes conservative `[outer_l, inner_l, inner_r, outer_r]` column splits on a scanline for
/// concentric rings `(inner, outer)` around `ox`. Columns outside `[outer_l, outer_r)` satisfy
/// `dist >= outer`; columns inside `[inner_l, inner_r)` satisfy `dist <= inner`.
#[inline]
fn radial_row_spans(
    ox: f32,
    off_x: f32,
    scale: f32,
    ew: usize,
    dy2: f32,
    inner: f32,
    outer: f32,
) -> (usize, usize, usize, usize) {
    let outer_sq = outer * outer;
    if outer <= 0.0 || dy2 >= outer_sq {
        return (0, 0, 0, 0);
    }
    let outer_half = (outer_sq - dy2).sqrt();
    let ol = (((ox - outer_half) * scale - off_x - 0.5).floor() as isize - 1).clamp(0, ew as isize)
        as usize;
    let or = (((ox + outer_half) * scale - off_x - 0.5).ceil() as isize + 1)
        .clamp(ol as isize, ew as isize) as usize;
    let inner_sq = inner * inner;
    if inner <= 0.0 || dy2 >= inner_sq {
        return (ol, ol, ol, or);
    }
    let inner_half = (inner_sq - dy2).sqrt();
    let il = (((ox - inner_half) * scale - off_x - 0.5).ceil() as isize + 1)
        .clamp(ol as isize, or as isize) as usize;
    let ir = (((ox + inner_half) * scale - off_x - 0.5).floor() as isize - 1)
        .clamp(il as isize, or as isize) as usize;
    (ol, il, ir, or)
}

fn cpu_circular_reveal(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let progress = params[0].clamp(0.0, 1.0);
    if progress <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let ox = params[1] * w;
    let oy = params[2] * h;
    let feather = params[3].max(1.0);
    let max_dx = ox.max(w - ox);
    let max_dy = oy.max(h - oy);
    let max_r = max_dx.hypot(max_dy);
    let radius = progress * (max_r + feather) - feather * 0.5;
    let edge0 = radius - feather * 0.5;
    let edge1 = radius + feather * 0.5;
    let inv_feather = 1.0 / (edge1 - edge0).max(1e-6);

    let scale = region.scale.0 as f32;
    let inv_scale = 1.0 / scale;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;

    for y in 0..eh {
        let dy = (off_y + y as f32 + 0.5) * inv_scale - oy;
        let dy2 = dy * dy;
        let row = y * ew;
        let f_row = &first[row..row + ew];
        let s_row = &second[row..row + ew];
        let o_row = &mut out[row..row + ew];
        let (ol, il, ir, or) = radial_row_spans(ox, off_x, scale, ew, dy2, edge0, edge1);
        if ol == or {
            o_row.copy_from_slice(f_row);
            continue;
        }
        if ol > 0 {
            o_row[..ol].copy_from_slice(&f_row[..ol]);
        }
        if ir > il {
            o_row[il..ir].copy_from_slice(&s_row[il..ir]);
        }
        if or < ew {
            o_row[or..].copy_from_slice(&f_row[or..]);
        }
        for span in [ol..il, ir..or] {
            for x in span {
                let dx = (off_x + x as f32 + 0.5) * inv_scale - ox;
                let dist = (dx * dx + dy2).sqrt();
                if dist <= edge0 {
                    o_row[x] = s_row[x];
                } else if dist >= edge1 {
                    o_row[x] = f_row[x];
                } else {
                    let t = (dist - edge0) * inv_feather;
                    let mask = 1.0 - t * t * (3.0 - 2.0 * t);
                    o_row[x] = mix_premul(f_row[x], s_row[x], mask);
                }
            }
        }
    }
}

fn cpu_wave_reveal(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let progress = params[0].clamp(0.0, 1.0);
    if progress <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let ox = params[1] * w;
    let oy = params[2] * h;
    let amp = params[3].max(0.0) * (progress * std::f32::consts::PI).sin();
    let feather = 28.0_f32;
    let half_feather = feather * 0.5;
    let inv_feather = 1.0 / feather;
    let max_dx = ox.max(w - ox);
    let max_dy = oy.max(h - oy);
    let max_r = max_dx.hypot(max_dy) + amp;
    let radius = progress * (max_r + feather) - half_feather;
    let phase = progress * std::f32::consts::TAU;
    let inner = radius - amp - half_feather;
    let outer = radius + amp + half_feather;

    let scale = region.scale.0 as f32;
    let inv_scale = 1.0 / scale;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;

    for y in 0..eh {
        let dy = (off_y + y as f32 + 0.5) * inv_scale - oy;
        let dy2 = dy * dy;
        let row = y * ew;
        let f_row = &first[row..row + ew];
        let s_row = &second[row..row + ew];
        let o_row = &mut out[row..row + ew];
        let (ol, il, ir, or) = radial_row_spans(ox, off_x, scale, ew, dy2, inner, outer);
        if ol == or {
            o_row.copy_from_slice(f_row);
            continue;
        }
        if ol > 0 {
            o_row[..ol].copy_from_slice(&f_row[..ol]);
        }
        if ir > il {
            o_row[il..ir].copy_from_slice(&s_row[il..ir]);
        }
        if or < ew {
            o_row[or..].copy_from_slice(&f_row[or..]);
        }
        for span in [ol..il, ir..or] {
            for x in span {
                let dx = (off_x + x as f32 + 0.5) * inv_scale - ox;
                let dist = (dx * dx + dy2).sqrt();
                let theta = dy.atan2(dx);
                let wave = (theta * 9.0 + phase).sin() * amp;
                let r = radius + wave;
                let e0 = r - half_feather;
                let e1 = r + half_feather;
                if dist <= e0 {
                    o_row[x] = s_row[x];
                } else if dist >= e1 {
                    o_row[x] = f_row[x];
                } else {
                    let t = (dist - e0) * inv_feather;
                    let mask = 1.0 - t * t * (3.0 - 2.0 * t);
                    o_row[x] = mix_premul(f_row[x], s_row[x], mask);
                }
            }
        }
    }
}

fn cpu_directional_wipe(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let progress = params[0].clamp(0.0, 1.0);
    if progress <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let angle = params[1];
    let feather = params[2].max(0.002);
    let (sin_a, cos_a) = angle.sin_cos();
    let span = (cos_a.abs() + sin_a.abs()).max(0.001);
    let inv_span = 1.0 / span;
    let edge = progress * (1.0 + feather) - feather * 0.5;
    let edge0 = edge - feather * 0.5;
    let edge1 = edge + feather * 0.5;
    let inv_feather = 1.0 / (edge1 - edge0).max(1e-6);

    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let inv_scale = 1.0 / region.scale.0 as f32;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;

    let dproj = (inv_scale / w) * cos_a * inv_span;
    let u0 = ((off_x + 0.5) * inv_scale / w) - 0.5;
    let base_x = u0 * cos_a * inv_span + 0.5;

    for y in 0..eh {
        let v = ((off_y + y as f32 + 0.5) * inv_scale / h) - 0.5;
        let proj0 = base_x + v * sin_a * inv_span;
        let row = y * ew;
        let f_row = &first[row..row + ew];
        let s_row = &second[row..row + ew];
        let o_row = &mut out[row..row + ew];

        if dproj.abs() < 1e-7 {
            if proj0 <= edge0 {
                o_row.copy_from_slice(s_row);
            } else if proj0 >= edge1 {
                o_row.copy_from_slice(f_row);
            } else {
                let t = (proj0 - edge0) * inv_feather;
                let mask = 1.0 - t * t * (3.0 - 2.0 * t);
                for x in 0..ew {
                    o_row[x] = mix_premul(f_row[x], s_row[x], mask);
                }
            }
            continue;
        }

        let x_e0 = (edge0 - proj0) / dproj;
        let x_e1 = (edge1 - proj0) / dproj;
        if dproj > 0.0 {
            let b0 = (x_e0.floor() as isize).clamp(0, ew as isize) as usize;
            let b1 = (x_e1.ceil() as isize + 1).clamp(b0 as isize, ew as isize) as usize;
            if b0 > 0 {
                o_row[..b0].copy_from_slice(&s_row[..b0]);
            }
            if b1 < ew {
                o_row[b1..].copy_from_slice(&f_row[b1..]);
            }
            for x in b0..b1 {
                let proj = proj0 + x as f32 * dproj;
                if proj <= edge0 {
                    o_row[x] = s_row[x];
                } else if proj >= edge1 {
                    o_row[x] = f_row[x];
                } else {
                    let t = (proj - edge0) * inv_feather;
                    let mask = 1.0 - t * t * (3.0 - 2.0 * t);
                    o_row[x] = mix_premul(f_row[x], s_row[x], mask);
                }
            }
        } else {
            let b1 = (x_e1.floor() as isize).clamp(0, ew as isize) as usize;
            let b0 = (x_e0.ceil() as isize + 1).clamp(b1 as isize, ew as isize) as usize;
            if b1 > 0 {
                o_row[..b1].copy_from_slice(&f_row[..b1]);
            }
            if b0 < ew {
                o_row[b0..].copy_from_slice(&s_row[b0..]);
            }
            for x in b1..b0 {
                let proj = proj0 + x as f32 * dproj;
                if proj <= edge0 {
                    o_row[x] = s_row[x];
                } else if proj >= edge1 {
                    o_row[x] = f_row[x];
                } else {
                    let t = (proj - edge0) * inv_feather;
                    let mask = 1.0 - t * t * (3.0 - 2.0 * t);
                    o_row[x] = mix_premul(f_row[x], s_row[x], mask);
                }
            }
        }
    }
}

#[inline]
fn blend_crossfade_chunk(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    wa: u32,
    wb: u32,
) {
    for ((&a, &b), dst) in first.iter().zip(second.iter()).zip(out.iter_mut()) {
        // SWAR 2x16-bit packed blend for (R, B) and (G, A) channels simultaneously.
        let pa = u32::from_ne_bytes(a);
        let pb = u32::from_ne_bytes(b);
        let rb = ((pa & 0x00ff_00ff) * wa + (pb & 0x00ff_00ff) * wb + 0x0080_0080) >> 8;
        let ga = (((pa >> 8) & 0x00ff_00ff) * wa + ((pb >> 8) & 0x00ff_00ff) * wb + 0x0080_0080)
            & 0xff00_ff00;
        *dst = ((rb & 0x00ff_00ff) | ga).to_ne_bytes();
    }
}

fn cpu_crossfade(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    _region: FilterRegion,
    params: [f32; 4],
) {
    let t = params[0].clamp(0.0, 1.0);
    if t <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if t >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let wb = (t * 256.0 + 0.5) as u32;
    let wa = 256 - wb;
    const PARALLEL_THRESHOLD: usize = 262_144;
    let len = out.len();
    if len >= PARALLEL_THRESHOLD {
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8);
        if workers > 1 {
            let chunk = len.div_ceil(workers);
            std::thread::scope(|scope| {
                for ((f, s), o) in first
                    .chunks(chunk)
                    .zip(second.chunks(chunk))
                    .zip(out.chunks_mut(chunk))
                {
                    scope.spawn(move || blend_crossfade_chunk(f, s, o, wa, wb));
                }
            });
            return;
        }
    }
    blend_crossfade_chunk(first, second, out, wa, wb);
}

#[inline]
fn sample_clamped(buf: &[[u8; 4]], width: usize, height: usize, sx: f32, sy: f32) -> [u8; 4] {
    let max_x = width.saturating_sub(1) as f32;
    let max_y = height.saturating_sub(1) as f32;
    let rgba = crate::sampling::linear(
        buf,
        width,
        height,
        sx.clamp(0.0, max_x),
        sy.clamp(0.0, max_y),
    );
    [
        rgba[0].round().clamp(0.0, 255.0) as u8,
        rgba[1].round().clamp(0.0, 255.0) as u8,
        rgba[2].round().clamp(0.0, 255.0) as u8,
        rgba[3].round().clamp(0.0, 255.0) as u8,
    ]
}

fn cpu_portal_zoom(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let progress = params[0].clamp(0.0, 1.0);
    if progress <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let ox = params[1] * w;
    let oy = params[2] * h;
    let strength = params[3].max(0.0);
    let feather = 44.0_f32;
    let half_feather = feather * 0.5;
    let inv_feather = 1.0 / feather;
    let max_dx = ox.max(w - ox);
    let max_dy = oy.max(h - oy);
    let max_r = max_dx.hypot(max_dy);
    let radius = progress * (max_r + half_feather);
    let edge0 = radius - half_feather;
    let edge1 = radius + half_feather;
    let pulse = (progress * std::f32::consts::PI).sin() * strength;
    let ring_margin = if pulse > 0.05 {
        34.0 * (pulse / 0.05).ln().sqrt() + 1.0
    } else {
        0.0
    };
    let margin = ring_margin.max(half_feather);
    let inner = radius - margin;
    let outer = radius + margin;

    let scale = region.scale.0 as f32;
    let inv_scale = 1.0 / scale;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;

    for y in 0..eh {
        let dy = (off_y + y as f32 + 0.5) * inv_scale - oy;
        let dy2 = dy * dy;
        let row = y * ew;
        let f_row = &first[row..row + ew];
        let s_row = &second[row..row + ew];
        let o_row = &mut out[row..row + ew];
        let (ol, il, ir, or) = radial_row_spans(ox, off_x, scale, ew, dy2, inner, outer);
        if ol == or {
            o_row.copy_from_slice(f_row);
            continue;
        }
        if ol > 0 {
            o_row[..ol].copy_from_slice(&f_row[..ol]);
        }
        if ir > il {
            o_row[il..ir].copy_from_slice(&s_row[il..ir]);
        }
        if or < ew {
            o_row[or..].copy_from_slice(&f_row[or..]);
        }
        let px_y = y as f32;
        for span in [ol..il, ir..or] {
            for x in span {
                let dx = (off_x + x as f32 + 0.5) * inv_scale - ox;
                let dist = (dx * dx + dy2).sqrt();
                let band = (dist - radius) * (1.0 / 34.0);
                let ring_px = (-(band * band)).exp() * pulse;
                let mask = if dist <= edge0 {
                    1.0
                } else if dist >= edge1 {
                    0.0
                } else {
                    let t = (dist - edge0) * inv_feather;
                    1.0 - t * t * (3.0 - 2.0 * t)
                };
                if ring_px < 0.05 {
                    o_row[x] = mix_premul(f_row[x], s_row[x], mask);
                    continue;
                }
                let (dir_x, dir_y) = if dist > 0.001 {
                    (dx / dist, dy / dist)
                } else {
                    (1.0, 0.0)
                };
                let px_x = x as f32;
                let ring_dev = ring_px * scale;
                let old_col = if mask >= 1.0 {
                    [0; 4]
                } else {
                    sample_clamped(
                        first,
                        ew,
                        eh,
                        px_x + dir_x * ring_dev * 0.65,
                        px_y + dir_y * ring_dev * 0.65,
                    )
                };
                let new_col = if mask <= 0.0 {
                    [0; 4]
                } else {
                    let new_x = px_x - dir_x * ring_dev * 0.85;
                    let new_y = px_y - dir_y * ring_dev * 0.85;
                    let shift_x = dir_x * ring_dev * 0.45;
                    let shift_y = dir_y * ring_dev * 0.45;
                    let new_r = sample_clamped(second, ew, eh, new_x + shift_x, new_y + shift_y);
                    let new_g = sample_clamped(second, ew, eh, new_x, new_y);
                    let new_b = sample_clamped(second, ew, eh, new_x - shift_x, new_y - shift_y);
                    [new_r[0], new_g[1], new_b[2], new_g[3]]
                };
                o_row[x] = mix_premul(old_col, new_col, mask);
            }
        }
    }
}

fn cpu_blinds_wipe(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let progress = params[0].clamp(0.0, 1.0);
    if progress <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let slats_u = params[1].round().clamp(2.0, 64.0) as usize;
    let slats = slats_u as f32;
    let angle = params[2];
    let feather = params[3].max(0.005);
    let half_feather = feather * 0.5;
    let inv_feather = 1.0 / feather;
    let (sin_a, cos_a) = angle.sin_cos();
    let span = (cos_a.abs() + sin_a.abs()).max(0.001);
    let inv_span = 1.0 / span;
    let denom = (slats - 1.0).max(1.0);

    // Precompute per-slat reveal edges once per frame instead of per pixel.
    let mut slat_edges = [(0.0_f32, 0.0_f32); 64];
    for (cell, slot) in slat_edges.iter_mut().take(slats_u).enumerate() {
        let delay = (cell as f32 / denom) * 0.45;
        let slat_t = ((progress - delay) / 0.55).clamp(0.0, 1.0);
        let edge = slat_t * (1.0 + feather) - half_feather;
        *slot = (edge - half_feather, edge + half_feather);
    }

    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let inv_scale = 1.0 / region.scale.0 as f32;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;

    let dscaled = (inv_scale / w) * cos_a * inv_span * slats;
    let u0 = ((off_x + 0.5) * inv_scale / w) - 0.5;
    let base_x = (u0 * cos_a * inv_span + 0.5) * slats;
    let max_scaled = slats * 0.9999;

    for y in 0..eh {
        let v = ((off_y + y as f32 + 0.5) * inv_scale / h) - 0.5;
        let mut scaled = base_x + v * sin_a * inv_span * slats;
        let row = y * ew;
        let f_row = &first[row..row + ew];
        let s_row = &second[row..row + ew];
        let o_row = &mut out[row..row + ew];
        for x in 0..ew {
            let clamped = scaled.clamp(0.0, max_scaled);
            let cell = clamped as usize;
            let local = clamped - cell as f32;
            let (e0, e1) = slat_edges[cell];
            if local <= e0 {
                o_row[x] = s_row[x];
            } else if local >= e1 {
                o_row[x] = f_row[x];
            } else {
                let t = (local - e0) * inv_feather;
                let mask = 1.0 - t * t * (3.0 - 2.0 * t);
                o_row[x] = mix_premul(f_row[x], s_row[x], mask);
            }
            scaled += dscaled;
        }
    }
}

/// Telegram-style circular reveal expanding from a normalized trigger point `(origin_x, origin_y)`.
#[derive(Clone, Copy, Debug)]
pub struct CircularReveal {
    /// Total animation duration (default `420ms`).
    pub duration: Duration,
    /// Normalized trigger origin `(x, y)` in `0.0..=1.0` (default `[0.5, 0.5]`).
    pub origin: [f32; 2],
    /// Soft feathered edge width in logical pixels (default `36.0`).
    pub feather: f32,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for CircularReveal {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(420),
            origin: [0.5, 0.5],
            feather: 36.0,
            easing: ease_out_cubic,
        }
    }
}

impl CircularReveal {
    /// Creates a circular reveal with default timing and centered origin.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the normalized reveal origin `(x, y)` in `0.0..=1.0`.
    pub fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin = [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)];
        self
    }

    /// Sets the feathered edge width in logical pixels.
    pub fn feather(mut self, feather_px: f32) -> Self {
        self.feather = feather_px.max(1.0);
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for circular reveal.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(CIRCULAR_REVEAL_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`] ready for [`solor::SnapshotTransition::start`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_circular_reveal))
            .easing(self.easing)
            .params([self.origin[0], self.origin[1], self.feather])
    }
}

impl From<CircularReveal> for SnapshotTransitionSpec {
    fn from(effect: CircularReveal) -> Self {
        effect.into_spec()
    }
}

/// Circular reveal with an organic sinusoidal liquid-wave frontier.
#[derive(Clone, Copy, Debug)]
pub struct WaveReveal {
    /// Total animation duration (default `480ms`).
    pub duration: Duration,
    /// Normalized trigger origin `(x, y)` in `0.0..=1.0` (default `[0.5, 0.5]`).
    pub origin: [f32; 2],
    /// Peak radial ripple amplitude in logical pixels (default `18.0`).
    pub amplitude: f32,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for WaveReveal {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(480),
            origin: [0.5, 0.5],
            amplitude: 18.0,
            easing: ease_out_cubic,
        }
    }
}

impl WaveReveal {
    /// Creates a wave reveal with default timing and centered origin.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the normalized reveal origin `(x, y)` in `0.0..=1.0`.
    pub fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin = [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)];
        self
    }

    /// Sets the peak ripple amplitude in logical pixels.
    pub fn amplitude(mut self, amplitude_px: f32) -> Self {
        self.amplitude = amplitude_px.max(0.0);
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for wave reveal.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(WAVE_REVEAL_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_wave_reveal))
            .easing(self.easing)
            .params([self.origin[0], self.origin[1], self.amplitude])
    }
}

impl From<WaveReveal> for SnapshotTransitionSpec {
    fn from(effect: WaveReveal) -> Self {
        effect.into_spec()
    }
}

/// Angled linear wipe across the subtree with a soft feathered edge.
#[derive(Clone, Copy, Debug)]
pub struct DirectionalWipe {
    /// Total animation duration (default `380ms`).
    pub duration: Duration,
    /// Sweep angle in radians (`0.0` = left-to-right, default `0.52` ~ 30 degrees).
    pub angle: f32,
    /// Normalized soft edge width as a fraction of the diagonal (default `0.16`).
    pub feather: f32,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for DirectionalWipe {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(380),
            angle: 0.52,
            feather: 0.16,
            easing: ease_out_cubic,
        }
    }
}

impl DirectionalWipe {
    /// Creates a diagonal directional wipe with default angle and duration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the sweep angle in radians (`0.0` = left-to-right, `FRAC_PI_2` = top-to-bottom).
    pub fn angle(mut self, radians: f32) -> Self {
        self.angle = radians;
        self
    }

    /// Sets the normalized soft edge width (`0.002..=1.0`).
    pub fn feather(mut self, fraction: f32) -> Self {
        self.feather = fraction.clamp(0.002, 1.0);
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for directional wipe.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(DIRECTIONAL_WIPE_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_directional_wipe))
            .easing(self.easing)
            .params([self.angle, self.feather, 0.0])
    }
}

impl From<DirectionalWipe> for SnapshotTransitionSpec {
    fn from(effect: DirectionalWipe) -> Self {
        effect.into_spec()
    }
}

/// Synchronized full-subtree cross-fade dissolve.
#[derive(Clone, Copy, Debug)]
pub struct CrossFade {
    /// Total animation duration (default `280ms`).
    pub duration: Duration,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for CrossFade {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(280),
            easing: ease_out_cubic,
        }
    }
}

impl CrossFade {
    /// Creates a synchronized cross-fade with default duration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for cross-fade.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(CROSSFADE_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_crossfade))
            .easing(self.easing)
            .params([0.0, 0.0, 0.0])
    }
}

impl From<CrossFade> for SnapshotTransitionSpec {
    fn from(effect: CrossFade) -> Self {
        effect.into_spec()
    }
}

/// Radial portal reveal combining refractive UV lensing and chromatic RGB dispersion along the
/// expanding frontier.
#[derive(Clone, Copy, Debug)]
pub struct PortalZoom {
    /// Total animation duration (default `480ms`).
    pub duration: Duration,
    /// Normalized portal origin `(x, y)` in `0.0..=1.0` (default `[0.5, 0.5]`).
    pub origin: [f32; 2],
    /// Peak radial UV warp and chromatic shift strength in logical pixels (default `18.0`).
    pub strength: f32,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for PortalZoom {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(480),
            origin: [0.5, 0.5],
            strength: 18.0,
            easing: ease_out_cubic,
        }
    }
}

impl PortalZoom {
    /// Creates a portal zoom reveal with default timing and centered origin.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the normalized portal origin `(x, y)` in `0.0..=1.0`.
    pub fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin = [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)];
        self
    }

    /// Sets the peak UV lens warp and chromatic shift strength in logical pixels.
    pub fn strength(mut self, strength_px: f32) -> Self {
        self.strength = strength_px.max(0.0);
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for portal zoom reveal.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(PORTAL_ZOOM_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_portal_zoom))
            .easing(self.easing)
            .params([self.origin[0], self.origin[1], self.strength])
    }
}

impl From<PortalZoom> for SnapshotTransitionSpec {
    fn from(effect: PortalZoom) -> Self {
        effect.into_spec()
    }
}

/// Staggered Venetian-blinds wipe revealing the updated subtree across louvered slats.
#[derive(Clone, Copy, Debug)]
pub struct BlindsWipe {
    /// Total animation duration (default `460ms`).
    pub duration: Duration,
    /// Number of parallel slats across the viewport (default `10`).
    pub slats: u32,
    /// Wipe direction angle in radians (default `0.25`, slight diagonal tilt).
    pub angle: f32,
    /// Normalized soft edge width within each slat (default `0.04`).
    pub feather: f32,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for BlindsWipe {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(460),
            slats: 10,
            angle: 0.25,
            feather: 0.04,
            easing: ease_out_cubic,
        }
    }
}

impl BlindsWipe {
    /// Creates a louvered blinds wipe with default slat count and slight tilt.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the number of slats (clamped to `2..=64`).
    pub fn slats(mut self, slats: u32) -> Self {
        self.slats = slats.clamp(2, 64);
        self
    }

    /// Sets the wipe angle in radians.
    pub fn angle(mut self, radians: f32) -> Self {
        self.angle = radians;
        self
    }

    /// Sets the normalized feather width inside each slat.
    pub fn feather(mut self, feather: f32) -> Self {
        self.feather = feather.clamp(0.005, 0.5);
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for blinds wipe.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(BLINDS_WIPE_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_blinds_wipe))
            .easing(self.easing)
            .params([self.slats as f32, self.angle, self.feather])
    }
}

impl From<BlindsWipe> for SnapshotTransitionSpec {
    fn from(effect: BlindsWipe) -> Self {
        effect.into_spec()
    }
}

/// Named presets for building a [`SnapshotTransitionSpec`] from an interactive selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransitionPreset {
    /// Expanding circular reveal from the trigger origin.
    #[default]
    CircularReveal,
    /// Expanding liquid-wave circular reveal from the trigger origin.
    WaveReveal,
    /// Radial portal reveal with refractive UV warp and chromatic dispersion.
    PortalZoom,
    /// Staggered louvered Venetian-blinds wipe.
    BlindsWipe,
    /// Diagonal feathered wipe across the view.
    DirectionalWipe,
    /// Synchronized full-frame cross-fade.
    CrossFade,
    /// Immediate cut without snapshot animation.
    Instant,
}

impl TransitionPreset {
    /// Builds a [`SnapshotTransitionSpec`] for this preset anchored at `origin` (`0.0..=1.0`).
    pub fn into_spec(self, origin: [f32; 2]) -> SnapshotTransitionSpec {
        match self {
            Self::CircularReveal => CircularReveal::new()
                .origin(origin[0], origin[1])
                .into_spec(),
            Self::WaveReveal => WaveReveal::new().origin(origin[0], origin[1]).into_spec(),
            Self::PortalZoom => PortalZoom::new().origin(origin[0], origin[1]).into_spec(),
            Self::BlindsWipe => BlindsWipe::new().into_spec(),
            Self::DirectionalWipe => DirectionalWipe::new().into_spec(),
            Self::CrossFade => CrossFade::new().into_spec(),
            Self::Instant => CrossFade::new().duration(Duration::ZERO).into_spec(),
        }
    }
}
