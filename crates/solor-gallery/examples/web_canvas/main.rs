//! A click counter for desktop, browser, and Android hosts.

use solor::{SharedString, Styled, Ui, component, div, px, rgb, sleep, text};
use solor_platform::{WindowOptions, run_window};
use std::time::Duration;

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    let root = component(|cx| {
        let count = cx.signal(0_u32);
        let label = cx.signal(SharedString::from("Clicks: 0"));
        div()
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .bg(rgb(0xf8f7f2))
            .child(
                div()
                    .rounded_lg()
                    .p(px(16.))
                    .bg(rgb(0x253c34))
                    .text_color(rgb(0xf4f6e4))
                    .child(text(label).text_size(px(22.)))
                    .on_click(move |cx| {
                        cx.spawn(move |cx| async move {
                            sleep(Duration::from_millis(150)).await?;
                            let next = cx.read(count, |value| value.wrapping_add(1))?;
                            cx.set(count, next)?;
                            cx.set(label, format!("Clicks: {next}").into())
                        });
                        Ok(())
                    }),
            )
    });
    run_window(WindowOptions::new("Click Counter"), Ui::new(), root)
}
