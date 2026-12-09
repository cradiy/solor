fn compose(uv: vec2f, axis: vec4f, size: vec2f) -> vec4f {
    let d = previous_texel_size() * axis.xy;
    // Pair adjacent taps of the [1, 4, 6, 4, 1] kernel.
    return (sample_previous_linear(uv - 1.2 * d) * 5.
        + sample_previous(uv) * 6.
        + sample_previous_linear(uv + 1.2 * d) * 5.) / 16.;
}
