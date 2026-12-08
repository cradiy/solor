//! Retained rendering when an element changes how its subtree blends with its backdrop.
use anyhow::Result;
use solor::{
    BlendMode, Styled, Ui, component, div,
    platform::{ViewRenderer, WindowBackground},
    px,
    raster::{DeviceSize, RasterScale},
    rgb,
};
use solor_render_cpu::CpuRenderer;

#[test]
fn changing_blend_mode_recomposites_the_whole_subtree() -> Result<()> {
    let mut ui = Ui::new();
    let mode = ui.context().signal(BlendMode::Normal);
    let size = DeviceSize {
        width: 12,
        height: 4,
    }
    .at_unit_scale();
    let view = ui.mount(component(move |_| {
        div().bg(rgb(0x0000ff)).child(
            div()
                .w(px(8.))
                .h_full()
                .bg(rgb(0xff0000))
                .blend_mode(mode)
                .child(div().size(px(4.)).bg(rgb(0x00ff00))),
        )
    }))?;
    ui.layout(view, size)?;
    let mut cpu = CpuRenderer::from(WindowBackground::Transparent);
    for (next, left, right) in [
        (BlendMode::Normal, [0, 255, 0, 255], [255, 0, 0, 255]),
        (BlendMode::Screen, [0, 255, 255, 255], [255, 0, 255, 255]),
        (BlendMode::DestinationOut, [0; 4], [0; 4]),
        (BlendMode::Multiply, [0, 0, 0, 255], [0, 0, 0, 255]),
        (BlendMode::Normal, [0, 255, 0, 255], [255, 0, 0, 255]),
    ] {
        ui.context().set(mode, next)?;
        ui.flush()?;
        let frame = cpu.render(ui.record_frame(view)?, size, RasterScale::ONE, false)?;
        let pixels = frame.rgba.as_chunks::<4>().0;
        assert_eq!(
            [pixels[1], pixels[5], pixels[9]],
            [left, right, [0, 0, 255, 255]],
            "{next:?}"
        );
    }
    Ok(())
}
