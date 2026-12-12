fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    if progress <= 0.0 { return sample_first(uv); }
    if progress >= 1.0 { return sample_second(uv); }
    let origin = vec2f(params.y, params.z) * size;
    let amp = max(params.w, 0.0) * sin(progress * 3.14159265);
    let feather = 28.0;
    let max_delta = max(origin, size - origin);
    let max_r = length(max_delta) + amp;
    let radius = progress * (max_r + feather) - feather * 0.5;
    let delta = uv * size - origin;
    let dist = length(delta);
    let theta = atan2(delta.y, delta.x);
    let wave = sin(theta * 9.0 + progress * 6.2831853) * amp;
    let mask = 1.0 - smoothstep(radius + wave - feather * 0.5, radius + wave + feather * 0.5, dist);
    return mix(sample_first(uv), sample_second(uv), mask);
}
