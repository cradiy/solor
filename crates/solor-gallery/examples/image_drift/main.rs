//! Click the moving image field to crossfade to the next image.
use anyhow::Result;
use solor::{ImageAsset, Styled, Ui, component, div, px};
use solor_effects::ImageDrift;
use solor_platform::{Renderer, WindowOptions, run_window};
use std::time::Duration;

fn main() -> Result<()> {
    let images = [
        ImageAsset::from_bytes(include_bytes!(
            "../../../solor-platform/examples/image/kingfisher.webp"
        ))?,
        ImageAsset::from_bytes(include_bytes!("../animated_images/dawn.webp"))?,
    ];
    let scene = component(move |cx| {
        let image = cx.signal(images[0].clone());
        let elapsed = cx.signal(Duration::ZERO);
        let mut start = None;
        div()
            .w_full()
            .h_full()
            .child(
                ImageDrift {
                    adaptive: true,
                    downsample: 4,
                    ..Default::default()
                }
                .element(image, elapsed),
            )
            .on_click(move |cx| {
                cx.update(image, |value| {
                    *value = images[usize::from(*value == images[0])].clone();
                })
            })
            .on_frame(move |now, cx| cx.set(elapsed, now.saturating_sub(*start.get_or_insert(now))))
    });
    run_window(
        WindowOptions::new("Image drift · Click to switch")
            .renderer(Renderer::Gpu)
            .size(px(760.), px(520.)),
        Ui::new(),
        scene,
    )
}
