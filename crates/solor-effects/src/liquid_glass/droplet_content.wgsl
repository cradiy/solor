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
    let cap_stretch = clamp(max(params.x, 1.0), 1.0, 2.0);
    let bevel = max(params.y, 0.0);
    let refract = max(params.z, 0.0);
    let dark = params.w < 0.0;
    let disp = abs(params.w);

    let inv_stretch = 1.0 / cap_stretch;
    let half = size * 0.5;
    let half_iso = vec2f(half.x * inv_stretch, half.y);
    let max_r = min(half_iso.x, half_iso.y);
    let pos = (uv - 0.5) * size;
    let dg = sd_elliptical_box_grad(vec2f(pos.x * inv_stretch, pos.y), half_iso, max_r, inv_stretch);
    let dist = dg.x;
    let rim_mask = smoothstep(0.45, 1.35, -dist);
    if rim_mask <= 0.0 {
        return vec4f(0.0);
    }

    let eff_bevel = min(bevel, max_r * 0.68);
    if eff_bevel <= 0.5 || refract <= 0.02 || -dist >= eff_bevel {
        return sample_first(uv) * rim_mask;
    }

    let dir = dg.yz;
    let lateral = 0.28 + 0.72 * dir.x * dir.x;
    let u = clamp(-dist / eff_bevel, 0.0, 1.0);
    let omu = 1.0 - u;
    let dome_fall = 1.0 - u * u;
    let max_pull = min(refract * 0.74, eff_bevel * 0.50);
    let pull = max_pull * lateral * dome_fall * dome_fall;
    let inv_size = 1.0 / max(size, vec2f(1.0));
    let center_uv = uv - dir * (pull * inv_size);

    let disp_amt = disp * lateral * omu * (1.0 - 0.30 * u);
    if disp_amt <= 0.04 {
        return sample_first_linear(center_uv) * rim_mask;
    }

    let step_rad = dir * (disp_amt * inv_size);
    let step_y = vec2f(0.0, disp_amt * 0.65 * inv_size.y);
    let s_out = sample_first_linear(center_uv + step_rad);
    let s_mid = sample_first_linear(center_uv);
    let s_in = sample_first_linear(center_uv - step_rad);
    let s_up = sample_first_linear(center_uv - step_y);
    let s_dn = sample_first_linear(center_uv + step_y);

    let neighbor_a = max(max(s_out.a, s_in.a), max(s_up.a, s_dn.a));
    let env_a = max(
        s_mid.a,
        max(max(s_out.a, s_in.a) * 0.84, max(s_up.a, s_dn.a) * 0.74),
    );
    let avg_a = 0.24 * s_out.a + 0.36 * s_mid.a + 0.24 * s_in.a + 0.08 * s_up.a + 0.08 * s_dn.a;
    let thick_overlap = clamp(0.46 + 0.48 * s_mid.a * neighbor_a, 0.46, 0.94);
    let out_a = clamp(mix(avg_a, env_a, thick_overlap), 0.0, 1.0);
    if out_a <= 1e-4 {
        return vec4f(0.0);
    }

    let outer_edge = clamp(s_in.a - s_out.a, 0.0, 1.0);
    let inner_edge = clamp(s_out.a - s_in.a, 0.0, 1.0);
    let top_edge = clamp(s_dn.a - s_up.a, 0.0, 1.0);
    let bot_edge = clamp(s_up.a - s_dn.a, 0.0, 1.0);
    let rim_caustic = 1.0 - smoothstep(2.5, 10.5, -dist);

    var outer_w = outer_edge * (0.72 + 0.24 * rim_caustic);
    var top_w = top_edge * (1.0 - outer_edge * 0.65) * 0.68;
    var inner_w = max(inner_edge * 0.80, bot_edge * (1.0 - outer_edge * 0.65) * 0.62);
    let total_f = outer_w + top_w + inner_w;
    if total_f > 0.95 {
        let s = 0.95 / total_f;
        outer_w *= s;
        top_w *= s;
        inner_w *= s;
    }
    let core_w = clamp(1.0 - (outer_w + top_w + inner_w), 0.05, 1.0);
    let w_sum = max(s_in.a + 1.6 * s_mid.a + s_out.a + 0.4 * (s_up.a + s_dn.a), 1e-4);
    let base_unpremul = (s_in.rgb + 1.6 * s_mid.rgb + s_out.rgb + 0.4 * (s_up.rgb + s_dn.rgb)) / w_sum;
    let core_rgb = clamp(base_unpremul, vec3f(0.0), vec3f(1.0)) * out_a;
    let outer_color = select(vec3f(0.96, 0.84, 0.16), vec3f(0.10, 0.88, 0.56), dark);
    let top_color = vec3f(0.30, 0.34, 1.00);
    let inner_color = vec3f(0.05, 0.78, 1.00);
    let fringe_rgb = (outer_color * outer_w + top_color * top_w + inner_color * inner_w) * out_a;
    let out_rgb = clamp(core_rgb * core_w + fringe_rgb, vec3f(0.0), vec3f(out_a));
    return vec4f(out_rgb, out_a) * rim_mask;
}
