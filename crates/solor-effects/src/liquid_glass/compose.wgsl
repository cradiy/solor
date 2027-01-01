fn unpremul(c: vec4f) -> vec4f {
    return vec4f(c.rgb / max(c.a, 1e-4), c.a);
}

fn sample_sharp_rgba(uv: vec2f) -> vec4f {
    return sample_backdrop_clamped(clamp(uv, vec2f(0.0), vec2f(0.9999)));
}

fn sample_sharp_rgb(uv: vec2f) -> vec3f {
    return unpremul(sample_sharp_rgba(uv)).rgb;
}

fn sd_elliptical_box_grad(p_iso: vec2f, b_iso: vec2f, r: f32, inv_stretch: f32) -> vec3f {
    let sx = select(1.0, -1.0, p_iso.x < 0.0);
    let sy = select(1.0, -1.0, p_iso.y < 0.0);
    let q = abs(p_iso) - b_iso + r;
    var d_iso: f32;
    var g_iso: vec2f;
    if q.x > 0.0 && q.y >= 0.0 {
        let len = length(q);
        d_iso = len - r;
        g_iso = select(
            vec2f(sx * 0.70710678, sy * 0.70710678),
            vec2f(sx * q.x, sy * q.y) / len,
            len > 1e-6,
        );
    } else if q.x > q.y {
        d_iso = q.x - r;
        g_iso = vec2f(sx, 0.0);
    } else {
        d_iso = q.y - r;
        g_iso = vec2f(0.0, sy);
    }
    let g_phys = vec2f(g_iso.x * inv_stretch, g_iso.y);
    let g_norm = max(length(g_phys), 1e-4);
    return vec3f(d_iso / g_norm, g_phys.x / g_norm, g_phys.y / g_norm);
}

fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let orig = sample_backdrop(uv);

    let p0 = u32(max(params.x, 0.0));
    let p1 = u32(max(params.y, 0.0));
    let p2 = u32(max(params.z, 0.0));
    let p3 = u32(max(params.w, 0.0));

    let tint_rgb = vec3f(
        f32((p0 >> 16u) & 255u),
        f32((p0 >> 8u) & 255u),
        f32(p0 & 255u),
    ) / 255.0;
    let tint_a = f32((p1 >> 18u) & 63u) / 63.0;
    let radius_bits = (p1 >> 11u) & 127u;
    let bevel = f32((p1 >> 6u) & 31u);
    let refract = f32(p1 & 63u) * 0.5;

    let frost = f32((p2 >> 18u) & 63u) / 63.0;
    let dispersion = f32((p2 >> 13u) & 31u) / 31.0;
    let mag = f32((p2 >> 9u) & 15u) * 0.01;
    let rim_light = f32((p2 >> 4u) & 31u) / 15.5;
    let saturation = 0.8 + f32((p2 >> 1u) & 7u) * 0.1;
    let dark = (p2 & 1u) != 0u;

    let lx = f32((p3 >> 18u) & 63u) / 63.0;
    let ly = f32((p3 >> 12u) & 63u) / 63.0;
    let cursor_lean = f32((p3 >> 6u) & 63u) / 63.0;
    let press_glow = f32(p3 & 63u) / 63.0;

    let convex_lens = radius_bits >= 96u && radius_bits <= 126u;
    let is_pill = radius_bits >= 96u;
    let cap_stretch = select(1.0, 1.0 + f32(126u - radius_bits) / 30.0, convex_lens);
    let inv_stretch = 1.0 / cap_stretch;
    let half = size * 0.5;
    let half_iso = vec2f(half.x * inv_stretch, half.y);
    let max_r = min(half_iso.x, half_iso.y);
    let radius = select(min(f32(radius_bits), max_r), max_r, is_pill);

    let pos = (uv - 0.5) * size;
    let pos_iso = vec2f(pos.x * inv_stretch, pos.y);
    let dg = sd_elliptical_box_grad(pos_iso, half_iso, radius, inv_stretch);
    let dist = dg.x;

    let px_size = max(layer_texel_size().x * size.x, 0.001);
    let coverage = clamp(0.5 - dist / px_size, 0.0, 1.0);
    if coverage <= 0.0 {
        return orig;
    }

    let eff_bevel = max(min(bevel, max_r), 1.0);
    let x = clamp(-dist / eff_bevel, 0.0, 1.0);
    let edge = 1.0 - x;
    let dome = sqrt(max((2.0 - x) * x, 0.0));
    let interior = !convex_lens && -dist >= max(eff_bevel, 3.5);
    var dir = vec2f(0.0);
    var signed_pull = 0.0;
    var lens_bump = 0.0;
    if !interior {
        let field_r = clamp(max(radius, eff_bevel), 1.0, max_r);
        let fdg = select(
            sd_elliptical_box_grad(pos_iso, half_iso, field_r, inv_stretch),
            dg,
            abs(field_r - radius) < 1e-4,
        );
        dir = fdg.yz;

        let band_ratio = mix(0.36, 0.54, smoothstep(16.0, 32.0, max_r));
        let std_rim_band = max(eff_bevel * band_ratio, 3.5);
        let std_u = clamp(-dist / std_rim_band, 0.0, 1.0);
        let std_bend = 1.0 - (0.68 * sqrt(std_u) + 0.32 * std_u);
        let meniscus = std_bend * std_bend;
        let lens_band = max(min(eff_bevel, max_r * 0.72), 5.0);
        let rise_end = max(lens_band * 0.42, 3.0);
        let fall_start = max(lens_band * 0.60, rise_end + 0.5);
        let rt = clamp((-dist - 0.35) / max(rise_end - 0.35, 1.5), 0.0, 1.0);
        let lens_rise = rt * (2.0 - rt);
        let lens_fall = 1.0 - smoothstep(fall_start, max(lens_band, fall_start + 1.5), -dist);
        lens_bump = lens_rise * lens_fall;
        signed_pull = select(
            -refract * meniscus,
            min(refract, max_r * 0.45) * lens_bump,
            convex_lens,
        );
    }
    let pull_abs = abs(signed_pull);
    let mag_pos = pos / (1.0 + mag * (1.0 - edge * edge));

    let inv_size = 1.0 / max(size, vec2f(1.0));
    let bent_uv = 0.5 + (mag_pos + dir * signed_pull) * inv_size;
    let disp_gain = select(0.28, 0.46, convex_lens);
    let eff_disp = dispersion * (1.0 - frost * 0.80);
    let disp_uv = dir * signed_pull * (eff_disp * disp_gain) * inv_size;

    var sharp_rgb: vec3f;
    var sharp_a: f32;
    if eff_disp > 0.005 && pull_abs > 0.25 {
        let s0 = sample_sharp_rgb(bent_uv + disp_uv);
        let s1 = sample_sharp_rgb(bent_uv + disp_uv * 0.6667);
        let s2 = sample_sharp_rgb(bent_uv + disp_uv * 0.3333);
        let g_sample = sample_sharp_rgba(bent_uv);
        let s3 = unpremul(g_sample).rgb;
        let s4 = sample_sharp_rgb(bent_uv - disp_uv * 0.3333);
        let s5 = sample_sharp_rgb(bent_uv - disp_uv * 0.6667);
        let s6 = sample_sharp_rgb(bent_uv - disp_uv);
        sharp_rgb = vec3f(
            (s0.r + s1.r * 0.6667 + s2.r * 0.3333) * 0.5,
            (s1.g * 0.3333 + s2.g * 0.6667 + s3.g + s4.g * 0.6667 + s5.g * 0.3333) / 3.0,
            (s4.b * 0.3333 + s5.b * 0.6667 + s6.b) * 0.5,
        );
        sharp_a = g_sample.a;
    } else {
        let sharp_sample = sample_sharp_rgba(bent_uv);
        sharp_rgb = unpremul(sharp_sample).rgb;
        sharp_a = sharp_sample.a;
    }

    let inv_f = 1.0 - clamp(frost, 0.0, 1.0);
    let inv_f2 = inv_f * inv_f;
    let eff_frost = clamp(1.0 - inv_f * inv_f2, 0.0, 1.0);
    let clear_like = convex_lens || frost < 0.25;

    var rgb = sharp_rgb;
    if frost > 0.005 {
        let frost_rgb = sample_previous_clamped(clamp(bent_uv, vec2f(0.0), vec2f(0.9999)));
        let frost_unpremul = frost_rgb.rgb / max(frost_rgb.a, 1e-4);
        let std_frost_mix = clamp(eff_frost * mix(0.76, 1.0, smoothstep(0.0, 0.42, x)), 0.0, 1.0);
        let lens_rim_mix = clamp(eff_frost * 1.35 * smoothstep(0.04, 0.55, lens_bump), 0.0, 0.82);
        let frost_mix = select(std_frost_mix, lens_rim_mix, convex_lens);
        rgb = mix(sharp_rgb, frost_unpremul, frost_mix);
    }

    let max_c = max(rgb.r, max(rgb.g, rgb.b));
    let dark_lift = select(
        1.0,
        1.0 + 0.24 * eff_frost * (1.0 - max_c * 0.65),
        dark && !clear_like,
    );
    rgb = clamp(rgb * dark_lift, vec3f(0.0), vec3f(1.0));

    let bg_alpha = clamp(max(orig.a, sharp_a), 0.0, 1.0);
    rgb = mix(tint_rgb, rgb, bg_alpha);

    let luma = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
    rgb = clamp(mix(vec3f(luma), rgb, saturation), vec3f(0.0), vec3f(1.0));
    let tint_mix = tint_a * (1.0 - edge * 0.16);
    rgb = mix(rgb, tint_rgb, tint_mix);

    let presence = clamp((tint_a + frost + rim_light + min(refract * 0.16, 0.4)) * 2.5, 0.0, 1.0);
    let ny = clamp(pos.y / max(half.y, 1.0), -1.0, 1.0);
    let sheen_amp = select(
        select(0.020, 0.016, dark),
        select(0.008, 0.006, dark),
        convex_lens,
    ) * presence;
    let top_sheen = (1.0 - smoothstep(-0.9, 0.4, ny)) * sheen_amp;
    rgb = clamp(rgb + vec3f(top_sheen), vec3f(0.0), vec3f(1.0));

    if !interior {
        // Subtle outer-wall grazing Fresnel darkening without carving an inner dark moat.
        let graze_w = select(1.10, 1.35, clear_like);
        let graze = 1.0 - smoothstep(0.0, graze_w, -dist);
        let clear_graze = select(
            select(0.11, 0.16, dark),
            select(0.035, 0.055, dark),
            convex_lens,
        );
        let graze_amp = select(
            select(0.045, 0.085, dark),
            clear_graze,
            clear_like,
        ) * presence;
        let side_graze = select(0.20 + 0.80 * abs(dir.x), 0.55 + 0.45 * abs(dir.x), clear_like);
        rgb *= max(1.0 - graze * graze_amp * side_graze, 0.0);

        let caustic = smoothstep(0.68, 1.0, edge) * clamp(dir.y, 0.0, 1.0) * select(0.024, 0.018, dark) * presence;
        rgb = clamp(rgb + vec3f(1.0, 0.94, 0.88) * caustic, vec3f(0.0), vec3f(1.0));
    }

    // Localized touch-point luminance & chromatic liquid shimmer bloom.
    if press_glow > 0.005 {
        let press_delta = pos - (vec2f(lx, ly) - 0.5) * size;
        let glow_r = clamp(max(size.x, size.y) * 0.72, 36.0, 128.0);
        let falloff = exp(-dot(press_delta, press_delta) / (glow_r * glow_r));
        let g_at = press_glow * select(0.55, 0.68, dark) * falloff;
        let lum = max(dot(rgb, vec3f(0.2126, 0.7152, 0.0722)), 1e-4);
        let ratio = pow(clamp(lum, 1e-4, 1.0), 1.0 / (1.0 + g_at)) / lum;
        let lifted = clamp(rgb * ratio, vec3f(0.0), vec3f(1.0));
        let bloom_vivid = clamp(lifted * 1.25 + vec3f(0.22), vec3f(0.0), vec3f(1.0));
        let bloom_tint = mix(bloom_vivid, vec3f(1.0), 0.34);
        let bloom = press_glow * select(0.26, 0.22, dark) * falloff;
        rgb = clamp(lifted + (vec3f(1.0) - lifted) * bloom_tint * bloom, vec3f(0.0), vec3f(1.0));
    }

    if !interior {
        let hi_dpi = clamp((0.85 - px_size) / 0.50, 0.0, 1.0);
        let amb_gate = 1.0 - clamp(rim_light * 0.86, 0.0, 0.86);
        let amb_lip = select(0.025, 0.16, dark) * select(0.30, 1.0, clear_like) * amb_gate * presence;

        var diag = 0.5;
        var dir_rim = 0.0;
        var fresnel = 0.0;
        if rim_light > 0.0001 {
            let studio_dir = vec2f(-0.70710678, -0.70710678);
            let studio_dot = dot(dir, studio_dir);
            let dy2 = dir.y * dir.y;
            let dy4 = dy2 * dy2;
            let horiz_sky = 0.88 * dy4;
            let studio_diag = select(max(abs(studio_dot), horiz_sky), 0.92 * dy2, convex_lens);
            let echo_back = mix(0.80, 0.97, dy4);
            let studio_echo = select(select(echo_back, 1.0, studio_dot >= -0.05), 1.0, convex_lens);
            let studio_rim = (select(0.05, 0.0, convex_lens)
                + select(0.95, 1.0, convex_lens) * pow(clamp(studio_diag * 1.08, 0.0, 1.0), 1.80))
                * studio_echo;
            let studio_fresnel_dir = (select(0.16, 0.02, convex_lens)
                + select(0.84, 0.98, convex_lens) * studio_diag)
                * studio_echo;

            let raw_aim = vec2f(lx - 0.5, ly - 0.5);
            let aim_len_sq = dot(raw_aim, raw_aim);
            let cursor_dir = select(studio_dir, raw_aim * inverseSqrt(aim_len_sq), aim_len_sq > 1e-4);
            let cursor_dot = dot(dir, cursor_dir);
            let facing = clamp(cursor_dot, 0.0, 1.0);
            let away = clamp(-cursor_dot, 0.0, 1.0);
            let aimed_diag = max(max(facing, away), 0.52 * dy2);
            let aimed_rim = 0.05 + 0.95 * (pow(clamp(facing * 1.08, 0.0, 1.0), 1.80)
                + pow(clamp(away * 1.08, 0.0, 1.0), 1.80) * 0.62);
            let aimed_fresnel_dir = 0.14 + 0.86 * (facing + away * 0.52);

            let lean = clamp(max(cursor_lean, press_glow * 0.72), 0.0, 1.0);
            diag = mix(studio_diag, aimed_diag, lean);
            let rim_dir = mix(studio_rim, aimed_rim, lean);
            let fresnel_dir = mix(studio_fresnel_dir, aimed_fresnel_dir, lean);

            let rim_boost = 1.0 + press_glow * 0.65;
            let fresnel_boost = 1.0 + press_glow * 0.55;
            let max_rim = select(0.84, 0.68, dark) * rim_light * rim_boost;
            dir_rim = rim_dir * max_rim;

            let omd = 1.0 - dome;
            let omd2 = omd * omd;
            let fresnel_pow = select(
                omd2 * sqrt(omd) * 0.185,
                omd2 * omd2 * omd2 * select(0.080, 0.055, convex_lens),
                clear_like,
            );
            fresnel = clamp(fresnel_pow * fresnel_dir * rim_light * fresnel_boost, 0.0, 0.34);
        }

        // Frosted Regular glass has a crisp flush outer specular rim (0..1.35pt), whereas Clear
        // droplets have a thin inset specular lip inside a crisp dark contact hairline.
        let rim_inner_rise = select(
            1.0,
            mix(1.0, smoothstep(0.16, 0.58, -dist), hi_dpi),
            clear_like,
        );
        let diag_reach = mix(0.40, 0.24, hi_dpi) * diag;
        let lip_outer_end = select(
            1.32 + diag_reach,
            mix(1.25, 1.52, hi_dpi) + diag_reach,
            clear_like,
        );
        let fall_start = select(0.15 * hi_dpi, 0.55 * hi_dpi, clear_like);
        let rim_outer_fall = 1.0 - smoothstep(fall_start, lip_outer_end, -dist);
        let lip_profile = rim_inner_rise * rim_outer_fall;

        let total_rim = clamp((amb_lip + dir_rim) * lip_profile + fresnel, 0.0, 0.94);
        if total_rim > 0.001 {
            let clear_gain = select(1.15, select(0.65, 1.05, dark), convex_lens);
            let clear_lift = select(0.30, select(0.11, 0.24, dark), convex_lens);
            let self_gain = 1.0 + select(1.82, clear_gain, clear_like) * total_rim;
            let white_lift = select(0.13, clear_lift, clear_like) * total_rim;
            let lin = clamp(rgb * rgb * self_gain + vec3f(white_lift), vec3f(0.0), vec3f(1.0));
            rgb = sqrt(lin);
        }

        // Crisp dark grazing contact hairline on Clear droplets (Regular glass stays flush).
        if clear_like {
            let hair_reach = select(mix(0.42, 0.62, hi_dpi), mix(0.46, 0.74, hi_dpi), convex_lens);
            if -dist < hair_reach && presence > 0.005 {
                let hair = 1.0 - smoothstep(0.0, hair_reach, -dist);
                let base_hair = select(
                    select(0.28, 0.36, dark),
                    select(0.36, 0.42, dark),
                    convex_lens,
                );
                let dpi_gate = mix(select(0.30, 0.0, dark), 1.0, hi_dpi);
                let hair_alpha = clamp(hair * base_hair * presence * dpi_gate, 0.0, 0.56);
                rgb *= 1.0 - hair_alpha;
            }
        }
    }

    let out_alpha = clamp(orig.a + (1.0 - orig.a) * max(tint_a, 0.10 * presence), 0.0, 1.0);
    let out_glass = vec4f(rgb * out_alpha, out_alpha);
    return mix(orig, out_glass, coverage);
}
