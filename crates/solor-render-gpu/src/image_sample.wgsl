fn solor_sample_image(local: vec2f, size: vec2f, fit: vec4f, region: vec4f, scale: f32, sampling: f32) -> vec4f {
    let fitted_start = fit.xy;
    let fitted_size = fit.zw;
    let half_pixel = vec2f(0.5 / scale);
    let lo = max(-half_pixel, -local);
    let hi = min(half_pixel, size - local);
    let fitted = local - fitted_start;
    let overlap = clamp((min(hi, fitted_size - fitted) - max(lo, -fitted)) /
                        max(hi - lo, vec2f(1e-8)), vec2f(0.0), vec2f(1.0));
    let source = region.xy + fitted / fitted_size * (region.zw - region.xy);
    // Restrict the filter footprint to the selected sprite, including when it is magnified.
    let texel = clamp(source, region.xy + 0.5, region.zw - 0.5);
    var color: vec4f;
    if sampling > 0. {
        color = textureLoad(solor_bitmap, vec2i(floor(texel)), 0);
    } else {
        color = textureSampleLevel(solor_bitmap, solor_bitmap_sampler, texel / vec2f(textureDimensions(solor_bitmap)), 0.0);
    }
    // Filtered SVGs already clip to the rounded device bounds of the exact draw.
    let coverage = select(overlap.x * overlap.y, 1., sampling < 0.);
    return vec4f(color.rgb / max(color.a, 1e-8), color.a * coverage);
}
