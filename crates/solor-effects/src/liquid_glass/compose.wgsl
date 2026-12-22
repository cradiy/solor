fn unpremul(c: vec4f) -> vec4f {
    return vec4f(c.rgb / max(c.a, 1e-4), c.a);
}

fn sample_sharp_rgba(uv: vec2f) -> vec4f {
    return sample_backdrop_linear(clamp(uv, vec2f(0.0), vec2f(0.9999)));
}

fn sample_sharp_rgb(uv: vec2f) -> vec3f {
    return unpremul(sample_sharp_rgba(uv)).rgb;
}

fn sd_round_box(p: vec2f, b: vec2f, r: f32) -> f32 {
    let q = abs(p) - b + r;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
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

    let convex_lens = radius_bits == 126u;
    let is_pill = radius_bits >= 126u;
    let half = size * 0.5;
    let max_r = min(half.x, half.y);
    let radius = select(min(f32(radius_bits), max_r), max_r, is_pill);

    let pos = (uv - 0.5) * size;
    let dist = sd_round_box(pos, half, radius);

    let px_size = max(layer_texel_size().x * size.x, 0.001);
    let coverage = clamp(0.5 - dist / px_size, 0.0, 1.0);
    if coverage <= 0.0 {
        return orig;
    }

    let eff_bevel = max(min(bevel, max_r), 1.0);
    let x = clamp(-dist / eff_bevel, 0.0, 1.0);
    let edge = 1.0 - x;
    let dome = sqrt(max((2.0 - x) * x, 0.0));
    // Past the bevel only magnification, frost, tint and lighting remain.
    let interior = !convex_lens && -dist >= max(eff_bevel, 3.5);
    var dir = vec2f(0.0);
    var signed_pull = 0.0;
    if !interior {
        let field_r = clamp(max(radius, eff_bevel), 1.0, max_r);
        let fd = sd_round_box(pos, half, field_r);
        let e = 1.0;
        let grad = vec2f(
            sd_round_box(pos + vec2f(e, 0.0), half, field_r) - fd,
            sd_round_box(pos + vec2f(0.0, e), half, field_r) - fd,
        );
        let fallback_dir = normalize(pos + vec2f(-0.001, -0.001));
        dir = select(normalize(grad + vec2f(1e-5)), fallback_dir, dot(grad, grad) < 1e-8);

        let band_ratio = mix(0.38, 0.78, smoothstep(18.0, 36.0, max_r));
        let std_rim_band = max(eff_bevel * band_ratio, 3.5);
        let std_bend = 1.0 - smoothstep(0.0, std_rim_band, -dist);
        let lens_band = max(eff_bevel, 4.0);
        let lens_u = clamp(-dist / lens_band, 0.0, 1.0);
        let lens_bump = 6.75 * lens_u * lens_u * (1.0 - lens_u);
        signed_pull = select(
            -refract * pow(std_bend, 1.6),
            min(refract, max_r * 0.45) * lens_bump,
            convex_lens,
        );
    }
    let pull_abs = abs(signed_pull);
    let mag_pos = pos / (1.0 + mag * (1.0 - edge * edge));

    let inv_size = 1.0 / max(size, vec2f(1.0));
    let bent_uv = 0.5 + (mag_pos + dir * signed_pull) * inv_size;
    let disp_gain = select(0.28, 0.40, convex_lens);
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

    var rgb = sharp_rgb;
    if frost > 0.005 {
        let frost_rgb = sample_previous_linear(clamp(bent_uv, vec2f(0.0), vec2f(0.9999)));
        let frost_unpremul = frost_rgb.rgb / max(frost_rgb.a, 1e-4);
        let frost_mix = clamp(frost * mix(0.78, 1.0, smoothstep(0.0, 0.55, x)), 0.0, 1.0);
        rgb = mix(sharp_rgb, frost_unpremul, frost_mix);
    }

    let bg_alpha = clamp(max(orig.a, sharp_a), 0.0, 1.0);
    rgb = mix(tint_rgb, rgb, bg_alpha);

    // Vibrancy boost & edge-thinning body tint.
    let luma = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
    rgb = clamp(mix(vec3f(luma), rgb, saturation), vec3f(0.0), vec3f(1.0));
    let tint_mix = tint_a * (1.0 - edge * 0.16);
    rgb = mix(rgb, tint_rgb, tint_mix);

    let presence = clamp((tint_a + frost + rim_light + min(refract * 0.16, 0.4)) * 2.5, 0.0, 1.0);
    // Subtle top sheen, whisper-soft bevel depth, and faint warm bottom caustic.
    let ny = clamp(pos.y / max(half.y, 1.0), -1.0, 1.0);
    let sheen_amp = select(
        select(0.035, 0.025, dark),
        select(0.012, 0.010, dark),
        convex_lens,
    ) * presence;
    let top_sheen = (1.0 - smoothstep(-0.9, 0.4, ny)) * sheen_amp;
    rgb = clamp(rgb + vec3f(top_sheen), vec3f(0.0), vec3f(1.0));

    if !interior {
        let inner_band_w = select(max(eff_bevel * 0.25, 1.0), max(eff_bevel * 0.32, 2.0), convex_lens);
        let inner_band = 1.0 - smoothstep(0.0, inner_band_w, -dist);
        let inner_depth = select(select(0.045, 0.11, dark), select(0.06, 0.14, dark), convex_lens) * presence;
        let top_weight = 0.4 + 0.6 * clamp(-dir.y * 0.5 + 0.5, 0.0, 1.0);
        let hx = (-dist - eff_bevel * 0.45) / max(eff_bevel * 0.26, 1.0);
        let ring = select(0.0, exp(-hx * hx) * select(0.035, 0.075, dark), convex_lens) * presence;
        rgb *= max(1.0 - inner_band * inner_depth * top_weight - ring, 0.0);

        let caustic = smoothstep(0.65, 1.0, edge) * clamp(dir.y, 0.0, 1.0) * select(0.035, 0.025, dark) * presence;
        rgb = clamp(rgb + vec3f(1.0, 0.94, 0.88) * caustic, vec3f(0.0), vec3f(1.0));

        // Crisp structural glass keyline so unlit dark & light edges stay clearly defined.
        let key_reach = select(0.95, 1.0, convex_lens);
        if -dist < key_reach && presence > 0.005 {
            let keyline = 1.0 - smoothstep(0.0, key_reach, -dist);
            let key_col = select(vec3f(0.0), vec3f(1.0), dark);
            let key_alpha = select(select(0.12, 0.24, dark), select(0.16, 0.28, dark), convex_lens) * presence;
            rgb = mix(rgb, key_col, keyline * key_alpha);
        }
    }

    // Subtle localized internal luminance pulse (no milky white wash).
    if press_glow > 0.005 {
        let press_delta = pos - (vec2f(lx, ly) - 0.5) * size;
        let glow_r = clamp(min(size.x, size.y) * 0.85, 32.0, 96.0);
        let falloff = exp(-dot(press_delta, press_delta) / (glow_r * glow_r));
        let g_at = press_glow * select(0.45, 0.58, dark) * falloff;
        let lum = max(dot(rgb, vec3f(0.2126, 0.7152, 0.0722)), 1e-4);
        let target_lum = pow(clamp(lum, 1e-4, 1.0), 1.0 / (1.0 + g_at));
        rgb = clamp(rgb * (target_lum / lum), vec3f(0.0), vec3f(1.0));
    }

    if !interior && rim_light > 0.0001 {
        // Directional specular rim glint (~1.25px lip) + Fresnel sheen.
        // Studio upper-left key + opposing echo blended in intensity space with cursor-aimed light
        // (smooth 360° orbit with zero opposing-vector cancellation).
        let studio_dir = vec2f(-0.70710678, -0.70710678);
        let studio_dot = dot(dir, studio_dir);
        let studio_diag = select(abs(studio_dot), max(abs(studio_dot), 0.52 * dir.y * dir.y), convex_lens);
        let studio_echo = select(0.58, 1.0, studio_dot >= 0.0);
        let studio_rim = pow(clamp(studio_diag * 1.12, 0.0, 1.0), 1.65) * studio_echo;
        let studio_fresnel_dir = (0.28 + 0.72 * studio_diag) * studio_echo;

        let raw_aim = vec2f(lx - 0.5, ly - 0.5);
        let aim_len_sq = dot(raw_aim, raw_aim);
        let cursor_dir = select(studio_dir, raw_aim * inverseSqrt(aim_len_sq), aim_len_sq > 1e-4);
        let cursor_dot = dot(dir, cursor_dir);
        let facing = clamp(cursor_dot, 0.0, 1.0);
        let away = clamp(-cursor_dot, 0.0, 1.0);
        let aimed_diag = select(max(facing, away), max(max(facing, away), 0.52 * dir.y * dir.y), convex_lens);
        let aimed_rim = pow(clamp(facing * 1.12, 0.0, 1.0), 1.65)
            + pow(clamp(away * 1.12, 0.0, 1.0), 1.65) * 0.55;
        let aimed_fresnel_dir = 0.22 + 0.78 * (facing + away * 0.45);

        let lean = clamp(cursor_lean, 0.0, 1.0);
        let diag = mix(studio_diag, aimed_diag, lean);
        let rim_dir = mix(studio_rim, aimed_rim, lean);
        let fresnel_dir = mix(studio_fresnel_dir, aimed_fresnel_dir, lean);

        let rim_boost = 1.0 + press_glow * 0.35;
        let fresnel_boost = 1.0 + press_glow * 0.45;
        let lip_width = 1.25 * sqrt(max(1.0, diag * 1.414));
        let along = max(-dist, 0.0) / lip_width;
        if along < 1.0 {
            let sheen = rim_dir * (1.0 - pow(along, 1.5));
            let max_rim = select(0.86, 0.78, dark) * rim_light * rim_boost;
            rgb = mix(rgb, vec3f(1.0), clamp(sheen * max_rim, 0.0, 0.96));
        }

        let fresnel_pow = select(pow(1.0 - dome, 4.0) * 0.24, pow(1.0 - dome, 5.0) * 0.14, convex_lens);
        let fresnel = fresnel_pow * fresnel_dir * rim_light * fresnel_boost;
        rgb = mix(rgb, vec3f(1.0), clamp(fresnel, 0.0, 0.55));
    }

    let out_alpha = clamp(orig.a + (1.0 - orig.a) * max(tint_a, 0.10 * presence), 0.0, 1.0);
    let out_glass = vec4f(rgb * out_alpha, out_alpha);
    return mix(orig, out_glass, coverage);
}
