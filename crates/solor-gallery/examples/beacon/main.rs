//! Orbit a coastal lighthouse with the mouse or arrow keys.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod island;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod scene;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> anyhow::Result<()> {
    use scene::{Action, Beacon};
    use solor::{
        ScrollAxis, SharedString, Styled, Ui, component, div,
        keyboard::Key,
        pointer::PointerButton,
        px, rgb, rgba,
        style::{Cursor, PointerEvents},
        text,
    };
    use solor_game::{GameClock, bindings, game};
    use solor_platform::{FramePacing, GpuWindowExt, Renderer, WindowOptions, run_window_with};
    use std::time::Duration;

    run_window_with(
        WindowOptions::new("Cape Ember")
            .renderer(Renderer::Gpu)
            .frame_pacing(FramePacing::Limit(120))
            .size(px(1080.), px(720.)),
        Ui::new(),
        |window| {
            component(move |cx| {
                let Some(gpu) = window.gpu_context() else {
                    return div().child(text("A GPU window is required."));
                };
                let scene = match Beacon::new(gpu) {
                    Ok(scene) => scene,
                    Err(err) => return div().child(text(format!("{err:#}"))),
                };
                const HINT: &str = "ORBIT   /   4× MSAA";
                let detail = cx.signal(SharedString::from(HINT));
                let fps = cx.signal(SharedString::from("GPU"));
                let mut last = window.frame_stats();
                div()
                    .w_full()
                    .h_full()
                    .overflow_hidden()
                    .child(
                        game(scene)
                            .w_full()
                            .h_full()
                            .cursor(Cursor::Grab)
                            .clock(GameClock::variable(Duration::from_millis(50)))
                            .auto_focus()
                            .on_event(move |name, cx| cx.set(detail, name.unwrap_or(HINT).into()))
                            .bind_vector(bindings::ARROWS, Action::Orbit)
                            .bind(PointerButton::Primary, Action::Drag)
                            .bind_scroll(ScrollAxis::Vertical, Action::Zoom)
                            .bind(Key::R, Action::Reset),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(26.))
                            .left(px(30.))
                            .flex_col()
                            .pointer_events(PointerEvents::None)
                            .child(
                                text("CAPE EMBER")
                                    .text_color(rgb(0xfff7dc))
                                    .font_weight(800)
                                    .text_size(px(24.)),
                            )
                            .child(
                                text(detail)
                                    .text_color(rgb(0xffdbb0))
                                    .text_size(px(12.)),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(26.))
                            .right(px(28.))
                            .rounded_full()
                            .bg(rgba(0x14203891))
                            .px(px(15.))
                            .py(px(7.))
                            .pointer_events(PointerEvents::None)
                            .child(
                                text(fps)
                                    .text_color(rgb(0xfff7dc))
                                    .font_weight(600)
                                    .text_size(px(13.)),
                            )
                            .on_frame(move |_, cx| {
                                let Some(now) = window.frame_stats() else {
                                    return Ok(());
                                };
                                let previous = *last.get_or_insert(now);
                                if now.sampled_at.duration_since(previous.sampled_at)
                                    >= Duration::from_millis(500)
                                {
                                    last = Some(now);
                                    if let Some(rate) = now.rates_since(previous) {
                                        cx.set(
                                            fps,
                                            format!("{:.0} FPS  ·  Submitted", rate.submitted)
                                                .into(),
                                        )?;
                                    }
                                }
                                Ok(())
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .bottom(px(22.))
                            .left(px(28.))
                            .rounded_full()
                            .bg(rgba(0x0f1c34b8))
                            .px(px(18.))
                            .py(px(10.))
                            .pointer_events(PointerEvents::None)
                            .child(
                                text("Click to inspect     /     Drag to orbit     /     Scroll to zoom     /     R to reset")
                                    .text_color(rgb(0xfff3db))
                                    .text_size(px(13.)),
                            ),
                    )
            })
        },
    )
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("Beacon requires a desktop GPU window")
}
