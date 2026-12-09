fn compose(uv: vec2f, shape: vec4f, size: vec2f) -> vec4f {
    let point = (uv - 0.5) * size;
    let local = vec2f(dot(point, shape.xy), dot(point, vec2f(-shape.y, shape.x)));
    let half_size = shape.zw;
    let radius = min(half_size.x, half_size.y) * 0.24;
    let q = abs(local) - half_size + radius;
    let distance = length(max(q, vec2f(0.))) + min(max(q.x, q.y), 0.) - radius;
    let pixel = layer_texel_size().x * size.x;
    let coverage = clamp(0.5 - distance / pixel, 0., 1.);
    return mix(sample_backdrop(uv), sample_previous_linear(uv), coverage);
}
