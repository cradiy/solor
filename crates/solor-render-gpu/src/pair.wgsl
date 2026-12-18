fn sample_first(uv: vec2f) -> vec4f {
    return solor_sample_layer(solor_bitmap, solor_quads[solor_pair_index].radii, uv, vec2f(1.));
}

fn sample_first_linear(uv: vec2f) -> vec4f {
    return solor_sample_layer_linear(solor_bitmap, solor_quads[solor_pair_index].radii, uv, vec2f(1.));
}

fn sample_first_clamped(uv: vec2f) -> vec4f {
    return solor_sample_layer_clamped(solor_bitmap, solor_quads[solor_pair_index].radii, uv, vec2f(1.));
}

fn sample_second(uv: vec2f) -> vec4f {
    return sample_previous(uv);
}

fn sample_second_linear(uv: vec2f) -> vec4f {
    return sample_previous_linear(uv);
}

fn sample_second_clamped(uv: vec2f) -> vec4f {
    return sample_previous_clamped(uv);
}

@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    solor_pair_index = v.index;
    let q = solor_quads[v.index];
    let point = v.pos.xy / solor_composition_scale().xy + v.origin;
    let uv = (point / q.viewport.z - q.rect.xy) / q.rect.zw;
    let start = floor(q.rect.xy * q.viewport.z + 0.5);
    let end = floor((q.rect.xy + q.rect.zw) * q.viewport.z + 0.5);
    if solor_outside_clip(point, q) || any(point < start) || any(point >= end) { discard; }
    // A rounded-up last pixel can be centered exactly at the logical end.
    return compose(clamp(uv, vec2f(0.), vec2f(bitcast<f32>(0x3f7fffffu))), q.params, q.rect.zw) * solor_clip_coverage(point, v.clip);
}
