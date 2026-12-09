fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let source = sample_first(uv);
    let seed = sample_second(uv);
    if seed.a == 0. { return source; }
    let distance = length(decode_seed(seed));
    let falloff = max(0., 1. - distance / params.x);
    let alpha = falloff * falloff;
    return source + (1. - source.a) * vec4f(params.yzw * alpha, alpha);
}
