//! Click to cycle through blended, wide contour and compact contour glows.
use anyhow::Result;
use solor::{Styled, Ui, component, div, px, rgb, text};
use solor_effects::ContourGlow;
use solor_platform::{Renderer, WindowOptions, run_window};

fn main() -> Result<()> {
    let tint = rgb(0xff4214);
    let mut ui = Ui::new();
    let mode = ui.context().signal(0u8);
    let blended = ui.context().derived(move |cx| Ok(*cx.read(mode)? == 0))?;
    let broad = ui.context().derived(move |cx| Ok(*cx.read(mode)? == 1))?;
    let compact = ui.context().derived(move |cx| Ok(*cx.read(mode)? == 2))?;
    let scene = component(move |_| {
        let title = || {
            div()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .child(
                    text("Afterglow")
                        .text_size(px(62.))
                        .text_color(rgb(0xffeddd)),
                )
        };
        div()
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .bg(rgb(0x15101c))
            .on_click(move |cx| cx.update(mode, |value| *value = (*value + 1) % 3))
            .child(
                div()
                    .w_full()
                    .h_full()
                    .child_when(blended, move || {
                        ContourGlow::Blended {
                            spread: px(9.),
                            intensity: 3.,
                            tint,
                        }
                        .apply(title())
                    })
                    .child_when(broad, move || {
                        ContourGlow::Wide {
                            radius_device_pixels: 64,
                            threshold: 0.5,
                            tint,
                        }
                        .apply(title())
                    })
                    .child_when(compact, move || {
                        ContourGlow::Compact {
                            radius: px(14.),
                            tint,
                        }
                        .apply(title())
                    }),
            )
    });
    run_window(
        WindowOptions::new("Contour glow · Click to switch glow")
            .renderer(Renderer::Gpu)
            .size(px(480.), px(240.)),
        ui,
        scene,
    )
}
