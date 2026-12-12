fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    let _unused = size.x;
    return mix(sample_first(uv), sample_second(uv), progress);
}
