fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    if progress <= 0.0 { return sample_first(uv); }
    if progress >= 1.0 { return sample_second(uv); }
    let angle = params.y;
    let feather = max(params.z, 0.002);
    let dir = vec2f(cos(angle), sin(angle));
    let span = abs(dir.x) + abs(dir.y);
    let proj = dot(uv - vec2f(0.5, 0.5), dir) / max(span, 0.001) + 0.5;
    let edge = progress * (1.0 + feather) - feather * 0.5;
    let mask = 1.0 - smoothstep(edge - feather * 0.5, edge + feather * 0.5, proj);
    let _unused = size.x;
    return mix(sample_first(uv), sample_second(uv), mask);
}
