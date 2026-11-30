//! A click counter for the browser canvas or a desktop window.

use solor::{SharedString, Styled, Ui, component, div, px, rgb, text};
use solor_platform::{WindowOptions, run_window};

fn main() -> anyhow::Result<()> {
    let ui = Ui::with_font(
        include_bytes!("../../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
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
                            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                            wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(
                                &wasm_bindgen::JsValue::UNDEFINED,
                            ))
                            .await
                            .map_err(|error| anyhow::anyhow!("browser promise: {error:?}"))?;
                            let next = cx.read(count, |value| value.wrapping_add(1))?;
                            cx.set(count, next)?;
                            cx.set(label, format!("Clicks: {next}").into())
                        });
                        Ok(())
                    }),
            )
    });
    run_window(WindowOptions::new("Click Counter"), ui, root)
}
