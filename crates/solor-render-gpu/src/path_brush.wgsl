fn solor_path_color(point: vec2f, q: solor_Quad) -> vec4f {
    if q.ramp.w == 0. { return q.params; }
    let brush = solor_stops[u32(q.ramp.w)];
    if brush.segment.y < 0. {
        // SVG interpolates straight RGBA in gradient coordinates.
        let uv = vec2f(dot(point, q.params.xy), dot(point, q.params.zw)) + q.radii.xy;
        var t = select(uv.x, length(uv), brush.segment.y == -2.);
        let ramp = brush.color;
        if ramp.z == 1. {
            t = fract(t);
        } else if ramp.z == 2. {
            t = 1. - abs(2. * fract(t * 0.5) - 1.);
        }
        return ramp_color(t, u32(ramp.x), u32(ramp.y), false);
    }
    let device = point - q.radii.xy;
    return brush_color(device / brush.segment.x, q.radii.zw, device - 0.5, q.params, brush.color, brush.segment.y);
}
