//! Click the reading-list key or save the current note.
use anyhow::Result;
use solor::{
    Context, Div, FillRule, PaintContext, Rgba, Signal, Styled, Ui, component, div,
    keyboard::{Key, KeyBinding},
    layout::Origin,
    px, rgb,
    semantics::{Checked, Role},
    style::Property,
    text,
};
use solor_effects::PathMorph;
use solor_platform::{WindowOptions, run_window};
use std::{cell::Cell, rc::Rc, time::Duration};

struct Activate;
const INK: Rgba = rgb(0x24212a);

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn tint(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let mix = |x: u8, y: u8| {
        (f32::from(x) + (f32::from(y) - f32::from(x)) * t.clamp(0., 1.)).round() as u8
    };
    Rgba::new(
        mix(a.red, b.red),
        mix(a.green, b.green),
        mix(a.blue, b.blue),
        255,
    )
}

fn toggle(cx: &mut Context<'_>, button: Div, selected: Signal<bool>, position: Signal<f32>) -> Div {
    let moving = cx.signal(false);
    let clock = Rc::new(Cell::new(None::<Duration>));
    let reset = clock.clone();
    let activate = move |cx: &mut Context<'_>| {
        if !*cx.read(moving)? {
            reset.set(None);
        }
        cx.update(selected, |v| *v = !*v)?;
        cx.set(moving, true)
    };
    let mut velocity = 0.;
    button
        .focusable()
        .cursor_pointer()
        .on_click(activate.clone())
        .on_action(move |_: &Activate, cx| activate(cx))
        .on_frame_when(moving, move |now, cx| {
            let dt = now
                .saturating_sub(clock.replace(Some(now)).unwrap_or(now))
                .as_secs_f32();
            let target = f32::from(*cx.read(selected)?);
            let offset = *cx.read(position)? - target;
            // Exact underdamped spring step, including velocity across direction changes.
            let (sin, cos) = (16. * dt).sin_cos();
            let decay = (-13. * dt).exp();
            let b = (velocity + 13. * offset) / 16.;
            let next = decay * (offset * cos + b * sin);
            velocity = decay * (-13. * (offset * cos + b * sin) + 16. * (b * cos - offset * sin));
            if next.abs() < 0.001 && velocity.abs() < 0.02 {
                velocity = 0.;
                cx.set(position, target)?;
                cx.set(moving, false)
            } else {
                cx.set(position, target + next)
            }
        })
}

fn list_icon(cx: &mut PaintContext<'_>, t: f32) -> Result<()> {
    // The two strokes meet at the same center before settling into a cross.
    for (side, span) in [(-1., 9.5), (1., 7.0)] {
        let angle = side * t * std::f32::consts::FRAC_PI_4;
        let (s, c) = angle.sin_cos();
        let half = span + (9.5 - span) * t;
        let x = 16. + (span - 9.5) * (1. - t);
        let y = 16. + side * 4.2 * (1. - t);
        cx.stroke_polyline(
            [
                point(x - half * c, y - half * s),
                point(x + half * c, y + half * s),
            ],
            px(2.7),
            rgb(0xe2d6fc),
        )?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let ribbon = PathMorph::from_svg(
        "M7 3H15H25V29L16 23L7 29Z",
        "M5 12L13 19L26 6L30 10L13 27L2 16Z",
        px(0.08),
    )?;
    let mut ui = Ui::new();
    ui.bind_keys([
        KeyBinding::new(Key::Enter, Activate),
        KeyBinding::new(Key::Space, Activate),
    ]);
    let scene = component(move |cx| {
        let open = cx.signal(false);
        let saved = cx.signal(false);
        let list_t = cx.signal(0f32);
        let save_t = cx.signal(0f32);
        let list = div()
            .role(Role::Button)
            .label("Reading list")
            .expanded(open)
            .size(px(58.))
            .rounded(px(19.))
            .border(px(1.))
            .border_color(rgb(0x5b5167))
            .bg(Property::from_signal(list_t, |t| {
                tint(rgb(0x36313e), rgb(0x51425f), *t)
            }))
            .items_center()
            .justify_center()
            .child(div().size(px(32.)).paint(move |cx| {
                let t = *cx.read(list_t)?;
                list_icon(cx, t)
            }));
        let save = div()
            .role(Role::CheckBox)
            .label("Save note")
            .checked(Property::from_signal(saved, |v| Checked::from(*v)))
            .w(px(158.))
            .h(px(58.))
            .rounded(px(19.))
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(9.))
            .bg(Property::from_signal(save_t, |t| {
                tint(rgb(0xffb795), rgb(0xc5e2b6), *t)
            }))
            .child(div().size(px(32.)).paint(move |cx| {
                let t = *cx.read(save_t)?;
                cx.with_offset(point(0., -2.5 * (std::f32::consts::PI * t).sin()), |cx| {
                    ribbon.fill(cx, t, INK, FillRule::NonZero)
                })
            }))
            .child(
                text(Property::from_signal(saved, |v| {
                    if *v { "Saved".into() } else { "Save".into() }
                }))
                .text_size(px(19.))
                .text_color(INK),
            );
        let list = toggle(cx, list, open, list_t);
        let save = toggle(cx, save, saved, save_t);
        div()
            .w_full()
            .h_full()
            .bg(rgb(0x201e25))
            .flex_col()
            .items_center()
            .pt(px(72.))
            .gap(px(17.))
            .child(
                text("Walking the estuary")
                    .text_size(px(22.))
                    .text_color(rgb(0xf4ebe4)),
            )
            .child(
                div()
                    .flex_row()
                    .items_center()
                    .p(px(7.))
                    .gap(px(7.))
                    .rounded(px(25.))
                    .border(px(1.))
                    .border_color(rgb(0x49434d))
                    .bg(rgb(0x29262e))
                    .child(list)
                    .child(save),
            )
            .child_when(open, move || {
                div()
                    .w(px(238.))
                    .rounded(px(15.))
                    .p(px(14.))
                    .gap(px(5.))
                    .flex_col()
                    .bg(rgb(0x302b35))
                    .child(
                        text("Reading list")
                            .text_size(px(13.))
                            .text_color(rgb(0xc9b4dc)),
                    )
                    .child(
                        text(Property::from_signal(saved, |v| {
                            if *v {
                                "Walking the estuary".into()
                            } else {
                                "No saved notes".into()
                            }
                        }))
                        .text_size(px(16.))
                        .text_color(rgb(0xf4ebe4)),
                    )
            })
    });
    run_window(
        WindowOptions::new("Icon buttons").size(px(440.), px(340.)),
        ui,
        scene,
    )
}
