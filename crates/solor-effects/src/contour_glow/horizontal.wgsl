fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let dx = layer_texel_size().x;
    let pixel = dx * size.x;
    let radius = params.x;
    if radius <= 0. { return vec4f(0.); }
    var distance = radius;
    for (var i = 0; f32(i) * pixel < radius; i++) {
        let offset = vec2f(f32(i) * dx, 0.);
        if max(sample_first(uv - offset).a, sample_first(uv + offset).a) >= 0.5 {
            distance = f32(i) * pixel;
            break;
        }
    }
    return vec4f(1. - distance / radius, 0., 0., 1.);
}
