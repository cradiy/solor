fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let d = (max(output_texel_size(), previous_texel_size()) / layer_texel_size()) * (params.w / 24.) / size;
    return 0.25 * (sample_previous_linear(uv - d) + sample_previous_linear(uv + d)
        + sample_previous_linear(uv + vec2f(-d.x, d.y))
        + sample_previous_linear(uv + vec2f(d.x, -d.y)));
}
