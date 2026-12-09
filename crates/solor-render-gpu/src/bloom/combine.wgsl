fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let original = sample_first(uv);
    let glow = clamp(sample_previous_linear(uv).rgb * params.x, vec3f(0.), vec3f(1.));
    let rgb = original.rgb + (1. - original.rgb) * glow;
    return vec4f(rgb, original.a + (1. - original.a) * max(glow.r, max(glow.g, glow.b)));
}
