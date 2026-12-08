@group(1) @binding(2) var rows: texture_2d<u32>;

fn read_sample(p: vec2i) -> vec4f {
    return unpack4x8unorm(textureLoad(rows, p, 0).x);
}

@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    let frame_point = v.pos.xy + v.origin;
    let q = solor_quads[v.index];
    if any(frame_point < q.clip.xy) || any(frame_point >= q.clip.zw) { discard; }
    let p = vec2i(frame_point) - vec2i(q.params.xy);
    let original = unpack4x8unorm(textureLoad(rows, p, 0).y);
    let filtered = box_filter(p, vec2i(0, 1), i32(q.params.w), q.params.z);
    let coverage = solor_box_coverage(frame_point / q.viewport.z - q.rect.xy, q);
    return mix(original, filtered, coverage * solor_clip_coverage(frame_point, v.clip));
}
