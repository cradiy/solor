//! Click the landscape to transition between dawn and dusk.
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use solor::{
    PaintContext, Styled, Ui, color_stop, component, div, layout::Origin, linear_gradient, px, rgb,
};
use solor_platform::{Renderer, WindowOptions, run_window};

fn landscape(cx: &mut PaintContext<'_>, dusk: bool) -> Result<()> {
    let w = cx.size.width.get();
    let h = cx.size.height.get();
    let point = |x: f32, y: f32| Origin {
        x: px(x * w),
        y: px(y * h),
    };
    let (sky, horizon, sun, far, near, x) = if dusk {
        (0x25365c, 0xb88a95, 0xfce5c1, 0x675c79, 0x30384f, 0.76)
    } else {
        (0x87c5c8, 0xffdfa9, 0xfff0c6, 0x638b8a, 0x305e65, 0.31)
    };
    cx.fill(
        cx.size,
        linear_gradient(
            180.,
            [color_stop(rgb(sky), 0.), color_stop(rgb(horizon), 1.)],
        )?,
    );
    cx.fill_circle(point(x, 0.38), px(h * 0.15), rgb(sun))?;
    let peak = if dusk { 0.64 } else { 0.4 };
    cx.fill_polygon(
        [
            point(0., 0.72),
            point(peak, 0.39),
            point(0.83, 0.64),
            point(1., 0.52),
            point(1., 1.),
            point(0., 1.),
        ],
        rgb(far),
    )?;
    cx.fill_polygon(
        [
            point(0., 0.81),
            point(0.26, 0.67),
            point(0.56, 0.79),
            point(1., 0.58),
            point(1., 1.),
            point(0., 1.),
        ],
        rgb(near),
    )
}

fn main() -> Result<()> {
    let shader: Arc<str> = include_str!("pixelate.wgsl").into();
    let scene = component(move |cx| {
        let running = cx.signal(false);
        let phase = cx.signal(0_f32);
        let mut start: Option<Duration> = None;
        let mut reverse = false;
        div().w_full().h_full().p(px(24.)).bg(rgb(0x20292b)).child(
            div()
                .w_full()
                .h_full()
                .rounded(px(12.))
                .overflow_hidden()
                .on_click(move |cx| cx.set(running, true))
                .on_frame_when(running, move |now, cx| {
                    let t =
                        (now.saturating_sub(*start.get_or_insert(now)).as_secs_f32() / 0.9).min(1.);
                    cx.set(phase, if reverse { 1. - t } else { t })?;
                    if t >= 1. {
                        reverse = !reverse;
                        start = None;
                        cx.set(running, false)?;
                    }
                    Ok(())
                })
                .child(solor::layer_pair(
                    shader,
                    solor::style::Property::from_signal(phase, |t| [*t, 0., 0., 0.]),
                    div().w_full().h_full().paint(|cx| landscape(cx, false)),
                    div().w_full().h_full().paint(|cx| landscape(cx, true)),
                )),
        )
    });
    run_window(
        WindowOptions::new("Dawn and dusk · Click to transition")
            .renderer(Renderer::Gpu)
            .size(px(640.), px(420.)),
        Ui::new(),
        scene,
    )
}
