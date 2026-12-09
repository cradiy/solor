//! Scroll the swatches and click to move the blur between the top and bottom edges.
use anyhow::Result;
use solor::{
    BlurEdge, ProgressiveBlur, Styled, Ui, component, div, progressive_blur, px, rgb, text,
    uniform_list,
};
use solor_platform::{WindowOptions, run_window};

fn main() -> Result<()> {
    let scene = component(|cx| {
        let settings = cx.signal(ProgressiveBlur {
            extent: px(128.),
            ..Default::default()
        });
        let colors = [
            ("Vermilion", 0xe8735b),
            ("Saffron", 0xe7bc6a),
            ("Celadon", 0xa0c9ae),
            ("Lagoon", 0x62a8a4),
            ("Iris", 0xa297cb),
            ("Rose", 0xdba0ae),
        ];
        let swatches = uniform_list(120, px(48.), move |index: usize| {
            let (name, color) = colors[index % colors.len()];
            div()
                .h(px(48.))
                .flex_row()
                .items_center()
                .gap(px(16.))
                .px(px(20.))
                .child(div().w(px(64.)).h(px(24.)).bg(rgb(color)))
                .child(text(format!("{:03}   {name}", index + 1)).text_color(rgb(0xe6e5de)))
        })
        .w_full()
        .h_full();
        div()
            .w_full()
            .h_full()
            .bg(rgb(0x182326))
            .child(progressive_blur(swatches, settings))
            .on_click(move |cx| {
                cx.update(settings, |blur| {
                    blur.edge = if blur.edge == BlurEdge::Top {
                        BlurEdge::Bottom
                    } else {
                        BlurEdge::Top
                    };
                })
            })
    });
    run_window(
        WindowOptions::new("Swatches · Click to switch edge").size(px(400.), px(410.)),
        Ui::new(),
        scene,
    )
}
