//! 3D rigid-page flip transition (Flipboard / hardcover book style) with GPU WGSL and CPU parity,
//! supporting both horizontal book-spine flips and vertical top/bottom card flips.
use std::{f32::consts::PI, sync::OnceLock, time::Duration};

use solor::{CpuLayerPair, FilterRegion, LayerShader, SnapshotTransitionSpec, ease_out_cubic};

const PAGE_FLIP_WGSL: &str = include_str!("page_flip.wgsl");

/// Hinge orientation for [`PageFlip`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageFlipAxis {
    /// Vertical center spine (`x = width / 2`): flips horizontally like a hardcover spread.
    #[default]
    Horizontal,
    /// Horizontal center hinge (`y = height / 2`): flips vertically like Flipboard or a split-flap card.
    Vertical,
}

/// Direction of a [`PageFlip`] page turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageFlipDirection {
    /// Advances to the next page (right-to-left when horizontal, bottom-to-top when vertical).
    #[default]
    Next,
    /// Returns to the previous page (left-to-right when horizontal, top-to-bottom when vertical).
    Previous,
}

/// Configurable 3D rigid-page flip transition.
///
/// Works directly with [`solor::SnapshotTransition::start`] for timed flips and with
/// [`solor::SnapshotTransition::start_interactive`] + [`solor::SnapshotTransition::set_progress`]
/// for live interactive scrubbing, commit, and mid-way rebound.
#[derive(Clone, Copy, Debug)]
pub struct PageFlip {
    axis: PageFlipAxis,
    direction: PageFlipDirection,
    duration: Duration,
    easing: fn(f32) -> f32,
    perspective: f32,
    shadow_strength: f32,
}

impl Default for PageFlip {
    fn default() -> Self {
        Self::next()
    }
}

impl PageFlip {
    /// Creates a forward (`Next`) horizontal 3D page flip.
    pub fn next() -> Self {
        Self {
            axis: PageFlipAxis::Horizontal,
            direction: PageFlipDirection::Next,
            duration: Duration::from_millis(480),
            easing: ease_out_cubic,
            perspective: 3.4,
            shadow_strength: 0.85,
        }
    }

    /// Creates a backward (`Previous`) horizontal 3D page flip.
    pub fn previous() -> Self {
        Self::next().direction(PageFlipDirection::Previous)
    }

