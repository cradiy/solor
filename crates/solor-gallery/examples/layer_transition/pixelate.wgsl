fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = params.x;
    if progress <= 0. { return sample_first(uv); }
    if progress >= 1. { return sample_second(uv); }
    let block = 1. + 23. * sin(progress * 3.14159265);
    let center = (floor(uv * size / block) + 0.5) * block;
    let at = min(center, size - 0.5) / size;
    return mix(sample_first(at), sample_second(at), smoothstep(0.2, 0.8, progress));
}
