fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let start = min(floor(uv * size / params.x), ceil(size / params.x) - 1.) * params.x;
    let center = start + 0.5 * min(vec2f(params.x), size - start);
    let inset = min(layer_texel_size() * 0.5, vec2f(0.5));
    return mix(sample_first(uv), sample_first(clamp(center / size, inset, 1. - inset)), params.y);
}
