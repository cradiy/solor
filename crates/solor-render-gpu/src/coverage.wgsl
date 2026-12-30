fn solor_rounded_coverage(point: vec2f, rect: vec4f, packed: vec4f, scale: f32) -> f32 {
    let g2 = any(packed < vec4f(0.));
    let radii = abs(packed);
    let local = point - rect.xy;
    let far = rect.xy + rect.zw - point;
    let corners = array(local,vec2f(far.x,local.y),far,vec2f(local.x,far.y));
    let half_pixel = 0.5 / scale;
    var touches_corner = false;
    var dist = min(min(local.x,local.y), min(far.x,far.y));
    for (var i=0u; i<4u; i++) {
        let r = radii[i];
        let c = corners[i];
        if r > 0. && all(c - half_pixel < vec2f(r)) { touches_corner = true; }
        if all(c < vec2f(r)) {
            let d = vec2f(r)-c;
            if g2 {
                dist = min(dist, r - sqrt(length(d * d)));
            } else {
                dist = min(dist, r - length(d));
            }
        }
    }
    // Measure each half from the pixel center. Large local coordinates can lose a half-pixel offset.
    let overlap = clamp(min(local * scale, vec2f(0.5)) + min(far * scale, vec2f(0.5)),
                        vec2f(0.0), vec2f(1.0));
    var coverage = overlap.x * overlap.y;
    if touches_corner {
        let distance_px = dist * scale;
        if abs(distance_px) >= 0.71 {
            coverage = select(0., 1., distance_px > 0.);
        } else {
            var inside = 0u;
            for (var y = 0u; y < 4u; y++) {
                for (var x = 0u; x < 4u; x++) {
                    let delta = (vec2f(f32(x), f32(y)) * 0.25 - 0.375) / scale;
                    let a = local + delta;
                    let b = far - delta;
                    var hit = all(min(a, b) >= vec2f(0.));
                    let distances = array(a, vec2f(b.x, a.y), b, vec2f(a.x, b.y));
                    for (var i = 0u; i < 4u; i++) {
                        let inset = max(vec2f(radii[i]) - distances[i], vec2f(0.));
                        let d = select(inset, inset * inset, g2);
                        let r = select(radii[i], radii[i] * radii[i], g2);
                        hit = hit && dot(d, d) <= r * r;
                    }
                    inside += u32(hit);
                }
            }
            coverage = f32(inside) / 16.;
        }
    }
    return coverage;
}

fn solor_clip_coverage(point: vec2f, index: u32) -> f32 {
    if index == 0u { return 1.; }
    let range = bitcast<vec2u>(solor_stops[index].color.xy);
    var coverage = 1.;
    for (var i = range.x; i < range.y; i++) {
        let clip = solor_stops[i];
        coverage = min(coverage, solor_rounded_coverage(point, clip.color, clip.segment, 1.));
    }
    return coverage;
}

fn solor_box_coverage(point: vec2f, q: solor_Quad) -> f32 {
    return solor_rounded_coverage(point, q.rect, q.radii, q.viewport.z);
}
