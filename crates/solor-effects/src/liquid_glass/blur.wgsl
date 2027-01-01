fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    // The outer product of [5, 6, 5] evaluates both axes in one pass.
    // Scale stride mildly on HiDPI (2x/3x) while clamping <= 2.55 texels so taps never alias.
    let dpi = clamp(1.0 / max(layer_texel_size().x * max(size.x, 1.0), 1e-4), 1.0, 3.5);
    let dpi_gain = mix(0.72 + 0.28 * dpi, 0.30 + 0.44 * dpi, clamp(params.y, 0.0, 1.0));
    let stride = min(params.x * dpi_gain, 2.55);
    let d = previous_texel_size() * stride * 1.38;
    let dx = vec2f(d.x, 0.0);
    let dy = vec2f(0.0, d.y);
    let diagonals = sample_previous_clamped(uv - d) + sample_previous_clamped(uv + d)
        + sample_previous_clamped(uv - dx + dy) + sample_previous_clamped(uv + dx - dy);
    let sides = sample_previous_clamped(uv - dx) + sample_previous_clamped(uv + dx)
        + sample_previous_clamped(uv - dy) + sample_previous_clamped(uv + dy);
    return (diagonals * 25.0 + sides * 30.0 + sample_previous_clamped(uv) * 36.0) / 256.0;
}
