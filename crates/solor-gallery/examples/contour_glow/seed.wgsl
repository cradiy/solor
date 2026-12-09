fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let threshold = params.x;
    let alpha = sample_first(uv).a;
    let directions = array(vec2f(1., 0.), vec2f(-1., 0.), vec2f(0., 1.), vec2f(0., -1.));
    var nearest = 2.;
    var seed = vec4f(0.);
    for (var i = 0u; i < 4u; i++) {
        let direction = directions[i];
        let neighbor = sample_first(uv + direction * layer_texel_size()).a;
        if (alpha >= threshold) != (neighbor >= threshold) {
            let t = (threshold - alpha) / (neighbor - alpha);
            if t < nearest {
                nearest = t;
                seed = encode_seed(direction * t);
            }
        }
    }
    return seed;
}
