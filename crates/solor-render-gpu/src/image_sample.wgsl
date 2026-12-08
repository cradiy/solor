fn solor_sample_image(local: vec2f, size: vec2f, fit: vec4f, region: vec4f, scale: f32, nearest: bool) -> vec4f {
    let fitted_start = fit.xy;
    let fitted_size = fit.zw;
    let half_pixel = vec2f(0.5 / scale);
    let lo = max(local - half_pixel, vec2f(0.0));
    let hi = min(local + half_pixel, size);
    let overlap = clamp((min(hi, fitted_start + fitted_size) - max(lo, fitted_start)) /
                        max(hi - lo, vec2f(1e-8)), vec2f(0.0), vec2f(1.0));
    let source = region.xy + (local - fitted_start) / fitted_size * (region.zw - region.xy);
    // Restrict the filter footprint to the selected sprite, including when it is magnified.
    let texel = clamp(source, region.xy + 0.5, region.zw - 0.5);
    var color: vec4f;
    if nearest {
        color = textureLoad(solor_bitmap, vec2i(floor(texel)), 0);
    } else {
        color = textureSampleLevel(solor_bitmap, solor_bitmap_sampler, texel / vec2f(textureDimensions(solor_bitmap)), 0.0);
    }
    return vec4f(color.rgb / max(color.a, 1e-8), color.a * overlap.x * overlap.y);
}
