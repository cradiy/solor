fn solor_paint(local: vec2f, _point: vec2f, q: solor_Quad) -> vec4f {
    let texel = textureLoad(solor_bitmap, vec2i(floor(q.ramp.xy + local)), 0);
    let alpha = texel.a * clamp(q.params.a, 0., 1.);
    return vec4f(texel.rgb / max(texel.a, 1e-8), alpha);
}
