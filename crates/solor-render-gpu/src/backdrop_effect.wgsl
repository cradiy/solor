var<private> solor_backdrop_index: u32;

fn sample_backdrop(uv: vec2f) -> vec4f {
    if any(uv < vec2f(0.)) || any(uv >= vec2f(1.)) { return vec4f(0.); }
    let q = solor_quads[solor_backdrop_index];
    let pixel = floor((q.rect.xy + uv * q.rect.zw) * q.viewport.z);
    if any(pixel < q.radii.xy) || any(pixel >= q.radii.zw) { return vec4f(0.); }
    return textureLoad(solor_bitmap, vec2i(pixel - q.radii.xy), 0);
}

@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    solor_backdrop_index = v.index;
    let q = solor_quads[v.index];
    let point = v.pos.xy + v.origin;
    if solor_outside_clip(point, q) || any(point < q.radii.xy) || any(point >= q.radii.zw) { discard; }
    let uv = clamp((point / q.viewport.z - q.rect.xy) / q.rect.zw, vec2f(0.), vec2f(bitcast<f32>(0x3f7fffffu)));
    let original = textureLoad(solor_bitmap, vec2i(point - q.radii.xy), 0);
    return mix(original, compose(uv, q.params, q.rect.zw), solor_clip_coverage(point, v.clip));
}
