fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    if progress <= 0.0 { return sample_first(uv); }
    if progress >= 1.0 { return sample_second(uv); }
    let origin = vec2f(params.y, params.z) * size;
    let feather = max(params.w, 1.0);
    let max_delta = max(origin, size - origin);
    let max_r = length(max_delta);
    let radius = progress * (max_r + feather) - feather * 0.5;
    let dist = length(uv * size - origin);
    let mask = 1.0 - smoothstep(radius - feather * 0.5, radius + feather * 0.5, dist);
    return mix(sample_first(uv), sample_second(uv), mask);
}
