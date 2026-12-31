//! A scrolled text input must not crop siblings in the same translated group.
use anyhow::Result;
use solor::{
    Styled, Ui, component, div,
    layout::Size,
    px,
    raster::RasterScale,
    rgb,
    style::{Transform, WhiteSpace},
    text,
    text::{CaretMove, TextInputState},
};
use solor_render_cpu::pixels::Surface;
use solor_render_gpu::Renderer;
use std::rc::Rc;

#[test]
#[ignore = "requires a GPU adapter"]
fn scrolled_text_keeps_the_whole_sibling_visible() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm)?;
    let mut ui = Ui::new();
    let field = ui.context().signal(TextInputState::new("W".repeat(60)));
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().p(px(16.)).overflow_hidden().child(
            div()
                .w_full()
                .items_stretch()
                .transform(Rc::from([Transform::Translate(
                    px(0.).into(),
                    px(1.).into(),
                )]))
                .child(
                    div()
                        .h(px(40.))
                        .text_input(field)
                        .auto_focus()
                        .overflow_hidden()
                        .child(
                            text(field)
                                .text_size(px(16.))
                                .w_full()
                                .white_space(WhiteSpace::Pre),
                        ),
                )
                .child(div().h(px(28.)).bg(rgb(0xe20102))),
        )
    }))?;
    let size = Size {
        width: px(320.),
        height: px(128.),
    };
    let scale = RasterScale::ONE;
    let physical = scale.buffer_size(size)?;
    let red_pixels = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[..3] == [226, 1, 2])
            .count()
    };
    for position in [CaretMove::Start, CaretMove::End] {
        ui.context()
            .update_in_place(field, |s| s.move_caret(position))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        let frame = ui.record_frame(view)?;
        let cpu = Surface::draw_view(&frame, physical, scale)?;
        let (tx, rx) = std::sync::mpsc::channel();
        let index = renderer.capture(&frame, physical, scale, wgpu::Color::WHITE, move |img| {
            let _ = tx.send(img);
        })?;
        device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })?;
        let gpu = rx.recv()??;
        assert_eq!(red_pixels(&cpu.rgba), 288 * 28);
        assert_eq!(
            red_pixels(&gpu),
            red_pixels(&cpu.rgba),
            "caret at {position:?}"
        );
    }
    Ok(())
}
