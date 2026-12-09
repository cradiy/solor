//! Compare linear and eased travel along the same measured cubic path.
use anyhow::Result;
use solor::{
    Div, Signal, Styled, Ui, component, div,
    layout::Origin,
    px, rgb,
    style::{Property, Transform},
    text,
};
use solor_effects::MotionPath;
use solor_platform::{WindowOptions, run_window};
use std::{cell::Cell, rc::Rc, time::Duration};

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn lane(path: MotionPath, progress: Signal<f32>, eased: bool) -> Div {
    let track = path.points();
    let pose = Property::from_signal(progress, move |&t| {
        let pose = path.sample(if eased { t * t * (3. - 2. * t) } else { t });
        Rc::<[Transform]>::from([
            Transform::Translate(pose.position.x.into(), pose.position.y.into()),
            Transform::RotateDegrees(pose.heading),
        ])
    });
    let ink = if eased { rgb(0xffac80) } else { rgb(0x79ddc4) };
    div()
        .flex_col()
        .gap(px(4.))
        .child(
            text(if eased { "Ease in–out" } else { "Linear" })
                .text_size(px(15.))
                .text_color(ink),
        )
        .child(
            div()
                .relative()
                .w(px(520.))
                .h(px(96.))
                .child(
                    div()
                        .absolute()
                        .w_full()
                        .h_full()
                        .paint(move |cx| cx.stroke_polyline(track.clone(), px(2.), rgb(0x526067))),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(-10.))
                        .top(px(-7.))
                        .w(px(20.))
                        .h(px(14.))
                        .transform(pose)
                        .paint(move |cx| {
                            cx.fill_polygon(
                                [point(20., 7.), point(0., 14.), point(4., 7.), point(0., 0.)],
                                ink,
                            )
                        }),
                ),
        )
}

fn main() -> Result<()> {
    let path = MotionPath::cubic(
        point(14., 72.),
        [
            [point(110., 72.), point(100., 14.), point(180., 14.)],
            [point(245., 14.), point(245., 82.), point(310., 82.)],
            [point(393., 82.), point(395., 28.), point(506., 28.)],
        ],
        px(0.1),
    )?;
    let scene = component(move |cx| {
        let progress = cx.signal(0f32);
        let playing = cx.signal(true);
        let start = Rc::new(Cell::new(None::<Duration>));
        let reset = start.clone();
        div()
            .w_full()
            .h_full()
            .bg(rgb(0x151c20))
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(20.))
            .child(lane(path.clone(), progress, false))
            .child(lane(path, progress, true))
            .child(
                div()
                    .bg(rgb(0x303e43))
                    .rounded_md()
                    .px(px(16.))
                    .py(px(7.))
                    .child(text("Replay").text_size(px(14.)).text_color(rgb(0xf1f5ef)))
                    .on_click(move |cx| {
                        reset.set(None);
                        cx.set(progress, 0.)?;
                        cx.set(playing, true)
                    }),
            )
            .on_frame_when(playing, move |now, cx| {
                let origin = start.get().unwrap_or(now);
                start.set(Some(origin));
                let t = (now.saturating_sub(origin).as_secs_f32() / 3.).min(1.);
                cx.set(progress, t)?;
                if t >= 1. {
                    cx.set(playing, false)?;
                }
                Ok(())
            })
    });
    run_window(
        WindowOptions::new("Path motion").size(px(640.), px(400.)),
        Ui::new(),
        scene,
    )
}
