fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let texel = layer_texel_size();
    var best = vec2f(0.);
    var nearest = 1e10;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let step = vec2f(f32(x), f32(y)) * params.x;
            let seed = sample_second(uv + step * texel);
            if seed.a == 0. { continue; }
            let delta = step + decode_seed(seed);
            let squared = dot(delta, delta);
            if squared < nearest {
                nearest = squared;
                best = delta;
            }
        }
    }
    if nearest == 1e10 { return vec4f(0.); }
    return encode_seed(best);
}
