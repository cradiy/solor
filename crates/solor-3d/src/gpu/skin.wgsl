struct BindVertex {
    position: vec3f,
    joints01: u32,
    normal: vec3f,
    joints23: u32,
    weights: vec4f,
}

// Scalar arrays match the packed vertex stride used by material pipelines.
struct Vertex {
    position: array<f32, 3>,
    normal: array<f32, 3>,
    uv: array<f32, 2>,
    color: u32,
}

@group(0) @binding(0) var<storage, read> rest: array<BindVertex>;
@group(0) @binding(1) var<storage, read> pose: array<mat4x4f>;
@group(0) @binding(2) var<storage, read_write> vertices: array<Vertex>;

@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3u, @builtin(num_workgroups) groups: vec3u) {
    let i = id.x + id.y * groups.x * 64u;
    if i >= arrayLength(&rest) { return; }
    let v = rest[i];
    let w = v.weights;
    let m = pose[v.joints01 & 65535u] * w.x + pose[v.joints01 >> 16u] * w.y
          + pose[v.joints23 & 65535u] * w.z + pose[v.joints23 >> 16u] * w.w;
    let p = m * vec4f(v.position, 1.);
    let x = m[0].xyz;
    let y = m[1].xyz;
    let z = m[2].xyz;
    let cofactor = mat3x3f(cross(y, z), cross(z, x), cross(x, y));
    let n = cofactor * v.normal * sign(dot(x, cofactor[0]));
    var normal = vec3f(0.);
    if dot(n, n) > 0. { normal = normalize(n); }
    vertices[i].position = array(p.x, p.y, p.z);
    vertices[i].normal = array(normal.x, normal.y, normal.z);
}
