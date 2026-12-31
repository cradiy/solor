//! Standalone interactive `PageCurlView` book specimen.
//!
//! Run with `cargo run -p solor-gallery --features gpu --example page_curl`.
use anyhow::Result;
use solor::{Styled, Ui, component, div, px, rgb};
use solor_neutral::NeutralTheme;
use solor_platform::{Renderer, WindowOptions, run_window};
use solor_widgets::{WidgetThemeRuntime, provide_widget_theme};

fn main() -> Result<()> {
    let options = WindowOptions::new("Solor Page Curl")
        .size(px(980.0), px(680.0))
        .renderer(Renderer::Gpu);
    let mut ui = Ui::new();
    let theme = WidgetThemeRuntime::new(&mut ui.context(), NeutralTheme::light());
    run_window(
        options,
        ui,
        component(move |_| {
            provide_widget_theme(
                theme,
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(rgb(0xf2efe9))
                    .child(solor_gallery::page_curl::page(false)),
            )
        }),
    )
}
