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
    pub(super) half_iso: [f32; 2],
    pub(super) inv_stretch: f32,
    pub(super) radius: f32,
    pub(super) eff_bevel: f32,
    pub(super) field_r: f32,
    pub(super) px_size: f32,
    pub(super) hi_dpi: f32,
    pub(super) clear_like: bool,
    pub(super) capsule_button: bool,
    pub(super) inset_rim: bool,
    pub(super) vertical_sky_rim: bool,
    pub(super) inner_hx: f32,
    pub(super) inner_hy: f32,
    pub(super) has_fast_interior: bool,
    pub(super) has_mag: bool,
    pub(super) inv_mag_interior: f32,
    pub(super) presence: f32,
    pub(super) sheen_amp: f32,
    pub(super) graze_w: f32,
    pub(super) graze_amp: f32,
    pub(super) amb_lip: f32,
    pub(super) disp_scale: f32,
    pub(super) eff_disp: f32,
    pub(super) lens_band: f32,
    pub(super) lens_max_refract: f32,
    pub(super) std_rb: f32,
    pub(super) inv_glow_r_sq: f32,
    pub(super) glow_gains: [f32; 2],
    pub(super) press_cx: f32,
    pub(super) press_cy: f32,
    pub(super) cursor_dir: [f32; 2],
    pub(super) cursor_lean: f32,
    pub(super) has_press: bool,
    pub(super) same_field_r: bool,
    pub(super) eff_frost: f32,
    pub(super) interior_frost: f32,
    pub(super) dark_lift_gain: f32,
    pub(super) dark_lift_gain_fp: i32,
    pub(super) frost_fp: i32,
    pub(super) sat_fp: i32,
    pub(super) inv_tint_fp: i32,
    pub(super) dye_strength: f32,
    pub(super) dye_trans: [f32; 3],
    pub(super) dye_trans_fp: [i32; 3],
    pub(super) interior_x_range: Option<(usize, usize)>,
    pub(super) blur_meta: Option<(usize, f32, usize, usize)>,
    pub(super) src_opaque: bool,
}

