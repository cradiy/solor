use solor::{LayerShader, Rgba};

pub fn shader(tint: Rgba) -> LayerShader {
    LayerShader::new(concat!(
        "const axis = vec2f(1., 0.);\nfn coverage(uv: vec2f) -> f32 { return sample_first(uv).a; }\n",
        include_str!("diffusion.wgsl"),
        "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
            return vec4f(0., 0., 0., diffuse(uv, size, p.x));
        }"
    ))
    .then(concat!(
        "const axis = vec2f(0., 1.);\nfn coverage(uv: vec2f) -> f32 { return sample_second(uv).a; }\n",
        include_str!("diffusion.wgsl"),
        "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
            let light = 1. - exp(-max(p.y, 0.) * diffuse(uv, size, p.x));
            return vec4f(0., 0., 0., light);
        }"
    ))
    .then_with_params("fn compose(uv: vec2f, tint: vec4f, size: vec2f) -> vec4f {
        let source = sample_first(uv);
        let alpha = tint.a * sample_second(uv).a;
        return source + (1. - source.a) * vec4f(tint.rgb * alpha, alpha);
    }", [tint.red, tint.green, tint.blue, tint.alpha].map(|c| f32::from(c) / 255.))
}
