fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    if progress <= 0.0 { return sample_first(uv); }
    if progress >= 1.0 { return sample_second(uv); }
    let origin = vec2f(params.y, params.z) * size;
    let strength = max(params.w, 0.0);
    let feather = 44.0;
    let max_delta = max(origin, size - origin);
    let max_r = length(max_delta);
    let radius = progress * (max_r + feather) - feather * 0.5;
    let delta = uv * size - origin;
    let dist = length(delta);
    let mask = 1.0 - smoothstep(radius - feather * 0.5, radius + feather * 0.5, dist);
    let band = (dist - radius) / 34.0;
    let ring_px = exp(-(band * band)) * sin(progress * 3.14159265) * strength;
    if ring_px < 0.05 {
        return mix(sample_first(uv), sample_second(uv), mask);
    }
    let dir = select(vec2f(1.0, 0.0), delta / dist, dist > 0.001);
    let safe_size = max(size, vec2f(1.0));
    let uv_min = vec2f(0.001);
    let uv_max = vec2f(0.999);
    let old_uv = clamp(uv + dir * (ring_px * 0.65 / safe_size), uv_min, uv_max);
    let new_uv = clamp(uv - dir * (ring_px * 0.85 / safe_size), uv_min, uv_max);
    let shift = dir * (ring_px * 0.45 / safe_size);
    let old_col = sample_first_linear(old_uv);
    let new_r = sample_second_linear(clamp(new_uv + shift, uv_min, uv_max));
    let new_g = sample_second_linear(new_uv);
    let new_b = sample_second_linear(clamp(new_uv - shift, uv_min, uv_max));
    let new_col = vec4f(new_r.r, new_g.g, new_b.b, new_g.a);
    return mix(old_col, new_col, mask);
}
