@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    let frame_point = v.pos.xy + v.origin;
    let q = solor_quads[v.index];
    if solor_outside_clip(frame_point, q) {
        return vec4f(0.0);
    }
    var pixel: vec4f;
    if q.radii.x > 0.5 {
        let st = solor_stops[bitcast<u32>(q.radii.y)];
        let source = vec2f(
            st.color.x * frame_point.x + st.color.y * frame_point.y + st.color.z,
            st.segment.x * frame_point.x + st.segment.y * frame_point.y + st.segment.z,
        );
        if any(source < vec2f(0.)) || any(source > q.viewport.xy) { discard; }
        let src = clamp(source, vec2f(0.5), q.viewport.xy - 0.5) - q.radii.zw;
        let dim = vec2f(textureDimensions(solor_bitmap));
        if any(src < vec2f(0.0)) || any(src > dim) {
            pixel = vec4f(0.0);
        } else {
            pixel = textureSampleLevel(solor_bitmap, solor_bitmap_sampler, src / dim, 0.0);
        }
    } else {
        let src = vec2i(floor(frame_point) - q.radii.zw);
        if any(src < vec2i(0)) || any(src >= vec2i(textureDimensions(solor_bitmap))) { discard; }
        pixel = textureLoad(solor_bitmap, src, 0);
    }
    if q.params.x > 0. && pixel.a > 0. {
        let luma = clamp(dot(pixel.rgb, vec3f(0.2126, 0.7152, 0.0722)) / pixel.a, 0., 1.);
        let mapped = sample_gradient_ramp(luma, q.ramp, q.params.z, q.params.w != 0., q.params.y != 0.);
        pixel = mix(pixel, vec4f(mapped.rgb, 1.) * (mapped.a * pixel.a), q.params.x);
    }
    return pixel * q.viewport.w * solor_clip_coverage(frame_point, v.clip);
}
