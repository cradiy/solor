use solor::{
    LayerShader, PaintContext,
    layout::{Origin, Size},
    px,
};

pub fn shader() -> LayerShader {
    let blur = include_str!("blur.wgsl");
    LayerShader::new(include_str!("reduce.wgsl"))
        .then_with_params(blur, [1., 0., 0., 0.])
        .then_with_params(blur, [0., 1., 0., 0.])
        .then(include_str!("mask.wgsl"))
        .downsampled(4)
}

pub fn paint(cx: &mut PaintContext<'_>, shader: &LayerShader, angle: f32) -> anyhow::Result<()> {
    let (sin, cos) = angle.sin_cos();
    let width = cx.size.width.get();
    let height = cx.size.height.get();
    let half_width = width * 0.26;
    let half_height = height * 0.18;
    let extent_x = cos.abs() * half_width + sin.abs() * half_height;
    let extent_y = sin.abs() * half_width + cos.abs() * half_height;

    // Keep a filter halo around the rotated shape and crop symmetrically so UV 0.5
    // remains its center. Whole blocks keep the reduced sampling grid stable.
    let inset =
        |dimension: f32, extent: f32| ((dimension * 0.5 - extent - 12.) / 8.).floor().max(0.) * 8.;
    let x = inset(width, extent_x);
    let y = inset(height, extent_y);
    cx.backdrop_effect_in(
        Origin { x: px(x), y: px(y) },
        Size {
            width: px(width - 2. * x),
            height: px(height - 2. * y),
        },
        shader.clone(),
        [cos, sin, half_width, half_height],
    )
}
