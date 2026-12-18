@group(2) @binding(0) var solor_second: texture_2d<f32>;
var<private> solor_pair_index: u32;

// XY maps destination pixels to intermediate texels; ZW maps the previous input.
fn solor_composition_scale() -> vec4f {
    let index = u32(solor_quads[solor_pair_index].viewport.w);
    if index == 0u { return vec4f(1.); }
    return solor_stops[index].color;
}

fn solor_sample_layer(tex: texture_2d<f32>, region: vec4f, uv: vec2f, density: vec2f) -> vec4f {
    if any(uv < vec2f(0.)) || any(uv >= vec2f(1.)) { return vec4f(0.); }
    let q = solor_quads[solor_pair_index];
    let pixel = (q.rect.xy + uv * q.rect.zw) * q.viewport.z;
    if any(pixel < region.xy) || any(pixel >= region.zw) { return vec4f(0.); }
    return textureLoad(tex, vec2i(floor((pixel - region.xy) * density)), 0);
}

fn layer_texel_size() -> vec2f {
    let q = solor_quads[solor_pair_index];
    return 1. / (q.rect.zw * q.viewport.z);
}

fn output_texel_size() -> vec2f {
    return layer_texel_size() / solor_composition_scale().xy;
}

fn previous_texel_size() -> vec2f {
    return layer_texel_size() / solor_composition_scale().zw;
}

fn sample_previous(uv: vec2f) -> vec4f {
    return solor_sample_layer(solor_second, solor_quads[solor_pair_index].ramp, uv, solor_composition_scale().zw);
}

fn solor_sample_layer_linear(tex: texture_2d<f32>, region: vec4f, uv: vec2f, density: vec2f) -> vec4f {
    let q = solor_quads[solor_pair_index];
    let extent = round((region.zw - region.xy) * density);
    if any(extent <= vec2f(0.)) { return vec4f(0.); }
    let p = ((q.rect.xy + uv * q.rect.zw) * q.viewport.z - region.xy) * density;
    // Pooled attachments can extend past the live region. Fade to transparent
    // over the bilinear footprint at its edge without sampling the spare texels.
    let weight = clamp(min(p, extent - p) + 0.5, vec2f(0.), vec2f(1.));
    let at = clamp(p, vec2f(0.5), extent - 0.5) / vec2f(textureDimensions(tex));
    return textureSampleLevel(tex, solor_bitmap_sampler, at, 0.) * weight.x * weight.y;
}

fn sample_previous_linear(uv: vec2f) -> vec4f {
    return solor_sample_layer_linear(solor_second, solor_quads[solor_pair_index].ramp, uv, solor_composition_scale().zw);
}

fn solor_sample_layer_clamped(tex: texture_2d<f32>, region: vec4f, uv: vec2f, density: vec2f) -> vec4f {
    let q = solor_quads[solor_pair_index];
    let extent = round((region.zw - region.xy) * density);
    if any(extent <= vec2f(0.)) { return vec4f(0.); }
    let p = ((q.rect.xy + uv * q.rect.zw) * q.viewport.z - region.xy) * density;
    let at = clamp(p, vec2f(0.5), max(extent - 0.5, vec2f(0.5))) / vec2f(textureDimensions(tex));
    return textureSampleLevel(tex, solor_bitmap_sampler, at, 0.);
}

fn sample_previous_clamped(uv: vec2f) -> vec4f {
    return solor_sample_layer_clamped(solor_second, solor_quads[solor_pair_index].ramp, uv, solor_composition_scale().zw);
}
