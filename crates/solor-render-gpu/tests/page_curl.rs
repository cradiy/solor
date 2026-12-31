//! GPU-vs-CPU parity tests for [`PageCurl`] across single-page and spread layouts.
use std::time::Duration;

use anyhow::Result;
use solor::{
    SnapshotTransition, Styled, Ui, component, div,
    layout::Size,
    px,
    raster::RasterScale,
    rgb, snapshot_transition,
    style::{Background, Property},
};
use solor_effects::{PageCurl, PageCurlBack, PageCurlDirection, PageCurlLayout};
use solor_render_cpu::pixels::Surface;
use solor_render_gpu::Renderer;

#[test]
#[ignore = "requires a GPU adapter"]
fn page_curl_gpu_matches_cpu_for_single_and_spread() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let mut gpu = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm)?;
    let size = Size {
        width: px(240.0),
        height: px(160.0),
    };
    let scale = RasterScale::ONE;
    let physical = scale.buffer_size(size)?;

    for (layout, direction) in [
        (PageCurlLayout::Single, PageCurlDirection::Next),
        (PageCurlLayout::Single, PageCurlDirection::Previous),
        (PageCurlLayout::Spread, PageCurlDirection::Next),
        (PageCurlLayout::Spread, PageCurlDirection::Previous),
    ] {
        let mut ui = Ui::new();
        let page = ui.context().signal(0_u8);
        let transition = SnapshotTransition::new(&mut ui.context());
        let view = ui.mount(component({
            let transition = transition.clone();
            move |_| {
                snapshot_transition(
                    transition,
                    div()
                        .w_full()
                        .h_full()
                        .flex()
                        .flex_row()
                        .child(div().w_full().h_full().flex_1().bg(Property::from_signal(
                            page,
                            |&p| {
                                Background::from(if p == 0 { rgb(0xdc2626) } else { rgb(0x16a34a) })
                            },
                        )))
                        .child(div().w_full().h_full().flex_1().bg(Property::from_signal(
                            page,
                            |&p| {
                                Background::from(if p == 0 { rgb(0x2563eb) } else { rgb(0xeab308) })
                            },
                        ))),
                )
            }
        }))?;

        ui.flush()?;
        ui.layout(view, size)?;
        let _ = ui.record_frame(view)?;

        let spec = PageCurl::next()
            .layout(layout)
            .direction(direction)
            .back(PageCurlBack::default())
            .duration(Duration::from_millis(400))
            .into_spec();
        transition.start_interactive(&mut ui.context(), spec, move |cx| cx.set(page, 1))?;
        transition.set_progress(&mut ui.context(), 0.42)?;
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;

        let cpu = Surface::draw_view(&frame, physical, scale)?;
        let (tx, rx) = std::sync::mpsc::channel();
        let index = gpu.capture(
            &frame,
            physical,
            scale,
            wgpu::Color::TRANSPARENT,
            move |img| {
                let _ = tx.send(img);
            },
        )?;
        device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })?;
        let gpu_rgba = rx.recv()??;

        let mut mismatch_pixels = 0usize;
        let total = (physical.width * physical.height) as usize;
        for (a, b) in cpu
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(gpu_rgba.as_chunks::<4>().0.iter())
        {
            let diff = (0..4)
                .map(|c| (i16::from(a[c]) - i16::from(b[c])).abs())
                .max()
                .unwrap_or(0);
            if diff > 6 {
                mismatch_pixels += 1;
            }
        }
        assert!(
            mismatch_pixels * 100 <= total,
            "{layout:?}/{direction:?}: GPU/CPU parity exceeded 1% tolerance ({mismatch_pixels}/{total} pixels differed > 6)"
        );
    }

    Ok(())
}
