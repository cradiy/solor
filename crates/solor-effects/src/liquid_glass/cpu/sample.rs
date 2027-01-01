#[inline]
pub(super) fn unpremul(p: [u8; 4]) -> [f32; 4] {
    let a = f32::from(p[3]) * (1.0 / 255.0);
    if a <= 1e-4 {
        [0.0, 0.0, 0.0, 0.0]
    } else {
        let inv = 1.0 / (255.0 * a);
        [
            f32::from(p[0]) * inv,
            f32::from(p[1]) * inv,
            f32::from(p[2]) * inv,
            a,
        ]
    }
}

#[inline]
pub(super) fn unpremul_f32(c: [f32; 4]) -> [f32; 3] {
    let a = c[3] * (1.0 / 255.0);
    if a <= 1e-4 {
        [0.0, 0.0, 0.0]
    } else {
        let inv = 1.0 / (255.0 * a);
        [c[0] * inv, c[1] * inv, c[2] * inv]
    }
}

#[inline]
pub(super) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(super) fn sd_round_box_with_grad(
    px: f32,
    py: f32,
    bx: f32,
    by: f32,
    r: f32,
) -> (f32, f32, f32) {
    let sx = if px < 0.0 { -1.0 } else { 1.0 };
    let sy = if py < 0.0 { -1.0 } else { 1.0 };
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    if qx > 0.0 && qy >= 0.0 {
        let len = (qx * qx + qy * qy).sqrt();
        let dist = len - r;
        if len > 1e-6 {
            let inv = 1.0 / len;
            (dist, sx * qx * inv, sy * qy * inv)
        } else {
            (
                dist,
                sx * std::f32::consts::FRAC_1_SQRT_2,
                sy * std::f32::consts::FRAC_1_SQRT_2,
            )
        }
    } else if qx > qy {
        (qx - r, sx, 0.0)
    } else {
        (qy - r, 0.0, sy)
    }
}

#[inline]
pub(super) fn sample_clamped_rgba(
    src: &[[u8; 4]],
    width: usize,
    height: usize,
    sx: f32,
    sy: f32,
) -> [f32; 4] {
    let max_x = (width - 1) as f32;
    let max_y = (height - 1) as f32;
    let cx = sx.clamp(0.0, max_x);
    let cy = sy.clamp(0.0, max_y);
    let x0 = cx as u32 as usize;
    let y0 = cy as u32 as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = cx - x0 as f32;
    let fy = cy - y0 as f32;
    let inv_fx = 1.0 - fx;
    let inv_fy = 1.0 - fy;
    let w00 = inv_fx * inv_fy;
    let w10 = fx * inv_fy;
    let w01 = inv_fx * fy;
    let w11 = fx * fy;
    let r0 = y0 * width;
    let r1 = y1 * width;
    let p00 = src[r0 + x0];
    let p10 = src[r0 + x1];
    let p01 = src[r1 + x0];
    let p11 = src[r1 + x1];
    [
        f32::from(p00[0]) * w00
            + f32::from(p10[0]) * w10
            + f32::from(p01[0]) * w01
            + f32::from(p11[0]) * w11,
        f32::from(p00[1]) * w00
            + f32::from(p10[1]) * w10
            + f32::from(p01[1]) * w01
            + f32::from(p11[1]) * w11,
        f32::from(p00[2]) * w00
            + f32::from(p10[2]) * w10
            + f32::from(p01[2]) * w01
            + f32::from(p11[2]) * w11,
        f32::from(p00[3]) * w00
            + f32::from(p10[3]) * w10
            + f32::from(p01[3]) * w01
            + f32::from(p11[3]) * w11,
    ]
}

#[inline(always)]
pub(super) fn sample_clamped_rgb_opaque(
    src: &[[u8; 4]],
    width: usize,
    height: usize,
    sx: f32,
    sy: f32,
) -> [f32; 3] {
    let max_x = (width - 1) as f32;
    let max_y = (height - 1) as f32;
    let cx = sx.clamp(0.0, max_x);
    let cy = sy.clamp(0.0, max_y);
    let x0 = cx as u32 as usize;
    let y0 = cy as u32 as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = cx - x0 as f32;
    let fy = cy - y0 as f32;
    let inv_fx = 1.0 - fx;
    let inv_fy = 1.0 - fy;
    let w00 = inv_fx * inv_fy * (1.0 / 255.0);
    let w10 = fx * inv_fy * (1.0 / 255.0);
    let w01 = inv_fx * fy * (1.0 / 255.0);
    let w11 = fx * fy * (1.0 / 255.0);
    let r0 = y0 * width;
    let r1 = y1 * width;
    let p00 = src[r0 + x0];
    let p10 = src[r0 + x1];
    let p01 = src[r1 + x0];
    let p11 = src[r1 + x1];
    [
        f32::from(p00[0]) * w00
            + f32::from(p10[0]) * w10
            + f32::from(p01[0]) * w01
            + f32::from(p11[0]) * w11,
        f32::from(p00[1]) * w00
            + f32::from(p10[1]) * w10
            + f32::from(p01[1]) * w01
            + f32::from(p11[1]) * w11,
        f32::from(p00[2]) * w00
            + f32::from(p10[2]) * w10
            + f32::from(p01[2]) * w01
            + f32::from(p11[2]) * w11,
    ]
}

#[inline]
pub(super) fn finish_glass_base(
    rgb: &mut [f32; 3],
    dark_lift_gain: f32,
    tint_rgb: [f32; 3],
    bg_alpha: f32,
    saturation: f32,
    tint_mix: f32,
    top_sheen: f32,
) {
    let max_c = rgb[0].max(rgb[1]).max(rgb[2]);
    let dark_lift = 1.0 + dark_lift_gain * (1.0 - max_c * 0.65);
    for c in 0..3 {
        let lifted = (rgb[c] * dark_lift).clamp(0.0, 1.0);
        rgb[c] = tint_rgb[c] + (lifted - tint_rgb[c]) * bg_alpha;
    }
    let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    for c in 0..3 {
        let sat = (luma + (rgb[c] - luma) * saturation).clamp(0.0, 1.0);
        rgb[c] = (sat + (tint_rgb[c] - sat) * tint_mix + top_sheen).clamp(0.0, 1.0);
    }
}

#[inline]
pub(super) fn apply_press_glow(
    rgb: &mut [f32; 3],
    pos_x: f32,
    pos_y: f32,
    press_cx: f32,
    press_cy: f32,
    inv_glow_r_sq: f32,
    glow_gains: [f32; 2],
) {
    let pdx = pos_x - press_cx;
    let pdy = pos_y - press_cy;
    let falloff = (-(pdx * pdx + pdy * pdy) * inv_glow_r_sq).exp();
    let g_at = glow_gains[0] * falloff;
    let bloom = glow_gains[1] * falloff;
    let lum = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).max(1e-4);
    let ratio = lum.clamp(1e-4, 1.0).powf(1.0 / (1.0 + g_at)) / lum;
    for c in &mut *rgb {
        let lifted = (*c * ratio).clamp(0.0, 1.0);
        let vivid = (lifted * 1.25 + 0.22).clamp(0.0, 1.0);
        let bloom_tint = vivid + (1.0 - vivid) * 0.34;
        *c = (lifted + (1.0 - lifted) * bloom_tint * bloom).clamp(0.0, 1.0);
    }
}
