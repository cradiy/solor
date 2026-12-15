//! Six elastic balls sharing a table with retained Solor controls.
mod table;

use anyhow::Result;
use solor::{
    Div, FocusHandle, Render, SharedString, Styled, Ui, color_stop, component, div, keyboard::Key,
    layout::Origin, linear_gradient, px, rgb, rgba, style::Property, text,
};
use solor_game::game;
use solor_platform::{WindowOptions, run_window};
use table::{Control, Table};

fn main() -> Result<()> {
    run_window(
        WindowOptions::new("Kinetic").size(px(820.), px(540.)),
        Ui::new(),
        view()?,
    )
}

fn control() -> Div {
    div()
        .w(px(86.))
        .h(px(36.))
        .rounded_full()
        .flex_row()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(14.))
        .font_weight(600)
}

fn view() -> Result<impl Render> {
    let table = Table::new()?;
    let felt = linear_gradient(
        180.,
        [color_stop(rgb(0x15595c), 0.), color_stop(rgb(0x0c3b43), 1.)],
    )?;
    Ok(component(move |cx| {
        let world = cx.signal(table);
        let impacts = cx.signal(0u32);
        let running = cx.signal(true);
        let focus = FocusHandle::new();
        let refocus = cx.signal(false);
        let action = Property::<SharedString>::from_signal(running, |playing| {
            if *playing { "Pause" } else { "Resume" }.into()
        });
        let count = Property::<SharedString>::from_signal(impacts, |n| format!("{n:04}").into());
        let header = div()
            .on_frame_when(refocus, move |_, cx| {
                cx.set(refocus, false)?;
                cx.focus(focus)
            })
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(text("Kinetic").font_weight(700).text_size(px(26.)).flex_1())
            .child(
                control()
                    .bg(rgb(0x23373c))
                    .child(text("Reset"))
                    .on_click(move |cx| {
                        let reset = Table::new()?;
                        cx.update_in_place(world, |game| *game = reset)?;
                        cx.focus(focus)?;
                        cx.set(impacts, 0)
                    }),
            )
            .child(
                control()
                    .bg(rgb(0xbcf5cd))
                    .text_color(rgb(0x102528))
                    .child(text(action))
                    .on_click(move |cx| {
                        let resume = !*cx.read(running)?;
                        cx.set(running, resume)?;
                        cx.set(refocus, resume)
                    }),
            );

        let field = div()
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .rounded(px(24.))
            .overflow_hidden()
            .bg(felt)
            .paint(|cx| {
                let w = cx.size.width.get();
                let h = cx.size.height.get();
                let x = px(w * 0.5);
                for i in 1..20 {
                    cx.fill_circle(
                        Origin {
                            x,
                            y: px(h * i as f32 / 20.),
                        },
                        px(1.3),
                        rgba(0xe0fff34a),
                    )?;
                }
                for u in [0.25, 0.75] {
                    let spot = Origin {
                        x: px(w * u),
                        y: px(h * 0.5),
                    };
                    cx.fill_circle(spot, px(7.), rgba(0xcaffed1a))?;
                    cx.fill_circle(spot, px(2.), rgba(0xcaffed70))?;
                }
                Ok(())
            })
            .child(
                game(world)
                    .w_full()
                    .h_full()
                    .tick_rate(120)
                    .running(running)
                    .auto_focus()
                    .track_focus(focus)
                    .bind(Key::ArrowLeft, Control::Left)
                    .bind(Key::ArrowRight, Control::Right)
                    .bind(Key::ArrowUp, Control::Up)
                    .bind(Key::ArrowDown, Control::Down)
                    .bind(Key::Space, Control::Reverse)
                    .on_event(move |hits, cx| cx.set(impacts, hits)),
            )
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() && cx.update_in_place(world, |t| t.grab(event))? {
                    cx.capture_pointer();
                }
                Ok(())
            })
            .on_pointer_move(move |event, cx| {
                if cx.read(world)?.holds(event.pointer_id()) {
                    cx.update_in_place(world, |t| t.reposition(event))?;
                }
                Ok(())
            })
            .on_pointer_up(move |event, cx| {
                if event.is_primary_action() && cx.read(world)?.holds(event.pointer_id()) {
                    cx.update_in_place(world, |t| {
                        t.reposition(event);
                        t.release();
                    })?;
                }
                Ok(())
            })
            .on_pointer_cancel(move |id, cx| {
                if cx.read(world)?.holds(id) {
                    cx.update_in_place(world, Table::release)?;
                }
                Ok(())
            });

        let footer = div()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .text_size(px(14.))
            .text_color(rgb(0xa1b9bb))
            .child(
                text("Drag any ball   ·   Arrow keys steer the white ball   ·   Space reverses it")
                    .flex_1(),
            )
            .child(text("Impacts"))
            .child(
                text(count)
                    .font_weight(700)
                    .text_color(rgb(0xbcf5cd))
                    .w(px(48.)),
            );
        div()
            .w_full()
            .h_full()
            .flex_col()
            .p(px(20.))
            .gap(px(16.))
            .bg(rgb(0x101e24))
            .text_color(rgb(0xf5f6eb))
            .child(header)
            .child(field)
            .child(footer)
    }))
}