    /// Selects horizontal (book spread) or vertical (Flipboard card) hinge orientation.
    pub fn axis(mut self, axis: PageFlipAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Selects forward (`Next`) or backward (`Previous`) flip direction.
    pub fn direction(mut self, direction: PageFlipDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets the timed animation duration (`480ms` by default).
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the easing curve for timed playback.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Sets the normalized perspective camera distance (`2.0..=8.0`, default `3.4`).
    /// Smaller values create stronger 3D foreshortening; larger values look flatter.
    pub fn perspective(mut self, distance: f32) -> Self {
        self.perspective = distance.clamp(2.0, 8.0);
        self
    }

    /// Sets cast and hinge shadow intensity (`0.0..=1.0`, default `0.85`).
    pub fn shadow_strength(mut self, strength: f32) -> Self {
        self.shadow_strength = strength.clamp(0.0, 1.0);
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for GPU rendering and
    /// [`solor::SnapshotTransition::prewarm`].
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(PAGE_FLIP_WGSL))
            .clone()
    }

    fn packed_flags(self) -> f32 {
        let axis_bit = u32::from(self.axis == PageFlipAxis::Vertical);
        let dir_bit = u32::from(self.direction == PageFlipDirection::Previous) << 1;
        (axis_bit | dir_bit) as f32
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`] ready for
    /// [`solor::SnapshotTransition::start`] or [`solor::SnapshotTransition::start_interactive`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_page_flip))
            .easing(self.easing)
            .params([self.perspective, self.shadow_strength, self.packed_flags()])
    }
}

impl From<PageFlip> for SnapshotTransitionSpec {
    fn from(effect: PageFlip) -> Self {
        effect.into_spec()
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn cpu_sample_linear(src: &[[u8; 4]], width: usize, height: usize, px: f32, py: f32) -> [f32; 4] {
    if width == 0 || height == 0 {
        return [0.0; 4];
    }
    let sx = (px - 0.5).clamp(0.0, (width - 1) as f32);
    let sy = (py - 0.5).clamp(0.0, (height - 1) as f32);
    let x0 = sx.floor() as usize;
    let y0 = sy.floor() as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = sx - x0 as f32;
    let fy = sy - y0 as f32;

    let c00 = src[y0 * width + x0];
    let c10 = src[y0 * width + x1];
    let c01 = src[y1 * width + x0];
    let c11 = src[y1 * width + x1];

    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    const INV255: f32 = 1.0 / 255.0;
    [
        (f32::from(c00[0]) * w00
            + f32::from(c10[0]) * w10
            + f32::from(c01[0]) * w01
            + f32::from(c11[0]) * w11)
            * INV255,
        (f32::from(c00[1]) * w00
            + f32::from(c10[1]) * w10
            + f32::from(c01[1]) * w01
            + f32::from(c11[1]) * w11)
            * INV255,
        (f32::from(c00[2]) * w00
            + f32::from(c10[2]) * w10
            + f32::from(c01[2]) * w01
            + f32::from(c11[2]) * w11)
            * INV255,
        (f32::from(c00[3]) * w00
            + f32::from(c10[3]) * w10
            + f32::from(c01[3]) * w01
            + f32::from(c11[3]) * w11)
            * INV255,
    ]
}

#[inline]
fn cpu_shade(c: [f32; 4], shade: f32, spec: f32) -> [f32; 4] {
    let a = c[3];
    [
        (c[0] * shade + spec * a).min(a),
        (c[1] * shade + spec * a).min(a),
        (c[2] * shade + spec * a).min(a),
        a,
    ]
}

#[inline]
fn cpu_over(top: [f32; 4], cov: f32, bottom: [f32; 4]) -> [f32; 4] {
    let k = cov.clamp(0.0, 1.0);
    let ta = top[3] * k;
    let inv = 1.0 - ta;
    [
        top[0] * k + bottom[0] * inv,
        top[1] * k + bottom[1] * inv,
        top[2] * k + bottom[2] * inv,
        ta + bottom[3] * inv,
    ]
}

#[inline]
fn to_rgba8(c: [f32; 4]) -> [u8; 4] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
    ]
}

fn cpu_page_flip(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let p = params[0].clamp(0.0, 1.0);
    if p <= 0.0005 {
        out.copy_from_slice(first);
        return;
    }
    if p >= 0.9995 {
        out.copy_from_slice(second);
        return;
    }
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;
    if ew == 0 || eh == 0 {
        return;
    }

    let perspective = params[1].max(1.6);
    let shadow_strength = params[2].clamp(0.0, 1.0);
    let packed = (params[3].max(0.0) + 0.5) as u32;
    let is_vertical = (packed & 1) != 0;
    let is_previous = (packed & 2) != 0;

    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let scale = region.scale.0 as f32;
    let inv_scale = 1.0 / scale;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;

    let axis_half_px = if is_vertical { h * 0.5 } else { w * 0.5 };
    let cross_half_px = if is_vertical { w * 0.5 } else { h * 0.5 };
    let du_px = 1.0 / axis_half_px.max(1.0);
    let dv_px = 1.0 / cross_half_px.max(1.0);
    let hinge_span = (axis_half_px * 0.04).max(8.0);

    let theta = p * PI;
    let cos_t = theta.cos();
    let sin_t = theta.sin();
    let in_first_half = p < 0.5;
    let facing = cos_t.abs();
    let spec_peak = (1.0 - (facing - 0.58).abs() * 3.2).max(0.0);
    let spec_base = 0.075 * sin_t * spec_peak * spec_peak;

    let sample_uv = |is_second: bool, ux: f32, uy: f32| -> [f32; 4] {
        let sx = ux.clamp(0.0, 1.0) * w * scale - off_x;
        let sy = uy.clamp(0.0, 1.0) * h * scale - off_y;
        let src = if is_second { second } else { first };
        cpu_sample_linear(src, ew, eh, sx, sy)
    };

    for y in 0..eh {
        let py = (off_y + y as f32 + 0.5) * inv_scale;
        let uvy = (py / h).clamp(0.0, 1.0);
        let row = y * ew;
        for x in 0..ew {
            let px = (off_x + x as f32 + 0.5) * inv_scale;
            let uvx = (px / w).clamp(0.0, 1.0);

            let raw_u = if is_vertical {
                uvy * 2.0 - 1.0
            } else {
                uvx * 2.0 - 1.0
            };
            let v = if is_vertical {
                uvx * 2.0 - 1.0
            } else {
                uvy * 2.0 - 1.0
            };
            let u = if is_previous { -raw_u } else { raw_u };

            let idx = row + x;
            let under_raw = if u >= 0.0 { second[idx] } else { first[idx] };
            let under_col = [
                f32::from(under_raw[0]) / 255.0,
                f32::from(under_raw[1]) / 255.0,
                f32::from(under_raw[2]) / 255.0,
                f32::from(under_raw[3]) / 255.0,
            ];

            let under_shade = if in_first_half && u >= 0.0 {
                let lift = 1.0 - p * 2.0;
                let reach = cos_t.max(0.05);
                let dist_t = (u / (reach + 0.35)).clamp(0.0, 1.0);
                let falloff = (1.0 - dist_t) * (1.0 - dist_t);
                1.0 - 0.52 * shadow_strength * (0.35 + 0.65 * lift) * (0.25 + 0.75 * falloff)
            } else if !in_first_half && u <= 0.0 {
                let land = (p - 0.5) * 2.0;
                let reach = (-cos_t).max(0.05);
                let dist_t = ((-u) / (reach + 0.35)).clamp(0.0, 1.0);
                let falloff = (1.0 - dist_t) * (1.0 - dist_t);
                1.0 - 0.52 * shadow_strength * (0.35 + 0.65 * land) * (0.25 + 0.75 * falloff)
            } else {
                1.0
            };

            let hinge_g = (1.0 - (u.abs() * axis_half_px) / hinge_span).clamp(0.0, 1.0);
            let hinge_shade = 1.0 - 0.16 * shadow_strength * sin_t * hinge_g * hinge_g;
            let mut acc = cpu_shade(under_col, under_shade * hinge_shade, 0.0);

            let on_active_side = if in_first_half { u >= 0.0 } else { u <= 0.0 };
            if on_active_side {
                let denom = perspective * cos_t + u * sin_t;
                if denom.abs() >= 1e-4 {
                    let s = (perspective * u) / denom;
                    let z = s * sin_t;
                    let persp_scale = (perspective - z) / perspective;
                    if persp_scale > 0.08 {
                        let t = v * persp_scale;
                        let ds_du = ((perspective * perspective * cos_t) / (denom * denom)).abs();
                        let s_aa = (ds_du * du_px).max(1e-4);
                        let t_aa = (persp_scale * dv_px).max(1e-4);
                        let cov_s = smoothstep(-s_aa, s_aa, s) * smoothstep(-s_aa, s_aa, 1.0 - s);
                        let cov_t = smoothstep(-t_aa, t_aa, 1.0 - t.abs());
                        let leaf_cov = cov_s * cov_t;
                        if leaf_cov > 0.001 {
                            let leaf_u = if in_first_half { s } else { -s };
                            let mapped_raw_u = if is_previous { -leaf_u } else { leaf_u };
                            let su = (mapped_raw_u * 0.5 + 0.5).clamp(0.0, 1.0);
                            let sv = (t * 0.5 + 0.5).clamp(0.0, 1.0);
                            let (ux, uy) = if is_vertical { (sv, su) } else { (su, sv) };
                            let leaf_col = sample_uv(!in_first_half, ux, uy);
                            let leaf_shade =
                                (0.44 + 0.56 * facing) * (1.0 + (hinge_shade - 1.0) * 0.45);
                            let spec = spec_base * (1.0 - 0.4 * s);
                            acc = cpu_over(cpu_shade(leaf_col, leaf_shade, spec), leaf_cov, acc);
                        }
                    }
                }
            }

            out[idx] = to_rgba8(acc);
        }
    }
}
