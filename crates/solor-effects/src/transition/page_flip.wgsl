const PI: f32 = 3.14159265;

fn flip_shade(c: vec4f, shade: f32, spec: f32) -> vec4f {
    let lit = min(c.rgb * shade + vec3f(spec * c.a), vec3f(c.a));
    return vec4f(lit, c.a);
}

fn flip_over(top: vec4f, cov: f32, bottom: vec4f) -> vec4f {
    let t = top * clamp(cov, 0.0, 1.0);
    return t + bottom * (1.0 - t.a);
}

fn flip_sample(is_second: bool, uv: vec2f) -> vec4f {
    if is_second {
        return sample_second_linear(uv);
    }
    return sample_first_linear(uv);
}

fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let p = clamp(params.x, 0.0, 1.0);
    if p <= 0.0005 {
        return sample_first_linear(uv);
    }
    if p >= 0.9995 {
        return sample_second_linear(uv);
    }

    let perspective = max(params.y, 1.6);
    let shadow_strength = clamp(params.z, 0.0, 1.0);
    let packed = u32(max(params.w, 0.0) + 0.5);
    let is_vertical = (packed & 1u) != 0u;
    let is_previous = (packed & 2u) != 0u;

    let w = max(size.x, 1.0);
    let h = max(size.y, 1.0);

    // Canonical axis coordinates `(u, v) in [-1, 1]^2`:
    //   `u > 0`: source half that lifts up during `0.0 -> 0.5`
    //   `u < 0`: destination half where the flipped leaf lands during `0.5 -> 1.0`
    let raw_u = select(uv.x * 2.0 - 1.0, uv.y * 2.0 - 1.0, is_vertical);
    let v = select(uv.y * 2.0 - 1.0, uv.x * 2.0 - 1.0, is_vertical);
    let u = select(raw_u, -raw_u, is_previous);

    let axis_half_px = select(w * 0.5, h * 0.5, is_vertical);
    let cross_half_px = select(h * 0.5, w * 0.5, is_vertical);

    let theta = p * PI;
    let cos_t = cos(theta);
    let sin_t = sin(theta);

    // 1. Flat underlying half-pages visible beneath the rotating rigid leaf.
    let under_is_second = u >= 0.0;
    let under_col = flip_sample(under_is_second, uv);

    // Dynamic shadow cast by the rotating leaf onto the underlying half it hovers over.
    var under_shade = 1.0;
    if p < 0.5 && u >= 0.0 {
        // Lifting off the `u > 0` half: deepest near the hinge, softening as theta approaches 90 deg.
        let lift = 1.0 - p * 2.0;
        let reach = max(cos_t, 0.05);
        let dist_t = clamp(u / (reach + 0.35), 0.0, 1.0);
        let falloff = (1.0 - dist_t) * (1.0 - dist_t);
        under_shade = 1.0 - 0.52 * shadow_strength * (0.35 + 0.65 * lift) * (0.25 + 0.75 * falloff);
    } else if p >= 0.5 && u <= 0.0 {
        // Landing onto the `u < 0` half: shadow builds as the leaf descends.
        let land = (p - 0.5) * 2.0;
        let reach = max(-cos_t, 0.05);
        let dist_t = clamp((-u) / (reach + 0.35), 0.0, 1.0);
        let falloff = (1.0 - dist_t) * (1.0 - dist_t);
        under_shade = 1.0 - 0.52 * shadow_strength * (0.35 + 0.65 * land) * (0.25 + 0.75 * falloff);
    }

    // Subtle hinge crease shadow fading cleanly to 0 at endpoints so there is zero end pop.
    let hinge_dist_px = abs(u) * axis_half_px;
    let hinge_g = clamp(1.0 - hinge_dist_px / max(axis_half_px * 0.04, 8.0), 0.0, 1.0);
    let hinge_shade = 1.0 - 0.16 * shadow_strength * sin_t * hinge_g * hinge_g;

    var out = flip_shade(under_col, under_shade * hinge_shade, 0.0);

    // 2. Active rotating 3D rigid leaf.
    let in_first_half = p < 0.5;
    let on_active_side = select(u <= 0.0, u >= 0.0, in_first_half);
    if !on_active_side {
        return out;
    }

    let denom = perspective * cos_t + u * sin_t;
    if abs(denom) < 1e-4 {
        return out;
    }
    let s = (perspective * u) / denom;
    let z = s * sin_t;
    let persp_scale = (perspective - z) / perspective;
    if persp_scale <= 0.08 {
        return out;
    }
    let t = v * persp_scale;

    // Analytic screen-space pixel footprint for razor-sharp 1px anti-aliased 3D trapezoid edges.
    let du_px = 1.0 / max(axis_half_px, 1.0);
    let dv_px = 1.0 / max(cross_half_px, 1.0);
    let ds_du = abs((perspective * perspective * cos_t) / (denom * denom));
    let s_aa = max(ds_du * du_px, 1e-4);
    let t_aa = max(persp_scale * dv_px, 1e-4);

    // Hinge edge (`s == 0`) stays crisp; outer tip (`s == 1`) and side edges (`|t| == 1`) are AA'd.
    let cov_s = smoothstep(-s_aa, s_aa, s) * smoothstep(-s_aa, s_aa, 1.0 - s);
    let cov_t = smoothstep(-t_aa, t_aa, 1.0 - abs(t));
    let leaf_cov = cov_s * cov_t;

    if leaf_cov > 0.001 {
        let leaf_u = select(-s, s, in_first_half);
        let mapped_raw_u = select(leaf_u, -leaf_u, is_previous);
        let su = clamp(mapped_raw_u * 0.5 + 0.5, 0.0, 1.0);
        let sv = clamp(t * 0.5 + 0.5, 0.0, 1.0);
        let sample_uv = select(vec2f(su, sv), vec2f(sv, su), is_vertical);

        let leaf_col = flip_sample(!in_first_half, sample_uv);
        let facing = abs(cos_t);
        // Smooth cosine Lambertian shading + subtle glossy specular sweep at mid-tilt.
        let leaf_shade = (0.44 + 0.56 * facing) * mix(1.0, hinge_shade, 0.45);
        let spec_peak = max(1.0 - abs(facing - 0.58) * 3.2, 0.0);
        let spec = 0.075 * sin_t * spec_peak * spec_peak * (1.0 - 0.4 * s);
        out = flip_over(flip_shade(leaf_col, leaf_shade, spec), leaf_cov, out);
    }

    return out;
}
