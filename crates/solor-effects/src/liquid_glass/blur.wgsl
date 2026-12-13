fn compose(uv: vec2f, axis: vec4f, _size: vec2f) -> vec4f {
    let d = previous_texel_size() * axis.xy * axis.z;
    return (
        sample_previous_linear(uv - 1.38 * d) * 5.0
        + sample_previous(uv) * 6.0
        + sample_previous_linear(uv + 1.38 * d) * 5.0
    ) / 16.0;
}
