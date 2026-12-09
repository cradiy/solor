fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let d = output_texel_size() * 0.25;
    var light = vec3f(0.);
    for (var y = -1; y <= 1; y += 2) {
        for (var x = -1; x <= 1; x += 2) {
            let c = sample_first(uv + vec2f(f32(x), f32(y)) * d).rgb;
            let peak = max(c.r, max(c.g, c.b));
            var weight = step(params.y, peak);
            if params.z > 0. {
                weight = smoothstep(params.y, params.y + params.z, peak);
            }
            light += c * weight;
        }
    }
    return vec4f(light * 0.25, 1.);
}
