fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let edge = u32(params.z);
    let p = uv * size;
    let distance = vec4f(p.y, size.y - p.y, p.x, size.x - p.x)[edge];
    let radius = params.y * (1. - smoothstep(0., params.x, distance));
    if radius <= 0. { return read_color(uv); }

    let horizontal = (edge < 2u) == parallel;
    let texel = layer_texel_size();
    let step_size = select(texel.y * size.y, texel.x * size.x, horizontal);
    let taps = i32(clamp(ceil(radius / step_size), 1., 24.));
    let delta = select(vec2f(0., radius / size.y), vec2f(radius / size.x, 0.), horizontal);
    let inset = min(texel * 0.5, vec2f(0.5));
    var sum = read_color(uv);
    var weights = 1.;
    for (var i = 1; i <= taps; i++) {
        let t = f32(i) / f32(taps);
        let weight = exp(-4.5 * t * t);
        let a = clamp(uv - t * delta, inset, 1. - inset);
        let b = clamp(uv + t * delta, inset, 1. - inset);
        sum += (read_color(a) + read_color(b)) * weight;
        weights += 2. * weight;
    }
    return sum / weights;
}
