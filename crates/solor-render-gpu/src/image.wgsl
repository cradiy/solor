fn solor_paint(local: vec2f, point: vec2f, q: solor_Quad) -> vec4f {
    if q.viewport.w > 1. {
        let index = q.ramp.xy + (1. + floor((point - q.params.xy) / q.params.zw));
        let texel = clamp(index, q.ramp.xy, q.ramp.zw - 1.);
        let color = textureLoad(solor_bitmap, vec2i(texel), 0);
        return vec4f(color.rgb / max(color.a, 1e-8), color.a);
    }
    return solor_sample_image(local, q.rect.zw, q.params, q.ramp, q.viewport.z, q.viewport.w);
}
