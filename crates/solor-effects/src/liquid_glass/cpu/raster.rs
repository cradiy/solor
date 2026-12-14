use solor::FilterRegion;

use super::super::UnpackedGlass;
use super::sample::{
    apply_press_glow, finish_glass_base, sample_clamped_rgb_opaque, sample_clamped_rgba,
    sd_round_box_with_grad, smoothstep, unpremul, unpremul_f32,
};

#[derive(Clone, Copy)]
pub(super) struct GlassRasterParams {
    pub(super) cfg: UnpackedGlass,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) scale: f32,
    pub(super) inv_scale: f32,
    pub(super) off_x: f32,
    pub(super) off_y: f32,
    pub(super) half: [f32; 2],
    pub(super) radius: f32,
    pub(super) eff_bevel: f32,
    pub(super) field_r: f32,
    pub(super) px_size: f32,
    pub(super) inner_hx: f32,
    pub(super) inner_hy: f32,
    pub(super) has_fast_interior: bool,
    pub(super) has_mag: bool,
    pub(super) inv_mag_interior: f32,
    pub(super) presence: f32,
    pub(super) sheen_amp: f32,
    pub(super) inner_band_w: f32,
    pub(super) inner_depth: f32,
    pub(super) disp_scale: f32,
    pub(super) eff_disp: f32,
    pub(super) lens_band: f32,
    pub(super) lens_max_refract: f32,
    pub(super) std_rb: f32,
    pub(super) inv_glow_r_sq: f32,
    pub(super) glow_gain: f32,
    pub(super) press_cx: f32,
    pub(super) press_cy: f32,
    pub(super) cursor_dir: [f32; 2],
    pub(super) cursor_lean: f32,
    pub(super) has_press: bool,
    pub(super) same_field_r: bool,
    pub(super) frost_fp: i32,
    pub(super) sat_fp: i32,
    pub(super) inv_tint_fp: i32,
    pub(super) interior_x_range: Option<(usize, usize)>,
    pub(super) blur_meta: Option<(f32, f32, usize, usize)>,
    pub(super) src_opaque: bool,
}

