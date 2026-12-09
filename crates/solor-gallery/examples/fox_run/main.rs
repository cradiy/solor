//! A continuously galloping vector fox. Click to hold or resume its stride.
mod fox;

use anyhow::Result;
use fox::Fox;
use solor::{Styled, Ui, component, div, px, rgb};
use solor_platform::{WindowOptions, run_window};
use std::{cell::Cell, rc::Rc, time::Duration};

fn main() -> Result<()> {
    let fox = Fox::new()?;
    let view = component(move |cx| {
        let running = cx.signal(true);
        let phase = cx.signal(0f32);
        let last = Rc::new(Cell::new(None::<Duration>));
        let reset = last.clone();
        div()
            .w_full()
            .h_full()
            .flex_col()
            .items_center()
            .justify_center()
            .bg(rgb(0x172c2d))
            .child(
                div()
                    .w(px(240.))
                    .h(px(200.))
                    .rounded(px(54.))
                    .bg(rgb(0xf5e9cb))
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(div().w(px(212.)).h(px(152.)).paint(move |cx| {
                        let t = *cx.read(phase)?;
                        fox.paint(cx, t)
                    }))
                    .on_click(move |cx| {
                        reset.set(None);
                        cx.update(running, |v| *v = !*v)
                    })
                    .on_frame_when(running, move |now, cx| {
                        let dt = now.saturating_sub(last.replace(Some(now)).unwrap_or(now));
                        cx.update(phase, |p| {
                            *p = ((f64::from(*p) + dt.as_secs_f64() / 0.84) % 1.) as f32
                        })
                    }),
            )
    });
    run_window(
        WindowOptions::new("Fox run · Click to pause").size(px(440.), px(320.)),
        Ui::new(),
        view,
    )
}
