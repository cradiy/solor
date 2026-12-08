fn solor_paint(local: vec2f, size: vec2f, q: solor_Quad) -> vec4f {
    return solor_sample_image(local, size, q.params, q.ramp, q.viewport.z, q.viewport.w > 0.);
}
