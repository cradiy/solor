fn compose(uv: vec2f, params: vec4f, _size: vec2f) -> vec4f {
    // The outer product of [5, 6, 5] evaluates both axes in one pass.
    let d = previous_texel_size() * params.x * 1.38;
    let dx = vec2f(d.x, 0.0);
    let dy = vec2f(0.0, d.y);
    let diagonals = sample_previous_linear(uv - d) + sample_previous_linear(uv + d)
        + sample_previous_linear(uv - dx + dy) + sample_previous_linear(uv + dx - dy);
    let sides = sample_previous_linear(uv - dx) + sample_previous_linear(uv + dx)
        + sample_previous_linear(uv - dy) + sample_previous_linear(uv + dy);
    return (diagonals * 25.0 + sides * 30.0 + sample_previous(uv) * 36.0) / 256.0;
}
