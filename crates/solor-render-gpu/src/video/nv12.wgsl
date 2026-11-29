struct Encoding {
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    chroma_offset: vec2f,
    orientation: f32,
}

@group(0) @binding(0) var luma: texture_2d<f32>;
@group(0) @binding(1) var chroma: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<uniform> encoding: Encoding;
@group(0) @binding(4) var output: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn convert(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= textureDimensions(luma)) { return; }
    let y = textureLoad(luma, id.xy, 0).r;
    let uv_position = (vec2f(id.xy) + encoding.chroma_offset) / (2.0 * vec2f(textureDimensions(chroma)));
    let uv = textureSampleLevel(chroma, linear_sampler, uv_position, 0.0).rg;
    let sample = vec4f(y, uv, 1.0);
    let rgb = vec3f(dot(encoding.red, sample), dot(encoding.green, sample), dot(encoding.blue, sample));
    let flags = u32(encoding.orientation);
    let point = select(id.xy, id.yx, (flags & 4u) != 0u);
    let flips = (vec2u(flags) & vec2u(1u, 2u)) != vec2u(0u);
    let oriented = select(point, textureDimensions(output) - 1u - point, flips);
    textureStore(output, oriented, vec4f(rgb, 1.0));
}
