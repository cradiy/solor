use solor::FilterRegion;

use super::blur::with_scratch;
use super::sample::{sd_round_box_with_grad, smoothstep};

#[inline]
fn sample_linear_transparent(
    src: &[[u8; 4]],
    width: usize,
    height: usize,
    x: f32,
    y: f32,
) -> [f32; 4] {
    let w = width as f32;
    let h = height as f32;
    let wx = (x + 0.5).min(w - x + 0.5).clamp(0.0, 1.0);
    let wy = (y + 0.5).min(h - y + 0.5).clamp(0.0, 1.0);
    let weight = wx * wy;
    if weight <= 0.0 {
        return [0.0; 4];
    }
    let cx = x.clamp(0.0, (width.saturating_sub(1)) as f32);
    let cy = y.clamp(0.0, (height.saturating_sub(1)) as f32);
    let x0 = cx as usize;
    let y0 = cy as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = cx - x0 as f32;
    let fy = cy - y0 as f32;
    let ifx = 1.0 - fx;
    let ify = 1.0 - fy;
    let w00 = ifx * ify;
    let w10 = fx * ify;
    let w01 = ifx * fy;
    let w11 = fx * fy;
    let p00 = src[y0 * width + x0];
    let p10 = src[y0 * width + x1];
    let p01 = src[y1 * width + x0];
    let p11 = src[y1 * width + x1];
    let s = weight * (1.0 / 255.0);
    [
        (f32::from(p00[0]) * w00
            + f32::from(p10[0]) * w10
            + f32::from(p01[0]) * w01
            + f32::from(p11[0]) * w11)
            * s,
        (f32::from(p00[1]) * w00
            + f32::from(p10[1]) * w10
            + f32::from(p01[1]) * w01
            + f32::from(p11[1]) * w11)
            * s,
        (f32::from(p00[2]) * w00
            + f32::from(p10[2]) * w10
            + f32::from(p01[2]) * w01
            + f32::from(p11[2]) * w11)
            * s,
        (f32::from(p00[3]) * w00
            + f32::from(p10[3]) * w10
            + f32::from(p01[3]) * w01
            + f32::from(p11[3]) * w11)
            * s,
    ]
}

