@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<rgba8unorm, write>;
var<workgroup> partial: array<vec3f, 64>;

@compute @workgroup_size(64)
fn thumbnail(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    // Eight adjacent lanes reduce one source rectangle.
    let pixel = vec2u(group.x * 8u + lane / 8u, group.y);
    let dst = textureDimensions(output);
    let src = textureDimensions(source);
    let lo = (pixel * src + dst - 1u) / dst;
    let hi = ((pixel + 1u) * src + dst - 1u) / dst;
    var sum = vec3f(0.0);
    if pixel.x < dst.x {
        for (var y = lo.y; y < hi.y; y++) {
            for (var x = lo.x + lane % 8u; x < hi.x; x += 8u) {
                sum += round(textureLoad(source, vec2u(x, y), 0).rgb * 255.0);
            }
        }
    }
    partial[lane] = sum;
    workgroupBarrier();
    if lane % 8u == 0u && pixel.x < dst.x {
        for (var i = 1u; i < 8u; i++) { sum += partial[lane + i]; }
        let count = (hi.x - lo.x) * (hi.y - lo.y);
        textureStore(output, pixel, vec4f(floor(sum / f32(count) + 0.5) / 255.0, 1.0));
    }
}
