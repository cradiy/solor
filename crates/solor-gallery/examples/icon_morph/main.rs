//! Click the icon to reverse its play/pause morph.
use anyhow::Result;
use solor::{FillRule, Styled, Ui, component, div, px, rgb};
use solor_effects::PathMorph;
use solor_platform::{WindowOptions, run_window};
use std::{cell::Cell, rc::Rc, time::Duration};

fn main() -> Result<()> {
    // Split the play silhouette on the future gap between the two pause bars.
    let icon = PathMorph::from_svg(
        "M 22 12 L 46 26 L 46 70 L 22 84 Z M 46 26 L 83 47.6 L 83 48.4 L 46 70 Z",
        "M 22 16 L 40 16 L 40 80 L 22 80 Z M 56 16 L 74 16 L 74 80 L 56 80 Z",
        px(0.12),
    )?;
    let view = component(move |cx| {
        let progress = cx.signal(0f32);
        let active = cx.signal(false);
        let forward = Rc::new(Cell::new(false));
        let direction = forward.clone();
        let clock = Rc::new(Cell::new(None::<Duration>));
        let reset = clock.clone();
        div()
            .w_full()
            .h_full()
            .flex_col()
            .items_center()
            .justify_center()
            .bg(rgb(0x111a20))
            .child(
                div()
                    .w(px(152.))
                    .h(px(152.))
                    .rounded_full()
                    .bg(rgb(0x283e42))
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(div().w(px(96.)).h(px(96.)).paint(move |cx| {
                        let t = *cx.read(progress)?;
                        icon.fill(cx, t * t * (3. - 2. * t), rgb(0xa8f4d9), FillRule::NonZero)
                    }))
                    .on_click(move |cx| {
                        direction.set(!direction.get());
                        reset.set(None);
                        cx.set(active, true)
                    })
                    .on_frame_when(active, move |now, cx| {
                        let dt = now
                            .saturating_sub(clock.replace(Some(now)).unwrap_or(now))
                            .as_secs_f32();
                        let t = *cx.read(progress)?;
                        let next =
                            (t + if forward.get() { dt / 0.48 } else { -dt / 0.48 }).clamp(0., 1.);
                        cx.set(progress, next)?;
                        if next == if forward.get() { 1. } else { 0. } {
                            cx.set(active, false)?;
                        }
                        Ok(())
                    }),
            )
    });
    run_window(
        WindowOptions::new("Play / Pause · Click to morph").size(px(440.), px(320.)),
        Ui::new(),
        view,
    )
}
