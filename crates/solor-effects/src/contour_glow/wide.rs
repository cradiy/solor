use solor::{LayerShader, Rgba};

pub(super) fn shader(radius: u8, tint: Rgba) -> LayerShader {
    let mut chain = LayerShader::new(concat!(
        include_str!("seed_offset.wgsl"),
        include_str!("seed.wgsl")
    ));
    let jump: std::sync::Arc<str> =
        concat!(include_str!("seed_offset.wgsl"), include_str!("jump.wgsl")).into();
    let mut stride = radius.next_power_of_two();
    while stride > 0 {
        chain = chain.then_with_params(jump.clone(), [stride as f32, 0., 0., 0.]);
        stride /= 2;
    }
    chain.then_with_params(
        concat!(
            include_str!("seed_offset.wgsl"),
            include_str!("tint.wgsl"),
            include_str!("wide_composite.wgsl")
        ),
        super::contour_params(f32::from(radius), tint),
    )
}