pub(crate) fn apply_cutout(pixels: &mut [[u8; 4]], region: FilterRegion, params: [f32; 4]) {
    let width = region.extent.width as usize;
    let height = region.extent.height as usize;
    if width == 0 || height == 0 || pixels.len() != width * height {
        return;
    }
    let hw = params[2];
    let s_idx = (params[3].max(0.0) / 1024.0).floor();
    let hh = (params[3] - s_idx * 1024.0).max(0.0);
    if hw <= 0.5 || hh <= 0.5 {
        return;
    }
    let cx = params[0];
    let cy = params[1];
    let cap_stretch = (1.0 + s_idx * 0.01).clamp(1.0, 2.0);
    let inv_stretch = 1.0 / cap_stretch;
    let half_iso = [hw * inv_stretch, hh];
    let max_r = half_iso[0].min(half_iso[1]);
    let scale = (region.scale.0 as f32).max(1e-3);
    let inv_scale = 1.0 / scale;
    let px_size = inv_scale.max(0.001);
    let off_x = region.offset[0] as f32 + 0.5;
    let off_y = region.offset[1] as f32 + 0.5;

    let x_min = (((cx - hw - 2.0) * scale - off_x).floor().max(0.0) as usize).min(width);
    let x_max = (((cx + hw + 2.0) * scale - off_x).ceil().max(0.0) as usize).min(width);
    let y_min = (((cy - hh - 2.0) * scale - off_y).floor().max(0.0) as usize).min(height);
    let y_max = (((cy + hh + 2.0) * scale - off_y).ceil().max(0.0) as usize).min(height);
    if x_min >= x_max || y_min >= y_max {
        return;
    }

    for y in y_min..y_max {
        let pos_y = (y as f32 + off_y) * inv_scale - cy;
        let row = &mut pixels[y * width..(y + 1) * width];
        for (x_off, px_out) in row[x_min..x_max].iter_mut().enumerate() {
            if px_out[3] == 0 {
                continue;
            }
            let x = x_min + x_off;
            let pos_x = (x as f32 + off_x) * inv_scale - cx;
            let (d_iso, gx_iso, gy_iso) =
                sd_round_box_with_grad(pos_x * inv_stretch, pos_y, half_iso[0], half_iso[1], max_r);
            let gx_phys = gx_iso * inv_stretch;
            let dist = d_iso / (gx_phys * gx_phys + gy_iso * gy_iso).sqrt().max(1e-4);
            let keep = (0.5 + (dist + 0.30) / px_size).clamp(0.0, 1.0);
            if keep < 0.999 {
                if keep <= 0.001 {
                    *px_out = [0; 4];
                } else {
                    for c in px_out.iter_mut() {
                        *c = (f32::from(*c) * keep).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

pub(crate) fn apply_content(pixels: &mut [[u8; 4]], region: FilterRegion, params: [f32; 4]) {
    let width = region.extent.width as usize;
    let height = region.extent.height as usize;
    if width == 0 || height == 0 || pixels.len() != width * height {
        return;
    }
    let cap_stretch = params[0].max(1.0).clamp(1.0, 2.0);
    let bevel = params[1].max(0.0);
    let refract = params[2].max(0.0);
    let dark = params[3] < 0.0;
    let disp = params[3].abs();

    let size = [region.size.width.get(), region.size.height.get()];
    let half = [size[0] * 0.5, size[1] * 0.5];
    let inv_stretch = 1.0 / cap_stretch;
    let half_iso = [half[0] * inv_stretch, half[1]];
    let max_r = half_iso[0].min(half_iso[1]);
    let eff_bevel = bevel.min(max_r * 0.68);
    let scale = (region.scale.0 as f32).max(1e-3);
    let inv_scale = 1.0 / scale;
    let off_x = region.offset[0] as f32 + 0.5;
    let off_y = region.offset[1] as f32 + 0.5;

    with_scratch(|scratch| {
        scratch.source.clear();
        scratch.source.extend_from_slice(pixels);
        let src = &scratch.source;

        for y in 0..height {
            let ly = (y as f32 + off_y) * inv_scale;
            let pos_y = ly - half[1];
            let row = &mut pixels[y * width..(y + 1) * width];
            for (x, dst) in row.iter_mut().enumerate() {
                let lx = (x as f32 + off_x) * inv_scale;
                let pos_x = lx - half[0];
                let (d_iso, gx_iso, gy_iso) = sd_round_box_with_grad(
                    pos_x * inv_stretch,
                    pos_y,
                    half_iso[0],
                    half_iso[1],
                    max_r,
                );
                let gx_phys = gx_iso * inv_stretch;
                let g_norm = (gx_phys * gx_phys + gy_iso * gy_iso).sqrt().max(1e-4);
                let dist = d_iso / g_norm;
                let rim_mask = smoothstep(0.45, 1.35, -dist);
                if rim_mask <= 0.0 {
                    *dst = [0; 4];
                    continue;
                }
                if eff_bevel <= 0.5 || refract <= 0.02 || -dist >= eff_bevel {
                    if rim_mask < 0.999 {
                        let orig = src[y * width + x];
                        for c in 0..4 {
                            dst[c] =
                                (f32::from(orig[c]) * rim_mask).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                    continue;
                }

                let dir = [gx_phys / g_norm, gy_iso / g_norm];
                let lateral = 0.28 + 0.72 * dir[0] * dir[0];
                let u = (-dist / eff_bevel).clamp(0.0, 1.0);
                let omu = 1.0 - u;
                let dome_fall = 1.0 - u * u;
                let max_pull = (refract * 0.74).min(eff_bevel * 0.50);
                let pull = max_pull * lateral * dome_fall * dome_fall;
                let cx_l = lx - dir[0] * pull;
                let cy_l = ly - dir[1] * pull;
                let sx = cx_l * scale - off_x;
                let sy = cy_l * scale - off_y;

                let disp_amt = disp * lateral * omu * (1.0 - 0.30 * u);
                let rgba = if disp_amt <= 0.04 {
                    let s = sample_linear_transparent(src, width, height, sx, sy);
                    [
                        s[0] * rim_mask,
                        s[1] * rim_mask,
                        s[2] * rim_mask,
                        s[3] * rim_mask,
                    ]
                } else {
                    let dx = dir[0] * disp_amt * scale;
                    let dy = dir[1] * disp_amt * scale;
                    let vy = disp_amt * 0.65 * scale;
                    let s_out = sample_linear_transparent(src, width, height, sx + dx, sy + dy);
                    let s_mid = sample_linear_transparent(src, width, height, sx, sy);
                    let s_in = sample_linear_transparent(src, width, height, sx - dx, sy - dy);
                    let s_up = sample_linear_transparent(src, width, height, sx, sy - vy);
                    let s_dn = sample_linear_transparent(src, width, height, sx, sy + vy);
                    let neighbor_a = s_out[3].max(s_in[3]).max(s_up[3].max(s_dn[3]));
                    let env_a = s_mid[3]
                        .max(s_out[3].max(s_in[3]) * 0.84)
                        .max(s_up[3].max(s_dn[3]) * 0.74);
                    let avg_a = 0.24 * s_out[3]
                        + 0.36 * s_mid[3]
                        + 0.24 * s_in[3]
                        + 0.08 * s_up[3]
                        + 0.08 * s_dn[3];
                    let thick_overlap = (0.46 + 0.48 * s_mid[3] * neighbor_a).clamp(0.46, 0.94);
                    let out_a = (avg_a + (env_a - avg_a) * thick_overlap).clamp(0.0, 1.0);
                    if out_a <= 1e-4 {
                        [0.0; 4]
                    } else {
                        let outer_edge = (s_in[3] - s_out[3]).clamp(0.0, 1.0);
                        let inner_edge = (s_out[3] - s_in[3]).clamp(0.0, 1.0);
                        let top_edge = (s_dn[3] - s_up[3]).clamp(0.0, 1.0);
                        let bot_edge = (s_up[3] - s_dn[3]).clamp(0.0, 1.0);
                        let rim_caustic = 1.0 - smoothstep(2.5, 10.5, -dist);

                        let mut outer_w = outer_edge * (0.72 + 0.24 * rim_caustic);
                        let mut top_w = top_edge * (1.0 - outer_edge * 0.65) * 0.68;
                        let mut inner_w =
                            (inner_edge * 0.80).max(bot_edge * (1.0 - outer_edge * 0.65) * 0.62);
                        let total_f = outer_w + top_w + inner_w;
                        if total_f > 0.95 {
                            let s = 0.95 / total_f;
                            outer_w *= s;
                            top_w *= s;
                            inner_w *= s;
                        }
                        let core_w = (1.0 - (outer_w + top_w + inner_w)).clamp(0.05, 1.0);
                        let inv_w = 1.0
                            / (s_in[3] + 1.6 * s_mid[3] + s_out[3] + 0.4 * (s_up[3] + s_dn[3]))
                                .max(1e-4);
                        let core_rgb = [
                            ((s_in[0] + 1.6 * s_mid[0] + s_out[0] + 0.4 * (s_up[0] + s_dn[0]))
                                * inv_w)
                                .clamp(0.0, 1.0)
                                * out_a,
                            ((s_in[1] + 1.6 * s_mid[1] + s_out[1] + 0.4 * (s_up[1] + s_dn[1]))
                                * inv_w)
                                .clamp(0.0, 1.0)
                                * out_a,
                            ((s_in[2] + 1.6 * s_mid[2] + s_out[2] + 0.4 * (s_up[2] + s_dn[2]))
                                * inv_w)
                                .clamp(0.0, 1.0)
                                * out_a,
                        ];
                        let outer_c = if dark {
                            [0.10, 0.88, 0.56]
                        } else {
                            [0.96, 0.84, 0.16]
                        };
                        let fringe_rgb = [
                            (outer_c[0] * outer_w + 0.30 * top_w + 0.05 * inner_w) * out_a,
                            (outer_c[1] * outer_w + 0.34 * top_w + 0.78 * inner_w) * out_a,
                            (outer_c[2] * outer_w + 1.00 * top_w + 1.00 * inner_w) * out_a,
                        ];
                        [
                            (core_rgb[0] * core_w + fringe_rgb[0]).clamp(0.0, out_a) * rim_mask,
                            (core_rgb[1] * core_w + fringe_rgb[1]).clamp(0.0, out_a) * rim_mask,
                            (core_rgb[2] * core_w + fringe_rgb[2]).clamp(0.0, out_a) * rim_mask,
                            out_a * rim_mask,
                        ]
                    }
                };
                *dst = [
                    (rgba[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (rgba[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (rgba[2] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (rgba[3] * 255.0).round().clamp(0.0, 255.0) as u8,
                ];
            }
        }
        scratch.shrink_if_oversized();
    });
}
