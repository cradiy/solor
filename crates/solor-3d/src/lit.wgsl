struct Frame {
    view_projection: mat4x4f,
    inverse: mat4x4f,
    eye_time: vec4f,
    light_ambient: vec4f,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var base_color: texture_2d<f32>;
@group(1) @binding(1) var base_sampler: sampler;

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec4f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) unlit: u32,
}

@vertex fn vs(
    @location(0) position: vec3f, @location(1) normal: vec3f,
    @location(2) uv: vec2f, @location(3) color: vec4f,
    @location(4) x: vec4f, @location(5) y: vec4f, @location(6) z: vec4f,
    @location(7) w: vec4f, @location(8) tint: vec4f, @location(9) unlit: u32,
) -> Vertex {
    let p = mat4x4f(x, y, z, w) * vec4f(position, 1.);
    let cofactor = mat3x3f(cross(y.xyz, z.xyz), cross(z.xyz, x.xyz), cross(x.xyz, y.xyz));
    let n = cofactor * normal * sign(dot(x.xyz, cofactor[0]));
    return Vertex(frame.view_projection * p, p.xyz, n, color * tint, uv, unlit);
}

fn shade(in: Vertex, texel: vec4f) -> vec4f {
    let face = cross(dpdy(in.position), dpdx(in.position));
    let n = normalize(select(face, in.normal, dot(in.normal, in.normal) > 0.));
    let diffuse = max(0., dot(n, frame.light_ambient.xyz));
    let light = select(mix(diffuse, 1., frame.light_ambient.w), 1., in.unlit != 0u);
    let alpha = in.color.a * texel.a;
    if alpha == 0. { discard; }
    return vec4f(in.color.rgb * in.color.a * texel.rgb * light, alpha);
}

@fragment fn fs(in: Vertex) -> @location(0) vec4f {
    return shade(in, vec4f(1.));
}

@fragment fn fs_textured(in: Vertex) -> @location(0) vec4f {
    return shade(in, textureSample(base_color, base_sampler, in.uv));
}
