// A fourth-power superellipse meets each straight edge at zero curvature.
fn page_corner(inset: vec2f, radius: f32, size: vec2f) -> f32 {
    if any(inset >= vec2f(radius)) { return 1.; }
    let d = vec2f(radius) - inset;
    let d2 = d * d;
    let pixel = size.x * layer_texel_size().x;
    return clamp((radius - sqrt(sqrt(dot(d2, d2)))) / pixel + 0.5, 0., 1.);
}
