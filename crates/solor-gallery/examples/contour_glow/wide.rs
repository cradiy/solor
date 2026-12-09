use solor::LayerShader;

pub const RADIUS: u32 = 64;

pub fn shader(radius: f32, color: [f32; 3]) -> LayerShader {
    let mut chain = LayerShader::new(concat!(
        include_str!("seed_offset.wgsl"),
        include_str!("seed.wgsl")
    ));
    let jump: std::sync::Arc<str> =
        concat!(include_str!("seed_offset.wgsl"), include_str!("jump.wgsl")).into();
    let mut stride = RADIUS;
    while stride > 0 {
        chain = chain.then_with_params(jump.clone(), [stride as f32, 0., 0., 0.]);
        stride /= 2;
    }
    chain.then_with_params(
        concat!(
            include_str!("seed_offset.wgsl"),
            include_str!("wide_composite.wgsl")
        ),
        [radius, color[0], color[1], color[2]],
    )
}
