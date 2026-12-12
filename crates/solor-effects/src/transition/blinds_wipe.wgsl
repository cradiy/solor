fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    if progress <= 0.0 { return sample_first(uv); }
    if progress >= 1.0 { return sample_second(uv); }
    let slats = max(round(params.y), 2.0);
    let angle = params.z;
    let feather = max(params.w, 0.005);
    let dir = vec2f(cos(angle), sin(angle));
    let span = max(abs(dir.x) + abs(dir.y), 0.001);
    let proj = clamp(dot(uv - vec2f(0.5, 0.5), dir) / span + 0.5, 0.0, 0.9999);
    let scaled = proj * slats;
    let cell = floor(scaled);
    let local = fract(scaled);
    let delay = (cell / max(slats - 1.0, 1.0)) * 0.45;
    let slat_t = clamp((progress - delay) / 0.55, 0.0, 1.0);
    let edge = slat_t * (1.0 + feather) - feather * 0.5;
    let mask = 1.0 - smoothstep(edge - feather * 0.5, edge + feather * 0.5, local);
    let _unused = size.x;
    return mix(sample_first(uv), sample_second(uv), mask);
}
