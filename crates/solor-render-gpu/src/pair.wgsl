@group(2) @binding(0) var solor_second: texture_2d<f32>;
var<private> solor_pair_index: u32;

fn solor_sample_layer(tex: texture_2d<f32>, region: vec4f, uv: vec2f) -> vec4f {
    if any(uv < vec2f(0.)) || any(uv >= vec2f(1.)) { return vec4f(0.); }
    let q = solor_quads[solor_pair_index];
    let pixel = floor((q.rect.xy + uv * q.rect.zw) * q.viewport.z);
    if any(pixel < region.xy) || any(pixel >= region.zw) { return vec4f(0.); }
    return textureLoad(tex, vec2i(pixel - region.xy), 0);
}

fn layer_texel_size() -> vec2f {
    let q = solor_quads[solor_pair_index];
    return 1. / (q.rect.zw * q.viewport.z);
}

fn sample_first(uv: vec2f) -> vec4f {
    return solor_sample_layer(solor_bitmap, solor_quads[solor_pair_index].radii, uv);
}

fn sample_second(uv: vec2f) -> vec4f {
    return solor_sample_layer(solor_second, solor_quads[solor_pair_index].ramp, uv);
}

@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    solor_pair_index = v.index;
    let q = solor_quads[v.index];
    let point = v.pos.xy + v.origin;
    let uv = (point / q.viewport.z - q.rect.xy) / q.rect.zw;
    let start = floor(q.rect.xy * q.viewport.z + 0.5);
    let end = floor((q.rect.xy + q.rect.zw) * q.viewport.z + 0.5);
    if solor_outside_clip(point, q) || any(point < start) || any(point >= end) { discard; }
    // A rounded-up last pixel can be centered exactly at the logical end.
    return compose(clamp(uv, vec2f(0.), vec2f(bitcast<f32>(0x3f7fffffu))), q.params, q.rect.zw) * solor_clip_coverage(point, v.clip);
}
