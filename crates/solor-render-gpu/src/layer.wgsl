@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    let q = solor_quads[v.index];
    if solor_outside_clip(v.pos.xy, q) {
        return vec4f(0.0);
    }
    var pixel: vec4f;
    if q.radii.x > 0.5 {
        let st = solor_stops[bitcast<u32>(q.radii.y)];
        let src = vec2f(
            st.color.x * v.pos.x + st.color.y * v.pos.y + st.color.z,
            st.segment.x * v.pos.x + st.segment.y * v.pos.y + st.segment.z,
        );
        let dim = vec2f(textureDimensions(solor_bitmap));
        if any(src < vec2f(0.0)) || any(src > dim) {
            pixel = vec4f(0.0);
        } else {
            pixel = textureSampleLevel(solor_bitmap, solor_bitmap_sampler, src / dim, 0.0);
        }
    } else {
        pixel = textureLoad(solor_bitmap, vec2i(v.pos.xy), 0);
    }
    if q.params.x > 0. && pixel.a > 0. {
        let luma = clamp(dot(pixel.rgb, vec3f(0.2126, 0.7152, 0.0722)) / pixel.a, 0., 1.);
        let mapped = sample_gradient_ramp(luma, q.ramp, q.params.z, q.params.w != 0., q.params.y != 0.);
        pixel = mix(pixel, vec4f(mapped.rgb, 1.) * (mapped.a * pixel.a), q.params.x);
    }
    return pixel * q.viewport.w * solor_clip_coverage(v.pos.xy, v.clip);
}
