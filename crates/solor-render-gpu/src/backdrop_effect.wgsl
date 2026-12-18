fn sample_backdrop(uv: vec2f) -> vec4f {
    return solor_sample_layer(solor_bitmap, solor_quads[solor_pair_index].radii, uv, vec2f(1.));
}

fn sample_backdrop_linear(uv: vec2f) -> vec4f {
    return solor_sample_layer_linear(solor_bitmap, solor_quads[solor_pair_index].radii, uv, vec2f(1.));
}

fn sample_backdrop_clamped(uv: vec2f) -> vec4f {
    return solor_sample_layer_clamped(solor_bitmap, solor_quads[solor_pair_index].radii, uv, vec2f(1.));
}

@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    solor_pair_index = v.index;
    let q = solor_quads[v.index];
    let point = v.pos.xy / solor_composition_scale().xy + v.origin;
    if solor_outside_clip(point, q) || any(point < q.radii.xy) || any(point >= q.radii.zw) { discard; }
    let uv = clamp((point / q.viewport.z - q.rect.xy) / q.rect.zw, vec2f(0.), vec2f(bitcast<f32>(0x3f7fffffu)));
    let original = textureLoad(solor_bitmap, vec2i(point - q.radii.xy), 0);
    return mix(original, compose(uv, q.params, q.rect.zw), solor_clip_coverage(point, v.clip));
}
