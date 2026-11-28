struct Encoding {
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    chroma_offset: vec2f,
}

@group(0) @binding(0) var luma: texture_2d<f32>;
@group(0) @binding(1) var chroma: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<uniform> encoding: Encoding;
@group(0) @binding(4) var output: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn convert(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= textureDimensions(output)) { return; }
    let y = textureLoad(luma, id.xy, 0).r;
    let uv_position = (vec2f(id.xy) + encoding.chroma_offset) / (2.0 * vec2f(textureDimensions(chroma)));
    let uv = textureSampleLevel(chroma, linear_sampler, uv_position, 0.0).rg;
    let sample = vec4f(y, uv, 1.0);
    let rgb = vec3f(dot(encoding.red, sample), dot(encoding.green, sample), dot(encoding.blue, sample));
    textureStore(output, id.xy, vec4f(rgb, 1.0));
}
