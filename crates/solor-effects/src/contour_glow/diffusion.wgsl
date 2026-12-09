fn diffuse(uv: vec2f, size: vec2f, spread: f32) -> f32 {
    if spread <= 0. { return 0.; }
    let step = layer_texel_size() * axis;
    let sigma = spread / dot(step * size, axis);
    let limit = i32(ceil(3. * sigma));
    var sum = coverage(uv);
    var weight = 1.;
    let ratio = exp(-0.5 / (sigma * sigma));
    var next_ratio = ratio;
    var w = 1.;
    for (var i = 1; i <= limit; i++) {
        w *= next_ratio;
        next_ratio *= ratio * ratio;
        let offset = f32(i) * step;
        sum += w * (coverage(uv - offset) + coverage(uv + offset));
        weight += 2. * w;
    }
    return sum / weight;
}
