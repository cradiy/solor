fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let source = sample_first(uv);
    if source.a == 0. || params.x == 0. { return source; }
    let center = (uv - 0.5) * size;
    let half_size = size * 0.5;
    let radial = center * (length(center) / dot(half_size, half_size));
    let offset = select(params.yz, radial, params.w != 0.) * params.x / size;
    let red = sample_first_linear(uv + offset);
    let blue = sample_first_linear(uv - offset);
    let alpha = vec2f(red.a, blue.a);
    let overlap = min(alpha, vec2f(source.a));
    let channels = source.rb * (1. - overlap / source.a)
        + vec2f(red.r, blue.b) * (overlap / max(alpha, vec2f(1e-20)));
    return vec4f(channels.x, source.g, channels.y, source.a);
}
