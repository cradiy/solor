fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let p = params.x;
    if p == 0. { return sample_first(uv); }
    if p >= 1. { return sample_second(uv); }
    let preview = min(p / params.y, 1.);
    let opacity = min((1. - p) / (1. - params.y), 1.);
    let scale = mix(1., params.z, preview);
    let radius = min(params.w * max(preview, 0.), min(size.x, size.y) * 0.5 * scale);
    let delta = uv - vec2f(0.5);
    let coverage = page_corner((vec2f(0.5 * scale) - abs(delta)) * size, radius, size);
    let top = sample_first_linear(delta / scale + vec2f(0.5)) * (coverage * opacity);
    let base = sample_second(uv);
    return top + vec4f(base.rgb * (1. - 0.25 * opacity), base.a) * (1. - top.a);
}
