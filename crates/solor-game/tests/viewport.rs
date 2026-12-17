//! Drive accepted frames through the same view callbacks as the window host.
use anyhow::Result;
use solor::{
    Draw, Styled, Ui, ViewId, component, div,
    layout::{Origin, Size},
    px, rgb,
};
use solor_game::{DrawContext, Game, UpdateContext, game};
use std::{cell::Cell, rc::Rc, time::Duration};

struct Counter(u32);

impl Game for Counter {
    type Action = ();
    type Event = u32;

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        self.0 += 1;
        cx.emit(self.0);
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        cx.fill_rect(
            Origin::default(),
            Size {
                width: px(self.0 as f32 + 1.),
                height: px(1.),
            },
            rgb(0x66ccee),
        )
    }
}

fn submit(ui: &mut Ui, view: ViewId, active: bool) -> Result<Vec<Draw>> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(240.),
            height: px(160.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    assert_eq!(frame.requests_animation_frame(), active);
    let (draws, pointer) = frame.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(draws)
}

#[test]
fn pause_hide_and_window_blur_exclude_inactive_time() -> Result<()> {
    let mut ui = Ui::new();
    let world = ui.context().signal(Counter(0));
    let running = ui.context().signal(true);
    let visible = ui.context().signal(true);
    let view = ui.mount(
        game(world)
            .tick_rate(100)
            .running(running)
            .visible_when(visible),
    )?;
    submit(&mut ui, view, true)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    for i in 0..3 {
        let resume = Duration::from_secs((i + 1) * 10);
        match i {
            0 => ui.context().set(running, false)?,
            1 => ui.context().set(visible, false)?,
            _ => ui.set_window_keyboard_focus(view, false)?,
        }
        ui.dispatch_frame(view, resume - Duration::from_secs(1))?;
        submit(&mut ui, view, false)?;
        match i {
            0 => ui.context().set(running, true)?,
            1 => ui.context().set(visible, true)?,
            _ => ui.set_window_keyboard_focus(view, true)?,
        }
        assert!(ui.next_redraw(view).is_some());
        submit(&mut ui, view, true)?;
        ui.dispatch_frame(view, resume)?;
        ui.dispatch_frame(view, resume + Duration::from_millis(10))?;
        assert_eq!(ui.context().read(world)?.0, i as u32 + 1);
    }
    Ok(())
}

#[test]
fn two_worlds_advance_independently_and_reuse_static_ui() -> Result<()> {
    let mut ui = Ui::new();
    let first = ui.context().signal(Counter(0));
    let second = ui.context().signal(Counter(0));
    let paints = Rc::new(Cell::new(0));
    let calls = paints.clone();
    let events = ui.context().signal(Vec::new());
    let view = ui.mount(component(move |_| {
        div()
            .flex_col()
            .child(div().h(px(20.)).w_full().paint(move |cx| {
                calls.set(calls.get() + 1);
                cx.fill(cx.size, rgb(0x334455));
                Ok(())
            }))
            .child(
                game(first)
                    .tick_rate(120)
                    .flex_1()
                    .w_full()
                    .on_event(move |step, cx| {
                        let after = cx.read(first)?.0;
                        cx.update_in_place(events, |log| log.push((step, after)))
                    }),
            )
            .child(game(second).tick_rate(60).flex_1().w_full())
    }))?;
    submit(&mut ui, view, true)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    submit(&mut ui, view, true)?;
    ui.dispatch_frame(view, Duration::from_millis(17))?;
    submit(&mut ui, view, true)?;
    assert_eq!(ui.context().read(events)?, &[(1, 2), (2, 2)]);
    assert_eq!(ui.context().read(second)?.0, 1);
    assert_eq!(paints.get(), 1);
    Ok(())
}

#[test]
fn paused_world_edits_repaint_and_owned_game_releases_its_listener() -> Result<()> {
    let mut ui = Ui::new();
    let world = ui.context().signal(Counter(0));
    let view = ui.mount(game(world).running(false))?;
    let before = submit(&mut ui, view, false)?;
    ui.context().update_in_place(world, |w| w.0 = 5)?;
    let after = submit(&mut ui, view, false)?;
    assert_ne!(before, after);
    ui.unmount(view)?;
    assert_eq!(ui.context().read(world)?.0, 5);
    let observed = Rc::new(Cell::new(0));
    let listener = observed.clone();
    let owned = ui.mount(game(Counter(2)).on_event(move |value, _| {
        listener.set(value);
        Ok(())
    }))?;
    submit(&mut ui, owned, true)?;
    ui.dispatch_frame(owned, Duration::ZERO)?;
    ui.dispatch_frame(owned, Duration::from_millis(17))?;
    assert_eq!(observed.get(), 3);
    ui.unmount(owned)?;
    assert_eq!(Rc::strong_count(&observed), 1);
    Ok(())
}
