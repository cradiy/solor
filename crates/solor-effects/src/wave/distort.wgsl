fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let angle = (uv - 0.5) * size * (6.2831853 / params.y);
    let displacement = sin(angle.yx + vec2f(-params.z, 0.83 * params.z)) * params.x;
    return sample_first_linear(uv + displacement / size);
}
