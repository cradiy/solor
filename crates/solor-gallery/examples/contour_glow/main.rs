//! Click to cycle through blended, wide contour and compact contour glows.
mod blended;
mod wide;
use anyhow::Result;
use solor::{LayerShader, Styled, Ui, component, div, layer_pair, px, rgb, text};
use solor_platform::{Renderer, WindowOptions, run_window};

fn main() -> Result<()> {
    let glow =
        LayerShader::new(include_str!("horizontal.wgsl")).then(include_str!("composite.wgsl"));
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
                        layer_pair(
                            blended::shader(rgb(0xff4214)),
                            [9., 3., 0., 0.],
                            title(),
                            div(),
                        )
                    })
                    .child_when(broad, move || {
                        layer_pair(
                            wide::shader(wide::RADIUS as f32, [1., 0.26, 0.08]),
                            [0.5, 0., 0., 0.],
                            title(),
                            div(),
                        )
                    })
                    .child_when(compact, move || {
                        layer_pair(glow.clone(), [14., 1., 0.26, 0.08], title(), div())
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
