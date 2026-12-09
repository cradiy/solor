fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
    let d = output_texel_size() * 0.25;
    return 0.25 * (sample_previous_linear(uv - d) + sample_previous_linear(uv + d)
        + sample_previous_linear(uv + vec2f(d.x, -d.y))
        + sample_previous_linear(uv + vec2f(-d.x, d.y)));
}
