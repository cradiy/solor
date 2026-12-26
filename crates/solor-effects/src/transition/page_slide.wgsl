fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let back = params.z >= 0.;
    let p = clamp(params.x, 0., 1.);
    let travel = select(1. - p, p, back);
    let free = any(params.yw != vec2f(0.));
    let direction = select(vec2f(1., 0.), params.yw, free);
    let front = uv - direction * travel;
    var top = vec4f(0.);
    var coverage = 0.;
    if all(front >= vec2f(0.)) && all(front < vec2f(1.)) {
        if !back { return sample_second(front); }
        top = sample_first(front);
        let radius = min(params.z * min(travel * 5., 1.), min(size.x, size.y) * 0.5);
        coverage = page_corner(min(front, 1. - front) * size, radius, size);
        if coverage >= 1. { return top; }
    }
    let shift = 1. - travel;
    let behind = uv + vec2f(select(shift * 0.25, 0., free), 0.);
    var color: vec4f;
    if back { color = sample_second(vec2f(min(behind.x, 1. - layer_texel_size().x * 0.5), behind.y)); }
    else { color = sample_first(behind); }
    return mix(vec4f(color.rgb * (1. - 0.15 * shift), color.a), top, coverage);
}