impl GlassRasterParams {
    pub(super) fn new(
        cfg: UnpackedGlass,
        region: FilterRegion,
        width: usize,
        height: usize,
        scale: f32,
        blur_meta: Option<(usize, f32, usize, usize)>,
        src_opaque: bool,
    ) -> Self {
        let size = [region.size.width.get(), region.size.height.get()];
        let half = [size[0] * 0.5, size[1] * 0.5];
        let inv_stretch = 1.0 / cfg.cap_stretch.max(1.0);
        let half_iso = [half[0] * inv_stretch, half[1]];
        let max_r = half_iso[0].min(half_iso[1]);
        let radius = if cfg.pill {
            max_r
        } else {
            cfg.radius.min(max_r)
        };
        let eff_bevel = cfg.bevel.min(max_r).max(1.0);
        let field_r = radius.max(eff_bevel).clamp(1.0, max_r.max(1.0));
        let px_size = (1.0 / scale.max(1e-3)).max(0.001);
        let hi_dpi = ((0.85 - px_size) / 0.50).clamp(0.0, 1.0);
        let clear_like = cfg.convex_lens || cfg.frost < 0.25;
        let capsule_button = cfg.pill
            && !cfg.convex_lens
            && (cfg.frost < 0.25 || (0.42..=0.72).contains(&cfg.frost));
        let inset_rim = clear_like || capsule_button;
        let vertical_sky_rim = cfg.convex_lens || capsule_button;
        let band_ratio = 0.36 + (0.54 - 0.36) * smoothstep(16.0, 32.0, max_r);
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
        let has_fast_interior = !cfg.convex_lens && inner_hx > 1.0 && inner_hy > 1.0;
        let has_mag = cfg.magnification >= 1e-4;
        let inv_mag_interior = 1.0 / (1.0 + cfg.magnification);
        let presence =
            ((cfg.tint_alpha + cfg.frost + cfg.rim_light + (cfg.refraction * 0.16).min(0.4)) * 2.5)
                .clamp(0.0, 1.0);
        let tint_max = cfg.tint_rgb[0].max(cfg.tint_rgb[1]).max(cfg.tint_rgb[2]);
        let tint_min = cfg.tint_rgb[0].min(cfg.tint_rgb[1]).min(cfg.tint_rgb[2]);
        let tint_chroma = (tint_max - tint_min) * cfg.tint_alpha;
        let dye_strength = smoothstep(0.35, 0.72, tint_chroma);
        let dye_trans = cfg.tint_rgb.map(|c| {
            let t = (c * 1.45).clamp(0.0, 1.0);
            1.0 + (t - 1.0) * dye_strength
        });
        let dye_trans_fp = dye_trans.map(|t| (t * 256.0).round() as i32);
        let sheen_chroma_guard = 1.0 - smoothstep(0.25, 0.65, tint_chroma);
        let sheen_amp = if cfg.convex_lens {
            if cfg.dark { 0.006 } else { 0.008 }
        } else if cfg.dark {
            0.016
        } else {
            0.020
        } * presence
            * sheen_chroma_guard;
        let graze_w = if clear_like { 1.35 } else { 1.10 };
        let graze_amp = if clear_like {
            if cfg.convex_lens {
                if cfg.dark { 0.055 } else { 0.035 }
            } else if cfg.dark {
                0.16
            } else {
                0.11
            }
        } else if cfg.dark {
            0.085
        } else {
            0.045
        } * presence;
        let amb_gate = 1.0 - (cfg.rim_light * 0.86).clamp(0.0, 0.86);
        let amb_lip = if cfg.dark { 0.16 } else { 0.025 }
            * if clear_like { 1.0 } else { 0.30 }
            * amb_gate
            * presence;
        let disp_scale = if cfg.convex_lens { 0.46 } else { 0.28 };
        let eff_disp = cfg.dispersion * (1.0 - cfg.frost * 0.80);
        let lens_band = eff_bevel.min(max_r * 0.72).max(5.0);
        let lens_max_refract = cfg.refraction.min(max_r * 0.45);
        let std_rb = (eff_bevel * band_ratio).max(3.5);
        let glow_r = (size[0].max(size[1]) * 0.72).clamp(36.0, 128.0);
        let inv_glow_r_sq = 1.0 / (glow_r * glow_r);
        let glow_gains = [
            cfg.light.press_glow * if cfg.dark { 0.70 } else { 0.58 },
            cfg.light.press_glow * if cfg.dark { 0.46 } else { 0.56 },
        ];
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
        let inv_f = 1.0 - cfg.frost.clamp(0.0, 1.0);
        let inv_f2 = inv_f * inv_f;
        let eff_frost = (1.0 - inv_f * inv_f2).clamp(0.0, 1.0);
        let interior_frost = if cfg.convex_lens { 0.0 } else { eff_frost };
        let dark_lift_gain = if cfg.dark && !clear_like {
            0.24 * eff_frost
        } else {
            0.0
        };
        let dark_lift_gain_fp = (dark_lift_gain * 256.0).round() as i32;
        let frost_fp = (interior_frost * 256.0).round() as i32;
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
            half_iso,
            inv_stretch,
            radius,
            eff_bevel,
            field_r,
            px_size,
            hi_dpi,
            clear_like,
            capsule_button,
            inset_rim,
            vertical_sky_rim,
            inner_hx,
            inner_hy,
            has_fast_interior,
            has_mag,
            inv_mag_interior,
            presence,
            sheen_amp,
            graze_w,
            graze_amp,
            amb_lip,
            disp_scale,
            eff_disp,
            lens_band,
            lens_max_refract,
            std_rb,
            inv_glow_r_sq,
            glow_gains,
            press_cx,
            press_cy,
            cursor_dir,
            cursor_lean,
            has_press,
            same_field_r,
            eff_frost,
            interior_frost,
            dark_lift_gain,
            dark_lift_gain_fp,
            frost_fp,
            sat_fp,
            inv_tint_fp,
            dye_strength,
            dye_trans,
            dye_trans_fp,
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
    total_rim: f32,
    outer_shade: f32,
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
        if let (Some((ds, inv_ds, bw, bh)), Some(blur_buf)) = (p.blur_meta, blurred) {
            let bsy = ((y as f32 + 0.5) * inv_ds - 0.5).clamp(0.0, (bh - 1) as f32);
            let by0 = bsy as u32 as usize;
            let by1 = (by0 + 1).min(bh - 1);
            let fy = ((bsy - by0 as f32) * 256.0).round() as i32;
            let inv_fy = 256 - fy;
            let br0 = &blur_buf[by0 * bw..];
            let br1 = &blur_buf[by1 * bw..];
            // A low-resolution column contributes to a whole group of output
            // pixels. Keep the vertical interpolation unrounded until the final mix.
            let column = |x: usize| -> [i32; 3] {
                let x = x.min(bw - 1);
                let a = br0[x];
                let b = br1[x];
                std::array::from_fn(|i| i32::from(a[i]) * inv_fy + i32::from(b[i]) * fy)
            };
            let step = 256 / ds as i32;
            let mut start = 0;
            let first = ix_start + ds / 2;
            let mut bx = first / ds;
            let mut phase = first % ds;
            let mut left = column(bx.saturating_sub(1));
            while start < dst_row.len() {
                let right = column(bx);
                let end = dst_row.len().min(start + ds - phase);
                let mut fx = if ds == 1 {
                    256
                } else {
                    (phase as i32 * 2 + 1) * (step / 2)
                };
                for (dst, &orig) in dst_row[start..end].iter_mut().zip(&src_row[start..end]) {
                    let mix = |i: usize| {
                        let base = i32::from(orig[i]);
                        let blurred = (left[i] * 256 + (right[i] - left[i]) * fx + 32768) >> 16;
                        base + (((blurred - base) * frost_fp + 128) >> 8)
                    };
                    let r0 = mix(0);
                    let r1 = mix(1);
                    let r2 = mix(2);
                    let max_c = r0.max(r1).max(r2);
                    let atten_fp = 256 - ((max_c * 166 + 128) >> 8);
                    let lift_fp = 256 + ((p.dark_lift_gain_fp * atten_fp + 128) >> 8);
                    let [m0, m1, m2] = [
                        ((r0 * lift_fp + 128) >> 8).min(255),
                        ((r1 * lift_fp + 128) >> 8).min(255),
                        ((r2 * lift_fp + 128) >> 8).min(255),
                    ];
                    fx += step;
                    let luma = (54 * m0 + 183 * m1 + 19 * m2 + 128) >> 8;
                    let s0 = ((luma + (((m0 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                        * p.dye_trans_fp[0]
                        + 128)
                        >> 8;
                    let s1 = ((luma + (((m1 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                        * p.dye_trans_fp[1]
                        + 128)
                        >> 8;
                    let s2 = ((luma + (((m2 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                        * p.dye_trans_fp[2]
                        + 128)
                        >> 8;
                    dst[0] = ((s0 * inv_tint_fp + bias_r_fp + 2048) >> 12).clamp(0, 255) as u8;
                    dst[1] = ((s1 * inv_tint_fp + bias_g_fp + 2048) >> 12).clamp(0, 255) as u8;
                    dst[2] = ((s2 * inv_tint_fp + bias_b_fp + 2048) >> 12).clamp(0, 255) as u8;
                    dst[3] = 255;
                }
                left = right;
                bx += 1;
                phase = 0;
                start = end;
            }
        } else {
            for (dst, &orig) in dst_row.iter_mut().zip(src_row.iter()) {
                let r0 = i32::from(orig[0]);
                let r1 = i32::from(orig[1]);
                let r2 = i32::from(orig[2]);
                let max_c = r0.max(r1).max(r2);
                let atten_fp = 256 - ((max_c * 166 + 128) >> 8);
                let lift_fp = 256 + ((p.dark_lift_gain_fp * atten_fp + 128) >> 8);
                let m0 = ((r0 * lift_fp + 128) >> 8).min(255);
                let m1 = ((r1 * lift_fp + 128) >> 8).min(255);
                let m2 = ((r2 * lift_fp + 128) >> 8).min(255);
                let luma = (54 * m0 + 183 * m1 + 19 * m2 + 128) >> 8;
                let s0 = ((luma + (((m0 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                    * p.dye_trans_fp[0]
                    + 128)
                    >> 8;
                let s1 = ((luma + (((m1 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                    * p.dye_trans_fp[1]
                    + 128)
                    >> 8;
                let s2 = ((luma + (((m2 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                    * p.dye_trans_fp[2]
                    + 128)
                    >> 8;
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

            let r0 = o0 + (((b0 - o0) * frost_fp + 128) >> 8);
            let r1 = o1 + (((b1 - o1) * frost_fp + 128) >> 8);
            let r2 = o2 + (((b2 - o2) * frost_fp + 128) >> 8);
            let max_c = r0.max(r1).max(r2);
            let atten_fp = 256 - ((max_c * 166 + 128) >> 8);
            let lift_fp = 256 + ((p.dark_lift_gain_fp * atten_fp + 128) >> 8);
            let m0 = ((r0 * lift_fp + 128) >> 8).min(255);
            let m1 = ((r1 * lift_fp + 128) >> 8).min(255);
            let m2 = ((r2 * lift_fp + 128) >> 8).min(255);
            let luma = (54 * m0 + 183 * m1 + 19 * m2 + 128) >> 8;
            let s0 = ((luma + (((m0 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                * p.dye_trans_fp[0]
                + 128)
                >> 8;
            let s1 = ((luma + (((m1 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                * p.dye_trans_fp[1]
                + 128)
                >> 8;
            let s2 = ((luma + (((m2 - luma) * sat_fp + 128) >> 8)).clamp(0, 255)
                * p.dye_trans_fp[2]
                + 128)
                >> 8;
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
            let frost_mix = p.interior_frost;
            rgb[0] += (frost_u[0] - rgb[0]) * frost_mix;
            rgb[1] += (frost_u[1] - rgb[1]) * frost_mix;
            rgb[2] += (frost_u[2] - rgb[2]) * frost_mix;
        }
        finish_glass_base(
            &mut rgb,
            p.dark_lift_gain,
            cfg.tint_rgb,
            p.dye_trans,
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
                p.glow_gains,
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
        let frost_mix = p.interior_frost;
        rgb[0] += (frost_u[0] - rgb[0]) * frost_mix;
        rgb[1] += (frost_u[1] - rgb[1]) * frost_mix;
        rgb[2] += (frost_u[2] - rgb[2]) * frost_mix;
    }

    let bg_alpha = orig_a.max(sharp_a).clamp(0.0, 1.0);
    finish_glass_base(
        &mut rgb,
        p.dark_lift_gain,
        cfg.tint_rgb,
        p.dye_trans,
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
            p.glow_gains,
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
fn total_rim_at(p: &GlassRasterParams, dir: [f32; 2], dist: f32, dome: f32) -> f32 {
    let cfg = p.cfg;
    let (diag, dir_rim, fresnel) = if cfg.rim_light > 0.0001 {
        const STUDIO_DIR: [f32; 2] = [
            -std::f32::consts::FRAC_1_SQRT_2,
            -std::f32::consts::FRAC_1_SQRT_2,
        ];
        let studio_dot = dir[0] * STUDIO_DIR[0] + dir[1] * STUDIO_DIR[1];
        let dy2 = dir[1] * dir[1];
        let dy4 = dy2 * dy2;
        let horiz_sky = 0.88 * dy4;
        let studio_diag = if p.vertical_sky_rim {
            0.92 * dy2
        } else {
            studio_dot.abs().max(horiz_sky)
        };
        let studio_echo = if p.vertical_sky_rim || studio_dot >= -0.05 {
            1.0
        } else {
            0.80 + (0.97 - 0.80) * dy4
        };
        let sd = (studio_diag * 1.08).clamp(0.0, 1.0);
        let studio_rim = if p.vertical_sky_rim {
            sd.powf(1.80)
        } else {
            (0.05 + 0.95 * sd.powf(1.80)) * studio_echo
        };
        let studio_fresnel_dir = if p.vertical_sky_rim {
            0.02 + 0.98 * studio_diag
        } else {
            (0.16 + 0.84 * studio_diag) * studio_echo
        };

        let (diag, rim_dir, fresnel_dir) = if p.cursor_lean > 1e-4 {
            let cursor_dot = dir[0] * p.cursor_dir[0] + dir[1] * p.cursor_dir[1];
            let facing = cursor_dot.clamp(0.0, 1.0);
            let away = (-cursor_dot).clamp(0.0, 1.0);
            let aimed_diag = facing.max(away).max(0.52 * dy2);
            let fd = (facing * 1.08).clamp(0.0, 1.0);
            let ad = (away * 1.08).clamp(0.0, 1.0);
            let aimed_rim = 0.05 + 0.95 * (fd.powf(1.80) + ad.powf(1.80) * 0.62);
            let aimed_fresnel_dir = 0.14 + 0.86 * (facing + away * 0.52);
            (
                studio_diag + (aimed_diag - studio_diag) * p.cursor_lean,
                studio_rim + (aimed_rim - studio_rim) * p.cursor_lean,
                studio_fresnel_dir + (aimed_fresnel_dir - studio_fresnel_dir) * p.cursor_lean,
            )
        } else {
            (studio_diag, studio_rim, studio_fresnel_dir)
        };

        let rim_boost = 1.0 + cfg.light.press_glow * 0.22;
        let fresnel_boost = 1.0 + cfg.light.press_glow * 0.18;
        let max_rim = if cfg.dark { 0.68 } else { 0.84 } * cfg.rim_light * rim_boost;
        let omd = 1.0 - dome;
        let omd2 = omd * omd;
        let fresnel_pow = if p.clear_like {
            let k = if cfg.convex_lens { 0.055 } else { 0.080 };
            omd2 * omd2 * omd2 * k
        } else {
            omd2 * omd.sqrt() * 0.185
        };
        let fresnel = (fresnel_pow * fresnel_dir * cfg.rim_light * fresnel_boost).clamp(0.0, 0.34);
        (diag, rim_dir * max_rim, fresnel)
    } else {
        (0.5, 0.0, 0.0)
    };

    let d = -dist;
    let rim_inner_rise = if p.inset_rim {
        1.0 + (smoothstep(0.16, 0.58, d) - 1.0) * p.hi_dpi
    } else {
        1.0
    };
    let diag_reach = (0.40 + (0.24 - 0.40) * p.hi_dpi) * diag;
    let lip_outer_end = if p.inset_rim {
        (1.25 + (1.52 - 1.25) * p.hi_dpi) + diag_reach
    } else {
        1.32 + diag_reach
    };
    let fall_start = if p.inset_rim {
        0.55 * p.hi_dpi
    } else {
        0.15 * p.hi_dpi
    };
    let rim_outer_fall = 1.0 - smoothstep(fall_start, lip_outer_end, d);
    let lip_profile = rim_inner_rise * rim_outer_fall;
    ((p.amb_lip + dir_rim) * lip_profile + fresnel).clamp(0.0, 0.94)
}

#[inline(always)]
fn bevel_at(p: &GlassRasterParams, pos_x: f32, pos_y: f32) -> Option<Bevel> {
    let cfg = p.cfg;
    let pos_iso_x = pos_x * p.inv_stretch;
    let (d_iso, r_gx_iso, r_gy_iso) =
        sd_round_box_with_grad(pos_iso_x, pos_y, p.half_iso[0], p.half_iso[1], p.radius);
    let r_gx_phys = r_gx_iso * p.inv_stretch;
    let r_norm = (r_gx_phys * r_gx_phys + r_gy_iso * r_gy_iso)
        .sqrt()
        .max(1e-4);
    let dist = d_iso / r_norm;
    let coverage = (0.5 - dist / p.px_size).clamp(0.0, 1.0);
    if coverage <= 0.0 {
        return None;
    }
    let dir = if p.same_field_r {
        [r_gx_phys / r_norm, r_gy_iso / r_norm]
    } else {
        let (_, fgx_iso, fgy_iso) =
            sd_round_box_with_grad(pos_iso_x, pos_y, p.half_iso[0], p.half_iso[1], p.field_r);
        let fgx_phys = fgx_iso * p.inv_stretch;
        let f_norm = (fgx_phys * fgx_phys + fgy_iso * fgy_iso).sqrt().max(1e-4);
        [fgx_phys / f_norm, fgy_iso / f_norm]
    };

    let bevel_x = (-dist / p.eff_bevel).clamp(0.0, 1.0);
    let edge = 1.0 - bevel_x;
    let dome = ((2.0 - bevel_x) * bevel_x).max(0.0).sqrt();
    let mut lens_bump = 0.0_f32;
    let signed_pull = if cfg.convex_lens {
        let rise_end = (p.lens_band * 0.42).max(3.0);
        let fall_start = (p.lens_band * 0.60).max(rise_end + 0.5);
        let rt = ((-dist - 0.35) / (rise_end - 0.35).max(1.5)).clamp(0.0, 1.0);
        let lens_rise = rt * (2.0 - rt);
        let lens_fall = 1.0 - smoothstep(fall_start, p.lens_band.max(fall_start + 1.5), -dist);
        lens_bump = lens_rise * lens_fall;
        p.lens_max_refract * lens_bump
    } else {
        let u = (-dist / p.std_rb).clamp(0.0, 1.0);
        let b = 1.0 - (0.68 * u.sqrt() + 0.32 * u);
        -(cfg.refraction * b * b)
    };

    let mag_scale = 1.0 + cfg.magnification * (1.0 - edge * edge);
    let frost_mix = if cfg.convex_lens {
        (p.eff_frost * 1.35 * smoothstep(0.04, 0.55, lens_bump.max(0.0))).clamp(0.0, 0.82)
    } else {
        (p.eff_frost * (0.76 + 0.24 * smoothstep(0.0, 0.42, bevel_x))).clamp(0.0, 1.0)
    };
    let graze = 1.0 - smoothstep(0.0, p.graze_w, -dist);
    let side_graze = if p.clear_like {
        0.55 + 0.45 * dir[0].abs()
    } else {
        0.20 + 0.80 * dir[0].abs()
    };
    let shade = (1.0 - graze * p.graze_amp * side_graze).max(0.0);

    let caustic = smoothstep(0.68, 1.0, edge)
        * dir[1].clamp(0.0, 1.0)
        * if cfg.dark { 0.018 } else { 0.024 }
        * p.presence;

    let total_rim = total_rim_at(p, dir, dist, dome);

    let outer_shade = if p.inset_rim && p.presence > 0.005 {
        let hair_reach = if cfg.convex_lens {
            0.46 + (0.74 - 0.46) * p.hi_dpi
        } else if p.capsule_button {
            0.46 + (0.76 - 0.46) * p.hi_dpi
        } else {
            0.42 + (0.62 - 0.42) * p.hi_dpi
        };
        if -dist < hair_reach {
            let hair = 1.0 - smoothstep(0.0, hair_reach, -dist);
            let press_hair = if cfg.convex_lens {
                0.0
            } else {
                cfg.light.press_glow * 0.10
            };
            let base_hair = if p.clear_like {
                if cfg.convex_lens {
                    if cfg.dark { 0.42 } else { 0.36 }
                } else if cfg.dark {
                    0.42 + press_hair
                } else {
                    0.34 + press_hair
                }
            } else if cfg.dark {
                0.44 + press_hair
            } else {
                0.36 + press_hair
            };
            let low_dpi_gate = if cfg.dark { 0.0 } else { 0.30 };
            let dpi_gate = low_dpi_gate + (1.0 - low_dpi_gate) * p.hi_dpi;
            1.0 - (hair * base_hair * p.presence * dpi_gate).clamp(0.0, 0.56)
        } else {
            1.0
        }
    } else {
        1.0
    };

    let offset = dir.map(|d| d * signed_pull);
    let disp_gain = p.disp_scale;
    Some(Bevel {
        coverage,
        mag_scale,
        pull: signed_pull,
        offset,
        dispersion: offset.map(|d| d * (p.eff_disp * disp_gain) * p.scale),
        frost_mix,
        tint_mix: cfg.tint_alpha * (1.0 - edge * 0.16 * (1.0 - p.dye_strength)),
        shade,
        caustic,
        total_rim,
        outer_shade,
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
        p.dark_lift_gain,
        cfg.tint_rgb,
        p.dye_trans,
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

    if let Some([pos_x, pos_y]) = press_at {
        apply_press_glow(
            &mut rgb,
            pos_x,
            pos_y,
            p.press_cx,
            p.press_cy,
            p.inv_glow_r_sq,
            p.glow_gains,
        );
    }

    if bevel.total_rim > 0.001 {
        let rim_max_c = rgb[0].max(rgb[1]).max(rgb[2]);
        let rim_min_c = rgb[0].min(rgb[1]).min(rgb[2]);
        let neutral_rim = 1.0 - smoothstep(0.42, 0.78, rim_max_c - rim_min_c);
        let clear_gain = if cfg.convex_lens {
            if cfg.dark { 1.05 } else { 0.65 }
        } else {
            1.15
        };
        let clear_lift = if cfg.convex_lens {
            if cfg.dark { 0.24 } else { 0.11 }
        } else {
            0.30
        };
        let frosted_gain = 1.08 + (1.82 - 1.08) * neutral_rim;
        let base_gain = if p.clear_like {
            clear_gain
        } else {
            frosted_gain
        };
        let self_gain = 1.0 + base_gain * bevel.total_rim;
        let white_lift =
            (if p.clear_like { clear_lift } else { 0.13 }) * bevel.total_rim * neutral_rim;
        for c in &mut rgb {
            let lin = (*c * *c * self_gain + white_lift).clamp(0.0, 1.0);
            *c = lin.sqrt();
        }
    }

    for c in &mut rgb {
        *c *= bevel.outer_shade;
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
        let shared = if p.inv_stretch >= 0.999 && !in_inner_y && p.half[0] > straight {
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
