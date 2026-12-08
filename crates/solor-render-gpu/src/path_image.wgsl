fn solor_path_color(point: vec2f, q: solor_Quad) -> vec4f {
    let image = solor_stops[u32(q.ramp.w)];
    let scale = image.segment.x;
    let local = (point - q.radii.xy) / scale;
    return solor_sample_image(local, q.radii.zw, q.params, image.color, scale, image.segment.y > 0.);
}
