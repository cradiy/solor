fn add_glow(source: vec4f, falloff: f32, params: vec4f) -> vec4f {
    let rgb = u32(params.y);
    let tint = vec3f(f32(rgb >> 16u), f32((rgb >> 8u) & 255u), f32(rgb & 255u)) / 255.;
    let alpha = falloff * falloff * params.z;
    return source + (1. - source.a) * vec4f(tint * alpha, alpha);
}