impl GlassRasterParams {
    pub(super) fn new(
        cfg: UnpackedGlass,
        region: FilterRegion,
        width: usize,
        height: usize,
        scale: f32,
        blur_meta: Option<(f32, f32, usize, usize)>,
        src_opaque: bool,
    ) -> Self {
        let size = [region.size.width.get(), region.size.height.get()];
        let half = [size[0] * 0.5, size[1] * 0.5];
        let max_r = half[0].min(half[1]);
        let radius = if cfg.pill {
            max_r
        } else {
            cfg.radius.min(max_r)
        };
        let eff_bevel = cfg.bevel.min(max_r).max(1.0);
        let field_r = radius.max(eff_bevel).clamp(1.0, max_r.max(1.0));
        let px_size = (1.0 / scale.max(1e-3)).max(0.001);
        let band_ratio = 0.38 + (0.78 - 0.38) * smoothstep(18.0, 36.0, max_r);
        let inv_scale = 1.0 / scale.max(1e-3);
        let off_x = region.offset[0] as f32 + 0.5;
        let off_y = region.offset[1] as f32 + 0.5;

        let interior_guard = (eff_bevel + px_size + 0.5).max(4.5);
        let (inner_hx, inner_hy) = if half[0] > interior_guard && half[1] > interior_guard {
            let r_shrink = (radius - interior_guard).max(0.0) * std::f32::consts::FRAC_1_SQRT_2;
            (
                ((half[0] - radius) + r_shrink)
                    .min(half[0] - interior_guard)
                    .max(0.0),
                ((half[1] - radius) + r_shrink)
                    .min(half[1] - interior_guard)
                    .max(0.0),
            )
        } else {
            (0.0, 0.0)
        };
        let has_fast_interior = inner_hx > 1.0 && inner_hy > 1.0;
        let has_mag = cfg.magnification >= 1e-4;
        let inv_mag_interior = 1.0 / (1.0 + cfg.magnification);
        let presence = ((cfg.tint_alpha + cfg.frost + cfg.rim_light) * 2.5).clamp(0.0, 1.0);
        let sheen_amp = if cfg.convex_lens {
            if cfg.dark { 0.010 } else { 0.012 }
        } else if cfg.dark {
            0.025
        } else {
            0.035
        } * presence;
        let inner_band_w = if cfg.convex_lens {
            (eff_bevel * 0.32).max(2.0)
        } else {
            (eff_bevel * 0.25).max(1.0)
        };
        let inner_depth = if cfg.convex_lens {
            if cfg.dark { 0.14 } else { 0.06 }
        } else if cfg.dark {
            0.11
        } else {
            0.045
        } * presence;
        let disp_scale = if cfg.convex_lens { 0.45 } else { 0.28 };
        let eff_disp = cfg.dispersion * (1.0 - cfg.frost * 0.80);
        let lens_band = eff_bevel.max(4.0);
        let lens_max_refract = cfg.refraction.min(max_r * 0.45);
        let std_rb = (eff_bevel * band_ratio).max(3.5);
        let glow_r = (size[0].min(size[1]) * 0.85).clamp(32.0, 96.0);
        let inv_glow_r_sq = 1.0 / (glow_r * glow_r);
        let glow_gain = cfg.light.press_glow * if cfg.dark { 0.58 } else { 0.45 };
        let press_cx = (cfg.light.x - 0.5) * size[0];
        let press_cy = (cfg.light.y - 0.5) * size[1];

        let raw_dx = cfg.light.x - 0.5;
        let raw_dy = cfg.light.y - 0.5;
        let raw_len_sq = raw_dx * raw_dx + raw_dy * raw_dy;
        let cursor_dir = if raw_len_sq > 1e-4 {
            let inv = 1.0 / raw_len_sq.sqrt();
            [raw_dx * inv, raw_dy * inv]
        } else {
            [
                -std::f32::consts::FRAC_1_SQRT_2,
                -std::f32::consts::FRAC_1_SQRT_2,
            ]
        };
        let cursor_lean = cfg.light.cursor_lean.clamp(0.0, 1.0);

        let has_press = cfg.light.press_glow > 0.005;
        let same_field_r = (field_r - radius).abs() < 1e-4;
        let frost_fp = (cfg.frost.clamp(0.0, 1.0) * 256.0).round() as i32;
        let sat_fp = (cfg.saturation * 256.0).round() as i32;
        let inv_tint_fp = ((1.0 - cfg.tint_alpha) * 4096.0).round() as i32;
        let interior_x_range = if has_fast_interior {
            let x_lo = (((half[0] - inner_hx) * scale - off_x).ceil().max(0.0) as usize).min(width);
            let x_hi = ((((half[0] + inner_hx) * scale - off_x).floor() + 1.0)
                .clamp(0.0, width as f32) as usize)
                .min(width);
            if x_lo < x_hi {
                let mut start = x_lo;
                while start < x_hi
                    && ((start as f32 + off_x) * inv_scale - half[0]).abs() > inner_hx
                {
                    start += 1;
                }
                let mut end = x_hi;
                while end > start
                    && (((end - 1) as f32 + off_x) * inv_scale - half[0]).abs() > inner_hx
                {
                    end -= 1;
                }
                if start < end {
                    Some((start, end))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        Self {
            cfg,
            width,
            height,
            scale,
            inv_scale,
            off_x,
            off_y,
            half,
            radius,
            eff_bevel,
            field_r,
            px_size,
            inner_hx,
            inner_hy,
            has_fast_interior,
            has_mag,
            inv_mag_interior,
            presence,
            sheen_amp,
            inner_band_w,
            inner_depth,
            disp_scale,
            eff_disp,
            lens_band,
            lens_max_refract,
            std_rb,
            inv_glow_r_sq,
            glow_gain,
            press_cx,
            press_cy,
            cursor_dir,
            cursor_lean,
            has_press,
            same_field_r,
            frost_fp,
            sat_fp,
            inv_tint_fp,
            interior_x_range,
            blur_meta,
            src_opaque,
        }
    }
}

#[derive(Clone, Copy)]
struct FastSpanCtx {
    y: usize,
    pos_y: f32,
    ix_start: usize,
    bias_r_fp: i32,
    bias_g_fp: i32,
    bias_b_fp: i32,
}

#[derive(Clone, Copy)]
struct InteriorPx {
    x: usize,
    y: usize,
    idx: usize,
    pos_x: f32,
    pos_y: f32,
    top_sheen: f32,
    blur_row_params: Option<(usize, usize, f32, f32, f32, usize)>,
}

#[derive(Clone, Copy)]
struct RefractSample {
    idx: usize,
    sample_x: f32,
    sample_y: f32,
    disp_px: f32,
    disp_py: f32,
    signed_pull: f32,
}

struct BevelPx {
    idx: usize,
    pos_x: f32,
    pos_y: f32,
    top_sheen: f32,
}

struct Bevel {
    coverage: f32,
    mag_scale: f32,
    pull: f32,
    offset: [f32; 2],
    dispersion: [f32; 2],
    frost_mix: f32,
    tint_mix: f32,
    shade: f32,
    caustic: f32,
    key_val: f32,
    key_alpha: f32,
    rim: f32,
    fresnel: f32,
}

fn render_fast_interior_span(
    p: &GlassRasterParams,
    span: FastSpanCtx,
    source: &[[u8; 4]],
    blurred: Option<&[[u8; 4]]>,
    src_row: &[[u8; 4]],
    dst_row: &mut [[u8; 4]],
) {
    let width = p.width;
    let height = p.height;
    let scale = p.scale;
    let inv_scale = p.inv_scale;
    let off_x = p.off_x;
    let off_y = p.off_y;
    let half = p.half;
    let inv_mag_interior = p.inv_mag_interior;
    let frost_fp = p.frost_fp;
    let sat_fp = p.sat_fp;
    let inv_tint_fp = p.inv_tint_fp;
    let FastSpanCtx {
        y,
        pos_y,
        ix_start,
        bias_r_fp,
        bias_g_fp,
        bias_b_fp,
    } = span;

    if !p.has_mag {
        if let (Some((_, inv_ds, bw, bh)), Some(blur_buf)) = (p.blur_meta, blurred) {
            let bsy = ((y as f32 + 0.5) * inv_ds - 0.5).clamp(0.0, (bh - 1) as f32);
            let by0 = bsy as u32 as usize;
            let by1 = (by0 + 1).min(bh - 1);
            let fy = ((bsy - by0 as f32) * 256.0).round() as i32;
            let inv_fy = 256 - fy;
            let br0 = &blur_buf[by0 * bw..];
            let br1 = &blur_buf[by1 * bw..];
            let mut bsx_fp = (((ix_start as f32 + 0.5) * inv_ds - 0.5) * 65536.0).round() as i32;
            let step_fp = (inv_ds * 65536.0).round() as i32;
            let max_bx_fp = ((bw - 1) as i32) << 16;
            for (dst, &orig) in dst_row.iter_mut().zip(src_row.iter()) {
                let c_fp = bsx_fp.clamp(0, max_bx_fp) as u32;
                bsx_fp += step_fp;
                let bx0 = (c_fp >> 16) as usize;
                let bx1 = (bx0 + 1).min(bw - 1);
                let fx = (((c_fp & 0xffff) + 128) >> 8) as i32;
                let inv_fx = 256 - fx;
                let w00 = inv_fx * inv_fy;
                let w10 = fx * inv_fy;
                let w01 = inv_fx * fy;
                let w11 = fx * fy;
                let p00 = br0[bx0];
                let p10 = br0[bx1];
                let p01 = br1[bx0];
                let p11 = br1[bx1];
                let b0 = (i32::from(p00[0]) * w00
                    + i32::from(p10[0]) * w10
                    + i32::from(p01[0]) * w01
                    + i32::from(p11[0]) * w11
                    + 32768)
                    >> 16;
                let b1 = (i32::from(p00[1]) * w00
                    + i32::from(p10[1]) * w10
                    + i32::from(p01[1]) * w01
                    + i32::from(p11[1]) * w11
                    + 32768)
                    >> 16;
                let b2 = (i32::from(p00[2]) * w00
                    + i32::from(p10[2]) * w10
                    + i32::from(p01[2]) * w01
                    + i32::from(p11[2]) * w11
                    + 32768)
                    >> 16;
                let m0 = i32::from(orig[0]) + (((b0 - i32::from(orig[0])) * frost_fp + 128) >> 8);
                let m1 = i32::from(orig[1]) + (((b1 - i32::from(orig[1])) * frost_fp + 128) >> 8);
                let m2 = i32::from(orig[2]) + (((b2 - i32::from(orig[2])) * frost_fp + 128) >> 8);
                let luma = (54 * m0 + 183 * m1 + 19 * m2 + 128) >> 8;
                let s0 = (luma + (((m0 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
                let s1 = (luma + (((m1 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
                let s2 = (luma + (((m2 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
                dst[0] = ((s0 * inv_tint_fp + bias_r_fp + 2048) >> 12).clamp(0, 255) as u8;
                dst[1] = ((s1 * inv_tint_fp + bias_g_fp + 2048) >> 12).clamp(0, 255) as u8;
                dst[2] = ((s2 * inv_tint_fp + bias_b_fp + 2048) >> 12).clamp(0, 255) as u8;
                dst[3] = 255;
            }
        } else {
            for (dst, &orig) in dst_row.iter_mut().zip(src_row.iter()) {
                let m0 = i32::from(orig[0]);
                let m1 = i32::from(orig[1]);
                let m2 = i32::from(orig[2]);
                let luma = (54 * m0 + 183 * m1 + 19 * m2 + 128) >> 8;
                let s0 = (luma + (((m0 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
                let s1 = (luma + (((m1 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
                let s2 = (luma + (((m2 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
                dst[0] = ((s0 * inv_tint_fp + bias_r_fp + 2048) >> 12).clamp(0, 255) as u8;
                dst[1] = ((s1 * inv_tint_fp + bias_g_fp + 2048) >> 12).clamp(0, 255) as u8;
                dst[2] = ((s2 * inv_tint_fp + bias_b_fp + 2048) >> 12).clamp(0, 255) as u8;
                dst[3] = 255;
            }
        }
    } else if let (Some((_, inv_ds, bw, bh)), Some(blur_buf)) = (p.blur_meta, blurred) {
        // Opaque magnified frosted interior: constant scale along the scanline.
        let sy =
            ((half[1] + pos_y * inv_mag_interior) * scale - off_y).clamp(0.0, (height - 1) as f32);
        let sy0 = sy as u32 as usize;
        let sy1 = (sy0 + 1).min(height - 1);
        let sfy = ((sy - sy0 as f32) * 256.0).round() as i32;
        let inv_sfy = 256 - sfy;
        let sr0 = &source[sy0 * width..];
        let sr1 = &source[sy1 * width..];
        let start_pos_x = (ix_start as f32 + off_x) * inv_scale - half[0];
        let mut sx_f = (half[0] + start_pos_x * inv_mag_interior) * scale - off_x;
        let max_sx = (width - 1) as f32;
        let bsy = ((sy + 0.5) * inv_ds - 0.5).clamp(0.0, (bh - 1) as f32);
        let by0 = bsy as u32 as usize;
        let by1 = (by0 + 1).min(bh - 1);
        let bfy = ((bsy - by0 as f32) * 256.0).round() as i32;
        let inv_bfy = 256 - bfy;
        let br0 = &blur_buf[by0 * bw..];
        let br1 = &blur_buf[by1 * bw..];
        let max_bx = (bw - 1) as f32;
        let mut bsx_f = (sx_f + 0.5) * inv_ds - 0.5;
        let b_step = inv_mag_interior * inv_ds;
        for dst in dst_row.iter_mut() {
            let sx_fp = (sx_f.clamp(0.0, max_sx) * 65536.0) as u32;
            sx_f += inv_mag_interior;
            let sx0 = (sx_fp >> 16) as usize;
            let sx1 = (sx0 + 1).min(width - 1);
            let sfx = (((sx_fp & 0xffff) + 128) >> 8) as i32;
            let inv_sfx = 256 - sfx;
            let sw00 = inv_sfx * inv_sfy;
            let sw10 = sfx * inv_sfy;
            let sw01 = inv_sfx * sfy;
            let sw11 = sfx * sfy;
            let sp00 = sr0[sx0];
            let sp10 = sr0[sx1];
            let sp01 = sr1[sx0];
            let sp11 = sr1[sx1];
            let o0 = (i32::from(sp00[0]) * sw00
                + i32::from(sp10[0]) * sw10
                + i32::from(sp01[0]) * sw01
                + i32::from(sp11[0]) * sw11
                + 32768)
                >> 16;
            let o1 = (i32::from(sp00[1]) * sw00
                + i32::from(sp10[1]) * sw10
                + i32::from(sp01[1]) * sw01
                + i32::from(sp11[1]) * sw11
                + 32768)
                >> 16;
            let o2 = (i32::from(sp00[2]) * sw00
                + i32::from(sp10[2]) * sw10
                + i32::from(sp01[2]) * sw01
                + i32::from(sp11[2]) * sw11
                + 32768)
                >> 16;

            let bx_fp = (bsx_f.clamp(0.0, max_bx) * 65536.0) as u32;
            bsx_f += b_step;
            let bx0 = (bx_fp >> 16) as usize;
            let bx1 = (bx0 + 1).min(bw - 1);
            let bfx = (((bx_fp & 0xffff) + 128) >> 8) as i32;
            let inv_bfx = 256 - bfx;
            let bw00 = inv_bfx * inv_bfy;
            let bw10 = bfx * inv_bfy;
            let bw01 = inv_bfx * bfy;
            let bw11 = bfx * bfy;
            let bp00 = br0[bx0];
            let bp10 = br0[bx1];
            let bp01 = br1[bx0];
            let bp11 = br1[bx1];
            let b0 = (i32::from(bp00[0]) * bw00
                + i32::from(bp10[0]) * bw10
                + i32::from(bp01[0]) * bw01
                + i32::from(bp11[0]) * bw11
                + 32768)
                >> 16;
            let b1 = (i32::from(bp00[1]) * bw00
                + i32::from(bp10[1]) * bw10
                + i32::from(bp01[1]) * bw01
                + i32::from(bp11[1]) * bw11
                + 32768)
                >> 16;
            let b2 = (i32::from(bp00[2]) * bw00
                + i32::from(bp10[2]) * bw10
                + i32::from(bp01[2]) * bw01
                + i32::from(bp11[2]) * bw11
                + 32768)
                >> 16;

            let m0 = o0 + (((b0 - o0) * frost_fp + 128) >> 8);
            let m1 = o1 + (((b1 - o1) * frost_fp + 128) >> 8);
            let m2 = o2 + (((b2 - o2) * frost_fp + 128) >> 8);
            let luma = (54 * m0 + 183 * m1 + 19 * m2 + 128) >> 8;
            let s0 = (luma + (((m0 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
            let s1 = (luma + (((m1 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
            let s2 = (luma + (((m2 - luma) * sat_fp + 128) >> 8)).clamp(0, 255);
            dst[0] = ((s0 * inv_tint_fp + bias_r_fp + 2048) >> 12).clamp(0, 255) as u8;
            dst[1] = ((s1 * inv_tint_fp + bias_g_fp + 2048) >> 12).clamp(0, 255) as u8;
            dst[2] = ((s2 * inv_tint_fp + bias_b_fp + 2048) >> 12).clamp(0, 255) as u8;
            dst[3] = 255;
        }
    }
}

#[inline(always)]
fn render_interior_pixel(
    p: &GlassRasterParams,
    px_ctx: InteriorPx,
    source: &[[u8; 4]],
    blurred: Option<&[[u8; 4]]>,
    dst: &mut [u8; 4],
) {
    let cfg = p.cfg;
    let orig = source[px_ctx.idx];
    if !p.has_mag && orig[3] == 255 {
        let mut rgb = [
            f32::from(orig[0]) * (1.0 / 255.0),
            f32::from(orig[1]) * (1.0 / 255.0),
            f32::from(orig[2]) * (1.0 / 255.0),
        ];
        if let (Some((br0, br1, bfy, b_inv_fy, inv_ds, bw)), Some(blur_buf)) =
            (px_ctx.blur_row_params, blurred)
        {
            let bsx = ((px_ctx.x as f32 + 0.5) * inv_ds - 0.5).clamp(0.0, (bw - 1) as f32);
            let bx0 = bsx as u32 as usize;
            let bx1 = (bx0 + 1).min(bw - 1);
            let bfx = bsx - bx0 as f32;
            let b_inv_fx = 1.0 - bfx;
            let w00 = b_inv_fx * b_inv_fy;
            let w10 = bfx * b_inv_fy;
            let w01 = b_inv_fx * bfy;
            let w11 = bfx * bfy;
            let p00 = blur_buf[br0 + bx0];
            let p10 = blur_buf[br0 + bx1];
            let p01 = blur_buf[br1 + bx0];
            let p11 = blur_buf[br1 + bx1];
            let raw = [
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
            ];
            let frost_u = unpremul_f32(raw);
            let frost_mix = cfg.frost.clamp(0.0, 1.0);
            rgb[0] += (frost_u[0] - rgb[0]) * frost_mix;
            rgb[1] += (frost_u[1] - rgb[1]) * frost_mix;
            rgb[2] += (frost_u[2] - rgb[2]) * frost_mix;
        }
        finish_glass_base(
            &mut rgb,
            cfg.tint_rgb,
            1.0,
            cfg.saturation,
            cfg.tint_alpha,
            px_ctx.top_sheen,
        );
        if cfg.light.press_glow > 0.005 {
            apply_press_glow(
                &mut rgb,
                px_ctx.pos_x,
                px_ctx.pos_y,
                p.press_cx,
                p.press_cy,
                p.inv_glow_r_sq,
                p.glow_gain,
            );
        }
        dst[0] = (rgb[0] * 255.0).round().clamp(0.0, 255.0) as u8;
        dst[1] = (rgb[1] * 255.0).round().clamp(0.0, 255.0) as u8;
        dst[2] = (rgb[2] * 255.0).round().clamp(0.0, 255.0) as u8;
        dst[3] = 255;
        return;
    }

    let orig_a = f32::from(orig[3]) * (1.0 / 255.0);
    let (mut rgb, sharp_a, sample_x, sample_y) = if p.has_mag {
        let sx = (p.half[0] + px_ctx.pos_x * p.inv_mag_interior) * p.scale - p.off_x;
        let sy = (p.half[1] + px_ctx.pos_y * p.inv_mag_interior) * p.scale - p.off_y;
        let raw = sample_clamped_rgba(source, p.width, p.height, sx, sy);
        (unpremul_f32(raw), raw[3] * (1.0 / 255.0), sx, sy)
    } else {
        let u = unpremul(orig);
        ([u[0], u[1], u[2]], u[3], px_ctx.x as f32, px_ctx.y as f32)
    };

    if let (Some((_, inv_ds, bw, bh)), Some(blur_buf)) = (p.blur_meta, blurred) {
        let frost_u = unpremul_f32(sample_clamped_rgba(
            blur_buf,
            bw,
            bh,
            (sample_x + 0.5) * inv_ds - 0.5,
            (sample_y + 0.5) * inv_ds - 0.5,
        ));
        let frost_mix = cfg.frost.clamp(0.0, 1.0);
        rgb[0] += (frost_u[0] - rgb[0]) * frost_mix;
        rgb[1] += (frost_u[1] - rgb[1]) * frost_mix;
        rgb[2] += (frost_u[2] - rgb[2]) * frost_mix;
    }

    let bg_alpha = orig_a.max(sharp_a).clamp(0.0, 1.0);
    finish_glass_base(
        &mut rgb,
        cfg.tint_rgb,
        bg_alpha,
        cfg.saturation,
        cfg.tint_alpha,
        px_ctx.top_sheen,
    );

    if cfg.light.press_glow > 0.005 {
        apply_press_glow(
            &mut rgb,
            px_ctx.pos_x,
            px_ctx.pos_y,
            p.press_cx,
            p.press_cy,
            p.inv_glow_r_sq,
            p.glow_gain,
        );
    }

    let out_a = (orig_a + (1.0 - orig_a) * cfg.tint_alpha.max(0.10 * p.presence)).clamp(0.0, 1.0);
    dst[0] = (rgb[0] * out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    dst[1] = (rgb[1] * out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    dst[2] = (rgb[2] * out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

#[inline(always)]
fn sample_refracted_rgb(
    p: &GlassRasterParams,
    source: &[[u8; 4]],
    s: RefractSample,
) -> ([f32; 3], f32) {
    let disp_len_sq = s.disp_px * s.disp_px + s.disp_py * s.disp_py;
    if p.eff_disp > 0.005 && disp_len_sq >= 0.09 {
        if p.src_opaque {
            let s0 = sample_clamped_rgb_opaque(
                source,
                p.width,
                p.height,
                s.sample_x + s.disp_px,
                s.sample_y + s.disp_py,
            );
            let s3 = sample_clamped_rgb_opaque(source, p.width, p.height, s.sample_x, s.sample_y);
            let s6 = sample_clamped_rgb_opaque(
                source,
                p.width,
                p.height,
                s.sample_x - s.disp_px,
                s.sample_y - s.disp_py,
            );
            ([s0[0], s3[1], s6[2]], 1.0)
        } else {
            let g_raw = sample_clamped_rgba(source, p.width, p.height, s.sample_x, s.sample_y);
            let s3 = unpremul_f32(g_raw);
            let s0 = unpremul_f32(sample_clamped_rgba(
                source,
                p.width,
                p.height,
                s.sample_x + s.disp_px,
                s.sample_y + s.disp_py,
            ));
            let s6 = unpremul_f32(sample_clamped_rgba(
                source,
                p.width,
                p.height,
                s.sample_x - s.disp_px,
                s.sample_y - s.disp_py,
            ));
            ([s0[0], s3[1], s6[2]], g_raw[3] * (1.0 / 255.0))
        }
    } else if p.src_opaque {
        if s.signed_pull == 0.0 && !p.has_mag {
            let orig = source[s.idx];
            (
                [
                    f32::from(orig[0]) * (1.0 / 255.0),
                    f32::from(orig[1]) * (1.0 / 255.0),
                    f32::from(orig[2]) * (1.0 / 255.0),
                ],
                1.0,
            )
        } else {
            (
                sample_clamped_rgb_opaque(source, p.width, p.height, s.sample_x, s.sample_y),
                1.0,
            )
        }
    } else {
        let raw = sample_clamped_rgba(source, p.width, p.height, s.sample_x, s.sample_y);
        (unpremul_f32(raw), raw[3] * (1.0 / 255.0))
    }
}

#[inline(always)]
fn rim_and_fresnel(p: &GlassRasterParams, dir: [f32; 2], dist: f32, dome: f32) -> (f32, f32) {
    let cfg = p.cfg;
    const STUDIO_DIR: [f32; 2] = [
        -std::f32::consts::FRAC_1_SQRT_2,
        -std::f32::consts::FRAC_1_SQRT_2,
    ];
    let studio_dot = dir[0] * STUDIO_DIR[0] + dir[1] * STUDIO_DIR[1];
    let studio_diag = if cfg.convex_lens {
        studio_dot.abs().max(0.52 * dir[1] * dir[1])
    } else {
        studio_dot.abs()
    };
    let studio_echo = if studio_dot >= 0.0 { 1.0 } else { 0.58 };
    let sd = (studio_diag * 1.12).clamp(0.0, 1.0);
    let studio_rim = (sd * sd.sqrt()) * studio_echo;
    let studio_fresnel_dir = (0.28 + 0.72 * studio_diag) * studio_echo;

    let (diag, rim_dir, fresnel_dir) = if p.cursor_lean > 1e-4 {
        let cursor_dot = dir[0] * p.cursor_dir[0] + dir[1] * p.cursor_dir[1];
        let facing = cursor_dot.clamp(0.0, 1.0);
        let away = (-cursor_dot).clamp(0.0, 1.0);
        let base_aim = facing.max(away);
        let aimed_diag = if cfg.convex_lens {
            base_aim.max(0.52 * dir[1] * dir[1])
        } else {
            base_aim
        };
        let fd = (facing * 1.12).clamp(0.0, 1.0);
        let ad = (away * 1.12).clamp(0.0, 1.0);
        let aimed_rim = (fd * fd.sqrt()) + (ad * ad.sqrt()) * 0.55;
        let aimed_fresnel_dir = 0.22 + 0.78 * (facing + away * 0.45);
        (
            studio_diag + (aimed_diag - studio_diag) * p.cursor_lean,
            studio_rim + (aimed_rim - studio_rim) * p.cursor_lean,
            studio_fresnel_dir + (aimed_fresnel_dir - studio_fresnel_dir) * p.cursor_lean,
        )
    } else {
        (studio_diag, studio_rim, studio_fresnel_dir)
    };

    let rim_boost = 1.0 + cfg.light.press_glow * 0.35;
    let fresnel_boost = 1.0 + cfg.light.press_glow * 0.45;
    let lip_width = 1.25 * (diag * 1.414).max(1.0).sqrt();
    let along = (-dist).max(0.0) / lip_width;
    let rim = if along < 1.0 {
        let sheen = rim_dir * (1.0 - along * along.sqrt());
        let max_rim = if cfg.dark { 0.78 } else { 0.86 } * cfg.rim_light * rim_boost;
        (sheen * max_rim).clamp(0.0, 0.96)
    } else {
        0.0
    };

    let fresnel_pow = if cfg.convex_lens {
        (1.0 - dome).powi(5) * 0.14
    } else {
        (1.0 - dome).powi(4) * 0.24
    };
    let fresnel = (fresnel_pow * fresnel_dir * cfg.rim_light * fresnel_boost).clamp(0.0, 0.55);
    (rim, fresnel)
}

#[inline(always)]
fn bevel_at(p: &GlassRasterParams, pos_x: f32, pos_y: f32) -> Option<Bevel> {
    let cfg = p.cfg;
    let (dist, r_gx, r_gy) = sd_round_box_with_grad(pos_x, pos_y, p.half[0], p.half[1], p.radius);
    let coverage = (0.5 - dist / p.px_size).clamp(0.0, 1.0);
    if coverage <= 0.0 {
        return None;
    }
    let (gx, gy) = if p.same_field_r {
        (r_gx, r_gy)
    } else {
        let (_, fgx, fgy) = sd_round_box_with_grad(pos_x, pos_y, p.half[0], p.half[1], p.field_r);
        (fgx, fgy)
    };
    let g_len_sq = gx * gx + gy * gy;
    let dir = if g_len_sq < 1e-8 {
        let fx = pos_x - 0.001;
        let fy = pos_y - 0.001;
        let fl = (fx * fx + fy * fy).sqrt().max(1e-5);
        [fx / fl, fy / fl]
    } else {
        [gx, gy]
    };

    let bevel_x = (-dist / p.eff_bevel).clamp(0.0, 1.0);
    let edge = 1.0 - bevel_x;
    let dome = ((2.0 - bevel_x) * bevel_x).max(0.0).sqrt();
    let signed_pull = if cfg.convex_lens {
        let u = (-dist / p.lens_band).clamp(0.0, 1.0);
        let lens_bump = 6.75 * u * u * (1.0 - u);
        p.lens_max_refract * lens_bump
    } else {
        let b = 1.0 - smoothstep(0.0, p.std_rb, -dist);
        -(cfg.refraction * b * b.sqrt())
    };

    let mag_scale = 1.0 + cfg.magnification * (1.0 - edge * edge);
    let frost_mix = (cfg.frost * (0.78 + 0.22 * smoothstep(0.0, 0.55, bevel_x))).clamp(0.0, 1.0);
    let inner_band = 1.0 - smoothstep(0.0, p.inner_band_w, -dist);
    let top_weight = 0.4 + 0.6 * (-dir[1] * 0.5 + 0.5).clamp(0.0, 1.0);
    let ring = if cfg.convex_lens {
        let hx = (-dist - p.eff_bevel * 0.45) / (p.eff_bevel * 0.26).max(1.0);
        (-hx * hx).exp() * if cfg.dark { 0.075 } else { 0.035 } * p.presence
    } else {
        0.0
    };
    let shade = (1.0 - inner_band * p.inner_depth * top_weight - ring).max(0.0);

    let caustic = smoothstep(0.65, 1.0, edge)
        * dir[1].clamp(0.0, 1.0)
        * if cfg.dark { 0.025 } else { 0.035 }
        * p.presence;
    let key_reach = if cfg.convex_lens { 1.0 } else { 0.95 };
    let (key_val, key_alpha) = if -dist < key_reach && p.presence > 0.005 {
        let keyline = 1.0 - smoothstep(0.0, key_reach, -dist);
        let (key_val, key_amp) = if cfg.convex_lens {
            (0.0, if cfg.dark { 0.34 } else { 0.14 })
        } else if cfg.dark {
            (1.0, 0.24)
        } else {
            (0.0, 0.08)
        };
        let key_alpha = keyline * key_amp * p.presence;
        (key_val, key_alpha)
    } else {
        (0.0, 0.0)
    };
    let (rim, fresnel) = rim_and_fresnel(p, dir, dist, dome);
    let offset = dir.map(|d| d * signed_pull);
    Some(Bevel {
        coverage,
        mag_scale,
        pull: signed_pull,
        offset,
        dispersion: offset.map(|d| d * (p.eff_disp * p.disp_scale) * p.scale),
        frost_mix,
        tint_mix: cfg.tint_alpha * (1.0 - edge * 0.16),
        shade,
        caustic,
        key_val,
        key_alpha,
        rim,
        fresnel,
    })
}

#[inline(always)]
fn sample_bevel(
    p: &GlassRasterParams,
    bevel: &Bevel,
    pixel: &BevelPx,
    source: &[[u8; 4]],
    blurred: Option<&[[u8; 4]]>,
) -> ([f32; 3], f32) {
    let BevelPx {
        idx, pos_x, pos_y, ..
    } = *pixel;
    let sample_x = (p.half[0] + pos_x / bevel.mag_scale + bevel.offset[0]) * p.scale - p.off_x;
    let sample_y = (p.half[1] + pos_y / bevel.mag_scale + bevel.offset[1]) * p.scale - p.off_y;
    let [disp_px, disp_py] = bevel.dispersion;
    let (mut rgb, sharp_a) = sample_refracted_rgb(
        p,
        source,
        RefractSample {
            idx,
            sample_x,
            sample_y,
            disp_px,
            disp_py,
            signed_pull: bevel.pull,
        },
    );

    if let (Some((_, inv_ds, bw, bh)), Some(blur_buf)) = (p.blur_meta, blurred) {
        let bx = (sample_x + 0.5) * inv_ds - 0.5;
        let by = (sample_y + 0.5) * inv_ds - 0.5;
        let frost_u = if p.src_opaque {
            sample_clamped_rgb_opaque(blur_buf, bw, bh, bx, by)
        } else {
            unpremul_f32(sample_clamped_rgba(blur_buf, bw, bh, bx, by))
        };
        for c in 0..3 {
            rgb[c] += (frost_u[c] - rgb[c]) * bevel.frost_mix;
        }
    }

    (rgb, sharp_a)
}

#[inline(always)]
fn shade_bevel(
    p: &GlassRasterParams,
    bevel: &Bevel,
    mut rgb: [f32; 3],
    top_sheen: f32,
    bg_alpha: f32,
    press_at: Option<[f32; 2]>,
) -> [f32; 3] {
    let cfg = p.cfg;
    finish_glass_base(
        &mut rgb,
        cfg.tint_rgb,
        bg_alpha,
        cfg.saturation,
        bevel.tint_mix,
        top_sheen,
    );

    for c in &mut rgb {
        *c *= bevel.shade;
    }
    let caustic = bevel.caustic;
    rgb[0] = (rgb[0] + caustic).clamp(0.0, 1.0);
    rgb[1] = (rgb[1] + 0.94 * caustic).clamp(0.0, 1.0);
    rgb[2] = (rgb[2] + 0.88 * caustic).clamp(0.0, 1.0);

    if bevel.key_alpha > 0.0 {
        for c in &mut rgb {
            *c += (bevel.key_val - *c) * bevel.key_alpha;
        }
    }

    if let Some([pos_x, pos_y]) = press_at {
        apply_press_glow(
            &mut rgb,
            pos_x,
            pos_y,
            p.press_cx,
            p.press_cy,
            p.inv_glow_r_sq,
            p.glow_gain,
        );
    }

    for c in &mut rgb {
        *c += (1.0 - *c) * bevel.rim;
        *c += (1.0 - *c) * bevel.fresnel;
    }

    rgb
}

#[inline]
fn opaque_pixel([r, g, b]: [f32; 3]) -> [u8; 4] {
    [
        (r * 255.0 + 0.5) as u8,
        (g * 255.0 + 0.5) as u8,
        (b * 255.0 + 0.5) as u8,
        255,
    ]
}

#[inline(always)]
fn render_bevel_pixel(
    p: &GlassRasterParams,
    bevel: &Bevel,
    pixel: BevelPx,
    source: &[[u8; 4]],
    blurred: Option<&[[u8; 4]]>,
    dst: &mut [u8; 4],
) {
    let cfg = p.cfg;
    let (rgb, sharp_a) = sample_bevel(p, bevel, &pixel, source, blurred);
    let orig = source[pixel.idx];
    let orig_a = f32::from(orig[3]) * (1.0 / 255.0);
    let bg_alpha = orig_a.max(sharp_a).clamp(0.0, 1.0);
    let press_at = p.has_press.then_some([pixel.pos_x, pixel.pos_y]);
    let rgb = shade_bevel(p, bevel, rgb, pixel.top_sheen, bg_alpha, press_at);
    if bevel.coverage >= 1.0 && p.src_opaque {
        *dst = opaque_pixel(rgb);
    } else {
        let out_a =
            (orig_a + (1.0 - orig_a) * cfg.tint_alpha.max(0.10 * p.presence)).clamp(0.0, 1.0);
        let glass_px = [
            rgb[0] * out_a * 255.0,
            rgb[1] * out_a * 255.0,
            rgb[2] * out_a * 255.0,
            out_a * 255.0,
        ];
        for c in 0..4 {
            let blended =
                f32::from(orig[c]) * (1.0 - bevel.coverage) + glass_px[c] * bevel.coverage;
            dst[c] = blended.round().clamp(0.0, 255.0) as u8;
        }
    }
}

pub(super) fn render_rows(
    p: &GlassRasterParams,
    source: &[[u8; 4]],
    blurred: Option<&[[u8; 4]]>,
    dst_rows: &mut [[u8; 4]],
    y_start: usize,
) {
    let cfg = p.cfg;
    let width = p.width;
    let row_count = dst_rows.len() / width;

    for local_y in 0..row_count {
        let y = y_start + local_y;
        let dev_y = y as f32 + p.off_y;
        let ly = dev_y * p.inv_scale;
        let pos_y = ly - p.half[1];
        let ny = (pos_y / p.half[1].max(1.0)).clamp(-1.0, 1.0);
        let top_sheen = (1.0 - smoothstep(-0.9, 0.4, ny)) * p.sheen_amp;
        let in_inner_y = p.has_fast_interior && pos_y.abs() <= p.inner_hy;
        let row_off = y * width;
        let dst_band = &mut dst_rows[local_y * width..(local_y + 1) * width];

        let (mut ix_start, mut ix_end) = if in_inner_y
            && p.src_opaque
            && !p.has_press
            && (!p.has_mag || cfg.frost >= 0.35)
            && let Some((ix_start, ix_end)) = p.interior_x_range
        {
            let span = FastSpanCtx {
                y,
                pos_y,
                ix_start,
                bias_r_fp: ((cfg.tint_rgb[0] * cfg.tint_alpha + top_sheen) * 255.0 * 4096.0).round()
                    as i32,
                bias_g_fp: ((cfg.tint_rgb[1] * cfg.tint_alpha + top_sheen) * 255.0 * 4096.0).round()
                    as i32,
                bias_b_fp: ((cfg.tint_rgb[2] * cfg.tint_alpha + top_sheen) * 255.0 * 4096.0).round()
                    as i32,
            };
            render_fast_interior_span(
                p,
                span,
                source,
                blurred,
                &source[row_off + ix_start..row_off + ix_end],
                &mut dst_band[ix_start..ix_end],
            );
            (ix_start, ix_end)
        } else {
            (width, width)
        };

        let blur_row_params = if in_inner_y && !p.has_mag {
            p.blur_meta.map(|(_, inv_ds, bw, bh)| {
                let bsy = ((y as f32 + 0.5) * inv_ds - 0.5).clamp(0.0, (bh - 1) as f32);
                let by0 = bsy as u32 as usize;
                let by1 = (by0 + 1).min(bh - 1);
                let bfy = bsy - by0 as f32;
                (by0 * bw, by1 * bw, bfy, 1.0 - bfy, inv_ds, bw)
            })
        } else {
            None
        };

        // On a horizontal edge both rounded boxes have a vertical normal
        // and a constant distance. Only the texture coordinates and glow vary.
        let straight = p.radius.max(p.field_r).max(p.half[1] - pos_y.abs());
        let shared = if !in_inner_y && p.half[0] > straight {
            bevel_at(p, 0.0, pos_y)
        } else {
            None
        };
        let position = |x: usize| (x as f32 + p.off_x) * p.inv_scale - p.half[0];
        let on_edge = |x: usize| p.half[0] - position(x).abs() >= straight;
        if let Some(edge) = &shared
            && edge.coverage >= 1.0
            && p.src_opaque
            && !p.has_press
        {
            ix_start = (0..width).find(|&x| on_edge(x)).unwrap_or(width);
            ix_end = (ix_start..width)
                .rfind(|&x| on_edge(x))
                .map_or(ix_start, |x| x + 1);
            // Keep texture gathers separate from uniform shading so adjacent
            // colors can be processed together, including a partial last block.
            const BLOCK: usize = 32;
            let mut colors = [[0.0; 3]; BLOCK];
            for (block, dst) in dst_band[ix_start..ix_end].chunks_mut(BLOCK).enumerate() {
                let left = ix_start + block * BLOCK;
                for (x, color) in (left..).zip(&mut colors[..dst.len()]) {
                    let pixel = BevelPx {
                        idx: row_off + x,
                        pos_x: position(x),
                        pos_y,
                        top_sheen,
                    };
                    *color = sample_bevel(p, edge, &pixel, source, blurred).0;
                }
                for (out, &rgb) in dst.iter_mut().zip(&colors) {
                    *out = opaque_pixel(shade_bevel(p, edge, rgb, top_sheen, 1.0, None));
                }
            }
        }
        for x in (0..ix_start).chain(ix_end..width) {
            let pos_x = position(x);
            let idx = row_off + x;

            if in_inner_y && pos_x.abs() <= p.inner_hx {
                render_interior_pixel(
                    p,
                    InteriorPx {
                        x,
                        y,
                        idx,
                        pos_x,
                        pos_y,
                        top_sheen,
                        blur_row_params,
                    },
                    source,
                    blurred,
                    &mut dst_band[x],
                );
                continue;
            }

            let local;
            let bevel = if let Some(edge) = &shared
                && p.half[0] - pos_x.abs() >= straight
            {
                edge
            } else {
                let Some(edge) = bevel_at(p, pos_x, pos_y) else {
                    continue;
                };
                local = edge;
                &local
            };
            render_bevel_pixel(
                p,
                bevel,
                BevelPx {
                    idx,
                    pos_x,
                    pos_y,
                    top_sheen,
                },
                source,
                blurred,
                &mut dst_band[x],
            );
        }
    }
}
