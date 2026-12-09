fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let source = sample_first(uv);
    if source.a >= 1. { return source; }
    let dy = layer_texel_size().y;
    let pixel = dy * size.y;
    let radius = params.x;
    var squared = radius * radius;
    let steps = i32(ceil(radius / pixel)) - 1;
    for (var i = -steps; i <= steps; i++) {
        let proximity = sample_second(uv + vec2f(0., f32(i) * dy)).r;
        let horizontal = (1. - proximity) * radius;
        let vertical = f32(i) * pixel;
        squared = min(squared, horizontal * horizontal + vertical * vertical);
    }
    let falloff = 1. - sqrt(squared) / radius;
    let alpha = falloff * falloff;
    return source + (1. - source.a) * vec4f(params.yzw * alpha, alpha);
}
