const darken = 0u;
const lighten = 1u;
const overlay = 2u;
@group(2) @binding(0) var backdrop: texture_2d<f32>;
@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f {
    let s = layer_pixel(v);
    let q = solor_quads[v.index];
    let origin = max(v.origin, floor(q.rect.xy * q.viewport.z - 1.));
    let d = textureLoad(backdrop, vec2i(v.pos.xy + v.origin - origin), 0);
    var overlap: vec3f;
    switch mode {
        case darken: { overlap = min(s.rgb * d.a, d.rgb * s.a); }
        case lighten: { overlap = max(s.rgb * d.a, d.rgb * s.a); }
        default: {
            overlap = select(d.a * s.a - 2. * (d.a - d.rgb) * (s.a - s.rgb),
                             2. * d.rgb * s.rgb, 2. * d.rgb <= vec3f(d.a));
        }
    }
    return vec4f(overlap + s.rgb*(1.-d.a) + d.rgb*(1.-s.a), s.a + d.a*(1.-s.a));
}
