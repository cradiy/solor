fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let source = sample_first(uv);
    if params.x <= 0. { return source; }
    let seed = sample_second(uv);
    if seed.a == 0. { return source; }
    let distance = length(decode_seed(seed));
    let falloff = max(0., 1. - distance / params.x);
    return add_glow(source, falloff, params);
}
