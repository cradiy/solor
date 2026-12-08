@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    let frame_point = v.pos.xy + v.origin;
    let q = solor_quads[v.index];
    let p = frame_point / q.viewport.z;
    let local = p - q.rect.xy;
    if solor_outside_clip(frame_point, q) { discard; }
    let coverage = solor_box_coverage(local, q);
    let color = clamp(solor_paint(local, q.rect.zw, q),vec4f(0),vec4f(1));
    return vec4f(color.rgb, color.a * coverage * solor_clip_coverage(frame_point, v.clip));
}
