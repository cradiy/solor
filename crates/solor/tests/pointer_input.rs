//! Input against host-accepted frames and the live mounted tree.
use std::{cell::Cell, rc::Rc};

use anyhow::Result;
use solor::{
    Styled, Ui, ViewId, component, div,
    layout::{Origin, Size},
    pointer::{
        PointerButton::{Primary, Secondary},
        PointerId,
        PointerInput::{Cancel, Down, Leave, Move, Up},
        PointerKind, PointerSample,
    },
    px, text,
};

fn sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(40.0),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

#[test]
fn primary_press_focuses_the_nearest_focusable_ancestor_independently_of_clicks() -> Result<()> {
    let mut ui = Ui::new();
    let clicked = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div().child(
            div()
                .focusable()
                .size(px(30.0))
                .on_click(move |cx| cx.set(clicked, true))
                .child(div().focusable().size(px(10.0)).child(div().size(px(5.0)))),
        )
    }))?;
    accept(&mut ui, view, 60.0)?;
    let outer = ui.children(view, ui.root(view)?)?.next().unwrap();
    let inner = ui.children(view, outer)?.next().unwrap();
    let inside = sample(1, 2.0, 2.0);
    let edge = sample(1, 20.0, 20.0);
    let background = sample(1, 40.0, 2.0);
    assert_eq!(ui.focused(view)?, None);
    ui.dispatch_pointer(view, Down(inside, Primary))?;
    assert_eq!(ui.focused(view)?, Some(inner));
    ui.dispatch_pointer(view, Up(inside, Primary))?;
    assert!(*ui.context().read(clicked)?);
    ui.dispatch_pointer(view, Down(edge, Secondary))?;
    assert_eq!(ui.focused(view)?, Some(inner));
    ui.dispatch_pointer(view, Up(edge, Secondary))?;
    ui.dispatch_pointer(view, Down(edge, Primary))?;
    assert_eq!(ui.focused(view)?, Some(outer));
    ui.dispatch_pointer(view, Up(edge, Primary))?;
    ui.dispatch_pointer(view, Down(background, Primary))?;
    assert_eq!(ui.focused(view)?, None);
    Ok(())
}

#[test]
fn focus_is_local_to_a_live_visible_mount() -> Result<()> {
    let mut ui = Ui::new();
    let shown = ui.context().signal(true);
    let mounted = ui.context().signal(true);
    let view = ui.mount(component(|_| {
        div()
            .visible_when(shown)
            .child_when(mounted, || div().focusable().size(px(20.0)))
    }))?;
    let other = ui.mount(component(|_| div().focusable()))?;
    let other_root = ui.root(other)?;
    let root = ui.root(view)?;
    let inside = sample(1, 2.0, 2.0);
    accept(&mut ui, view, 60.0)?;
    let child = ui.children(view, root)?.next().unwrap();
    ui.focus(other, other_root)?;
    ui.dispatch_pointer(view, Down(inside, Primary))?;
    assert_eq!(ui.focused(view)?, Some(child));
    assert!(ui.focus(view, root).is_err());
    assert!(ui.focus(view, other_root).is_err());
    assert_eq!(ui.focused(view)?, Some(child));

    ui.context().set(shown, false)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, None);
    assert!(ui.focus(view, child).is_err());
    ui.dispatch_pointer(view, Down(inside, Primary))?;
    assert_eq!(ui.focused(view)?, None);
    ui.context().set(shown, true)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, None);
    ui.focus(view, child)?;
    ui.context().set(mounted, false)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, None);
    ui.context().set(mounted, true)?;
    ui.flush()?;
    let replacement = ui.children(view, root)?.next().unwrap();
    assert_ne!(replacement, child);
    ui.dispatch_pointer(view, Down(inside, Primary))?;
    assert_eq!(ui.focused(view)?, None);
    assert!(ui.focus(view, child).is_err());
    ui.focus(view, replacement)?;
    ui.blur(view)?;
    assert_eq!(ui.focused(view)?, None);
    assert_eq!(ui.focused(other)?, Some(other_root));
    Ok(())
}

#[test]
fn label_hits_button_up_precedes_click_and_bindings_wait_for_flush() -> Result<()> {
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let visible = ui.context().signal(false);
    let released = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .child(
                div()
                    .w(px(40.0))
                    .h(px(20.0))
                    .child(text("A"))
                    .on_pointer_up(move |_, cx| cx.set(released, true))
                    .on_click(move |cx| {
                        assert!(*cx.read(released)?);
                        cx.set(visible, true)
                    }),
            )
            .child_when(visible, div)
    }))?;
    let root = ui.root(view)?;
    let inside = sample(1, 1.0, 1.0);
    let outside = sample(1, 45.0, 1.0);
    accept(&mut ui, view, 60.0)?;
    ui.dispatch_pointer(view, Down(inside, Primary))?;
    ui.dispatch_pointer(view, Move(outside))?;
    ui.dispatch_pointer(view, Move(inside))?;
    ui.dispatch_pointer(view, Up(inside, Primary))?;
    assert!(!*ui.context().read(visible)?);
    ui.context().set(released, false)?;
    ui.dispatch_pointer(view, Down(inside, Primary))?;
    ui.dispatch_pointer(view, Up(sample(2, 1.0, 1.0), Primary))?;
    assert!(!*ui.context().read(released)?);
    ui.dispatch_pointer(view, Up(inside, Primary))?;
    assert!(*ui.context().read(visible)?);
    assert_eq!(ui.children(view, root)?.len(), 1);
    ui.flush()?;
    assert_eq!(ui.children(view, root)?.len(), 2);
    Ok(())
}

#[test]
fn captured_content_coordinates_follow_the_presented_paint_box() -> Result<()> {
    use solor::{Transition, TransitionProperty};
    use std::time::Duration;
    let mut ui = Ui::new();
    let left = ui.context().signal(px(2.5));
    let last_move = Rc::new(Cell::new(None));
    let view = ui.mount(component(|_| {
        let last_move = last_move.clone();
        div().p(px(3.0)).pl(px(3.00001)).child(
            div()
                .w(px(20.0))
                .h(px(12.0))
                .pl(left)
                .transition(
                    TransitionProperty::Padding,
                    Transition::new(Duration::from_millis(100)),
                )
                .pr(px(3.0))
                .pt(px(1.25))
                .pb(px(2.75))
                .paint(|cx| {
                    cx.fill(cx.size, solor::rgb(0));
                    Ok(())
                })
                .on_pointer_down(|_, cx| {
                    cx.capture_pointer();
                    Ok(())
                })
                .on_pointer_move(move |event, _| {
                    last_move.set(Some(*event));
                    Ok(())
                }),
        )
    }))?;
    let viewport = Size {
        width: px(40.0),
        height: px(40.0),
    };
    let record = |ui: &mut Ui| -> Result<_> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        let [solor::Draw::Fill { origin, size, .. }] = frame.draws() else {
            panic!("expected the painted content box");
        };
        let painted = (*origin, *size);
        Ok((frame.into_pointer_frame(), painted))
    };
    let (first, mut presented) = record(&mut ui)?;
    ui.accept_pointer_frame(first)?;
    // Press inside the padding, then drag beyond the border box.
    ui.dispatch_pointer(view, Down(sample(1, 3.5, 3.5), Primary))?;
    let outside = sample(1, 1024.0, 1.0);
    let check = |ui: &mut Ui, (origin, size): (Origin, Size)| -> Result<()> {
        ui.dispatch_pointer(view, Move(outside))?;
        let event = last_move.take().expect("captured move");
        assert_eq!(event.content_size(), size);
        assert_eq!(
            event.content_position(),
            Origin {
                x: outside.position.x - origin.x,
                y: outside.position.y - origin.y,
            }
        );
        assert_eq!(
            event.local_position(),
            Origin {
                x: outside.position.x - px(3.00001),
                y: px(-2.0)
            }
        );
        assert_eq!(
            event.bounds(),
            solor::platform::SurfaceRect::new(px(3.00001), px(3.0), px(20.0), px(12.0))
        );
        Ok(())
    };
    assert_eq!(presented.1.width, px(14.5));
    ui.context().set(left, px(18.0))?;
    for (ms, expected_width) in [(0, 14.5), (50, 6.75), (100, 0.0)] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        let (next, painted) = record(&mut ui)?;
        assert_eq!(painted.1.width, px(expected_width));
        check(&mut ui, presented)?;
        ui.accept_pointer_frame(next)?;
        check(&mut ui, painted)?;
        presented = painted;
    }
    Ok(())
}

#[test]
fn capture_uses_accepted_bounds_and_ends_on_release_error_or_cancel() -> Result<()> {
    let mut ui = Ui::new();
    let owner = ui.context().signal(None);
    let value = ui.context().signal(0.0);
    let canceled = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div().p(px(5.0)).child(
            div()
                .w_full()
                .h(px(10.0))
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() && cx.read(owner)?.is_none() {
                        cx.capture_pointer();
                        cx.set(owner, Some(event.pointer_id()))?;
                    }
                    Ok(())
                })
                .on_pointer_move(move |event, cx| {
                    if *cx.read(owner)? == Some(event.pointer_id()) {
                        cx.set(
                            value,
                            event.local_position().x.get() / event.bounds().size.width.get(),
                        )?;
                    }
                    Ok(())
                })
                .on_pointer_up(move |event, cx| {
                    if event.is_primary_action() {
                        cx.set(owner, None)?;
                        anyhow::bail!("release failed");
                    }
                    Ok(())
                })
                .on_pointer_cancel(move |_, cx| {
                    cx.set(owner, None)?;
                    cx.update(canceled, |v| *v += 1)
                })
                .on_click(|_| panic!("captured press activated")),
        )
    }))?;
    accept(&mut ui, view, 50.0)?;
    let original = ui.prepare_pointer_frame(view)?;
    let inside = sample(1, 10.0, 8.0);
    let outside = sample(1, 65.0, 25.0);
    ui.dispatch_pointer(view, Down(inside, Primary))?;
    ui.dispatch_pointer(view, Leave(PointerId(1)))?;
    ui.dispatch_pointer(view, Move(outside))?;
    assert_eq!(*ui.context().read(value)?, 1.5);
    ui.dispatch_pointer(view, Down(sample(2, 10.0, 8.0), Primary))?;
    ui.dispatch_pointer(view, Move(sample(2, 25.0, 8.0)))?;
    assert_eq!(*ui.context().read(value)?, 1.5);
    ui.layout(
        view,
        Size {
            width: px(90.0),
            height: px(40.0),
        },
    )?;
    let resized = ui.prepare_pointer_frame(view)?;
    ui.dispatch_pointer(view, Move(outside))?;
    assert_eq!(*ui.context().read(value)?, 1.5);
    ui.accept_pointer_frame(resized)?;
    ui.dispatch_pointer(view, Move(outside))?;
    assert_eq!(*ui.context().read(value)?, 0.75);
    // A delayed submission may present the old geometry after the resize.
    ui.accept_pointer_frame(original)?;
    ui.dispatch_pointer(view, Move(outside))?;
    assert_eq!(*ui.context().read(value)?, 1.5);
    let current = ui.record_frame(view)?.into_pointer_frame();
    ui.accept_pointer_frame(current)?;
    ui.dispatch_pointer(view, Move(outside))?;
    assert_eq!(*ui.context().read(value)?, 0.75);
    ui.dispatch_pointer(view, Down(outside, Secondary))?;
    ui.dispatch_pointer(view, Up(outside, Secondary))?;
    assert!(ui.dispatch_pointer(view, Up(outside, Primary)).is_err());
    ui.dispatch_pointer(view, Cancel(PointerId(1)))?;
    assert_eq!(*ui.context().read(canceled)?, 0);
    ui.dispatch_pointer(view, Down(inside, Primary))?;
    ui.dispatch_pointer(view, Cancel(PointerId(1)))?;
    ui.dispatch_pointer(view, Cancel(PointerId(1)))?;
    assert_eq!(*ui.context().read(canceled)?, 1);
    Ok(())
}

#[test]
fn retired_press_and_stale_frontmost_hit_never_retarget() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let behind = ui.context().signal(0);
    let downs = Rc::new(Cell::new(0));
    let ups = Rc::new(Cell::new(0));
    let view = ui.mount(component(|_| {
        let downs = downs.clone();
        let ups = ups.clone();
        div()
            .child(
                div()
                    .size(px(20.0))
                    .on_click(move |cx| cx.update(behind, |v| *v += 1)),
            )
            .child_when(open, move || {
                let downs = downs.clone();
                let ups = ups.clone();
                div()
                    .size(px(20.0))
                    .mt(px(-20.0))
                    .on_pointer_down(move |_, cx| {
                        cx.capture_pointer();
                        downs.set(downs.get() + 1);
                        Ok(())
                    })
                    .on_pointer_up(move |_, _| {
                        ups.set(ups.get() + 1);
                        Ok(())
                    })
            })
    }))?;
    accept(&mut ui, view, 50.0)?;
    let p = sample(1, 1.0, 1.0);
    ui.dispatch_pointer(view, Down(p, Primary))?;
    assert_eq!(downs.get(), 1);
    ui.context().set(open, false)?;
    ui.flush()?;
    assert!(ui.prepare_pointer_frame(view).is_err());
    ui.layout(
        view,
        Size {
            width: px(50.0),
            height: px(40.0),
        },
    )?;
    // Simulate a failed host submission by discarding its input geometry.
    drop(ui.prepare_pointer_frame(view)?);
    ui.dispatch_pointer(view, Up(p, Primary))?;
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.dispatch_pointer(view, Up(p, Primary))?;
    assert_eq!(*ui.context().read(behind)?, 0);
    let uncovered = ui.record_frame(view)?.into_pointer_frame();
    ui.accept_pointer_frame(uncovered)?;
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.dispatch_pointer(view, Up(p, Primary))?;
    assert_eq!(*ui.context().read(behind)?, 1);
    ui.context().set(open, true)?;
    accept(&mut ui, view, 50.0)?;
    ui.dispatch_pointer(view, Up(p, Primary))?;
    assert_eq!(ups.get(), 0);
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.dispatch_pointer(view, Up(p, Primary))?;
    assert_eq!((downs.get(), ups.get()), (2, 1));
    Ok(())
}

#[test]
fn deactivation_cancels_all_contacts_even_on_error_and_is_scoped_to_one_view() -> Result<()> {
    let mut ui = Ui::new();
    let cancels = ui.context().signal(0);
    let releases = ui.context().signal(0);
    let mount = || {
        component(move |_| {
            div()
                .on_pointer_down(|_, cx| {
                    cx.capture_pointer();
                    Ok(())
                })
                .on_pointer_up(move |_, cx| cx.update(releases, |v| *v += 1))
                .on_pointer_cancel(move |id, cx| {
                    cx.update(cancels, |v| *v += 1)?;
                    anyhow::ensure!(id != PointerId(2), "cancel failed");
                    Ok(())
                })
        })
    };
    let a = ui.mount(mount())?;
    let b = ui.mount(mount())?;
    for view in [a, b] {
        accept(&mut ui, view, 50.0)?;
        ui.dispatch_pointer(view, Down(sample(1, 5.0, 5.0), Primary))?;
    }
    ui.dispatch_pointer(a, Down(sample(2, 5.0, 5.0), Primary))?;
    ui.dispatch_pointer(a, Down(sample(2, 5.0, 5.0), Secondary))?;
    assert!(ui.cancel_pointers(a).is_err());
    ui.cancel_pointers(a)?;
    assert_eq!(*ui.context().read(cancels)?, 2);
    for id in [1, 2] {
        ui.dispatch_pointer(a, Up(sample(id, 5.0, 5.0), Primary))?;
    }
    ui.dispatch_pointer(b, Up(sample(1, 60.0, 5.0), Primary))?;
    assert_eq!(*ui.context().read(releases)?, 1);
    Ok(())
}

#[test]
fn relative_subtree_draws_and_clicks_follow_the_accepted_frame_across_resize() -> Result<()> {
    use solor::{Draw, Rgba, percent};

    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div().child(
            div()
                .relative()
                .left(percent(25.0))
                .size(px(20.0))
                .p(px(2.0))
                .child(div().size(px(6.0)).bg(Rgba::new(20, 90, 200, 255)))
                .on_click(move |cx| cx.update(clicks, |count| *count += 1)),
        )
    }))?;
    let record = |ui: &mut Ui, width, expected_x| -> Result<_> {
        ui.layout(
            view,
            Size {
                width: px(width),
                height: px(40.0),
            },
        )?;
        let frame = ui.record_frame(view)?;
        let [Draw::Fill { origin, .. }] = frame.draws() else {
            panic!("expected one fill")
        };
        assert_eq!(
            *origin,
            Origin {
                x: px(expected_x),
                y: px(2.0)
            }
        );
        Ok(frame.into_pointer_frame())
    };
    let click = |ui: &mut Ui, x| -> Result<()> {
        let p = sample(1, x, 3.0);
        ui.dispatch_pointer(view, Down(p, Primary))?;
        ui.dispatch_pointer(view, Up(p, Primary))?;
        Ok(())
    };
    let first = record(&mut ui, 40.0, 12.0)?;
    ui.accept_pointer_frame(first)?;
    let next = record(&mut ui, 160.0, 42.0)?;
    click(&mut ui, 3.0)?;
    click(&mut ui, 43.0)?;
    assert_eq!(*ui.context().read(clicks)?, 0);
    click(&mut ui, 13.0)?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    ui.accept_pointer_frame(next)?;
    click(&mut ui, 13.0)?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    click(&mut ui, 43.0)?;
    assert_eq!(*ui.context().read(clicks)?, 2);
    Ok(())
}

#[test]
fn hiding_a_captured_target_takes_effect_when_the_frame_is_accepted() -> Result<()> {
    let mut ui = Ui::new();
    let show = ui.context().signal(true);
    let released = ui.context().signal(0);
    let canceled = ui.context().signal(0);
    let clicks = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div()
            .child(
                div()
                    .size(px(20.0))
                    .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
            )
            .child(
                div()
                    .visible_when(show)
                    .mt(px(-20.0))
                    .size(px(20.0))
                    .on_pointer_down(|_, cx| {
                        cx.capture_pointer();
                        Ok(())
                    })
                    .on_pointer_up(move |_, cx| cx.update(released, |n| *n += 1))
                    .on_pointer_cancel(move |_, cx| cx.update(canceled, |n| *n += 1)),
            )
    }))?;
    accept(&mut ui, view, 40.0)?;
    let p = sample(1, 5.0, 5.0);
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.context().set(show, false)?;
    ui.flush()?;
    let hidden = ui.record_frame(view)?.into_pointer_frame();
    assert_eq!(*ui.context().read(canceled)?, 0);
    ui.dispatch_pointer(view, Up(p, Primary))?;
    assert_eq!(*ui.context().read(released)?, 1);
    assert_eq!(*ui.context().read(clicks)?, 0);

    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.accept_pointer_frame(hidden)?;
    assert_eq!(*ui.context().read(canceled)?, 1);
    ui.dispatch_pointer(view, Up(p, Primary))?;
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.dispatch_pointer(view, Up(p, Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    Ok(())
}

#[test]
fn scroll_uses_its_nearest_listener_and_preserves_press_and_capture() -> Result<()> {
    use solor::pointer::{PointerInput::Scroll, ScrollDelta};
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let received = ui.context().signal(Vec::new());
    let view = ui.mount(component(|_| {
        div()
            .p(px(4.0))
            .items_stretch()
            .on_click(move |cx| cx.update(clicks, |n| *n += 1))
            .on_scroll(move |event, cx| {
                cx.update(received, |log| {
                    log.push((0, event.pointer.local_position(), event.delta))
                })
            })
            .child(div().h(px(10.0)).on_pointer_down(|_, cx| {
                cx.capture_pointer();
                Ok(())
            }))
            .child(div().h(px(10.0)).on_scroll(move |event, cx| {
                cx.update(received, |log| {
                    log.push((1, event.pointer.local_position(), event.delta))
                })
            }))
    }))?;
    let a = sample(1, 7.0, 9.0);
    let b = sample(1, 7.0, 17.5);
    let delta = ScrollDelta {
        x: px(-1.25),
        y: px(2.5),
    };
    ui.dispatch_pointer(view, Scroll(b, delta))?;
    accept(&mut ui, view, 80.0)?;
    ui.dispatch_pointer(view, Down(a, Primary))?;
    ui.dispatch_pointer(view, Scroll(a, delta))?;
    ui.dispatch_pointer(view, Scroll(b, delta))?;
    ui.dispatch_pointer(view, Up(b, Primary))?;
    ui.dispatch_pointer(view, Down(b, Primary))?;
    ui.dispatch_pointer(view, Scroll(b, ScrollDelta::default()))?;
    ui.dispatch_pointer(view, Up(b, Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert_eq!(
        ui.context().read(received)?.as_slice(),
        &[
            (0, a.position, delta),
            (
                1,
                Origin {
                    x: px(3.0),
                    y: px(3.5)
                },
                delta
            ),
        ]
    );
    assert!(
        ui.dispatch_pointer(
            view,
            Scroll(
                a,
                ScrollDelta {
                    x: px(f32::INFINITY),
                    ..delta
                }
            )
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn nested_scroll_handoff_uses_each_listeners_accepted_coordinates() -> Result<()> {
    use solor::pointer::{PointerInput::Scroll, ScrollContext, ScrollDelta, ScrollEvent};
    use std::cell::RefCell;

    let mut ui = Ui::new();
    let padding = ui.context().signal(px(2.0));
    let log = Rc::new(RefCell::new(Vec::new()));
    let listen = |name| {
        let log = log.clone();
        move |event: &ScrollEvent, cx: &mut ScrollContext<'_>| {
            log.borrow_mut()
                .push((name, event.pointer.local_position().x, event.delta));
            if event.delta.y > px(0.0) || (name == "inner" && event.delta.y == px(0.0)) {
                cx.propagate();
            }
            anyhow::ensure!(
                name != "middle" || event.delta.x != px(5.0),
                "scroll failure"
            );
            Ok(())
        }
    };
    let view = ui.mount(component(|_| {
        div()
            .p(padding)
            .items_stretch()
            .on_scroll(listen("outer"))
            .child(
                div()
                    .p(px(3.0))
                    .items_stretch()
                    .on_scroll(listen("middle"))
                    .child(div().h(px(12.0)).on_scroll(listen("inner"))),
            )
    }))?;
    accept(&mut ui, view, 80.0)?;
    let mouse = sample(1, 10.5, 10.5);
    let both = ScrollDelta {
        x: px(-1.25),
        y: px(2.5),
    };
    let horizontal = ScrollDelta { y: px(0.0), ..both };
    let up = ScrollDelta {
        y: px(-1.0),
        ..both
    };

    ui.context().set(padding, px(4.0))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(80.0),
            height: px(40.0),
        },
    )?;
    let pending = ui.prepare_pointer_frame(view)?;
    ui.dispatch_pointer(view, Scroll(mouse, both))?;
    assert_eq!(
        log.take(),
        [
            ("inner", px(5.5), both),
            ("middle", px(8.5), both),
            ("outer", px(10.5), both)
        ]
    );

    ui.accept_pointer_frame(pending)?;
    ui.dispatch_pointer(view, Scroll(mouse, horizontal))?;
    assert_eq!(
        log.take(),
        [
            ("inner", px(3.5), horizontal),
            ("middle", px(6.5), horizontal)
        ]
    );
    ui.dispatch_pointer(view, Scroll(mouse, up))?;
    assert_eq!(log.take(), [("inner", px(3.5), up)]);
    let rejected = ScrollDelta { x: px(5.0), ..both };
    assert!(ui.dispatch_pointer(view, Scroll(mouse, rejected)).is_err());
    assert_eq!(
        log.take(),
        [("inner", px(3.5), rejected), ("middle", px(6.5), rejected)]
    );
    Ok(())
}

#[test]
fn each_scroll_listener_can_forward_only_its_available_distance() -> Result<()> {
    use solor::pointer::{PointerInput::Scroll, ScrollDelta};

    let mut ui = Ui::new();
    let request = ui.context().signal(None::<ScrollDelta>);
    let delivered = ui.context().signal(Vec::new());
    let view = ui.mount(component(|_| {
        div()
            .items_stretch()
            .on_scroll(move |event, cx| cx.update(delivered, |log| log.push(event.delta)))
            .child(
                div()
                    .items_stretch()
                    .on_scroll(move |_, cx| {
                        if let Some(part) = *cx.read(request)? {
                            cx.propagate_remaining(part)?;
                        } else {
                            cx.propagate();
                        }
                        Ok(())
                    })
                    .child(div().h(px(16.0)).on_scroll(|event, cx| {
                        cx.propagate_remaining(ScrollDelta {
                            x: px(0.0),
                            y: event.delta.y / 2.0,
                        })
                    })),
            )
    }))?;
    accept(&mut ui, view, 80.0)?;
    let delta = |x, y| ScrollDelta { x: px(x), y: px(y) };
    let input = Scroll(sample(1, 4.0, 4.0), delta(1.5, -8.5));
    for invalid in [
        delta(0.0, -8.5),
        delta(0.0, 1.0),
        delta(0.5, 0.0),
        delta(0.0, f32::NAN),
        delta(0.0, f32::NEG_INFINITY),
    ] {
        ui.context().set(request, Some(invalid))?;
        assert!(ui.dispatch_pointer(view, input).is_err());
    }
    for part in [Some(ScrollDelta::default()), None, Some(delta(0.0, -1.25))] {
        ui.context().set(request, part)?;
        ui.dispatch_pointer(view, input)?;
    }
    assert_eq!(
        ui.context().read(delivered)?.as_slice(),
        &[delta(0.0, -4.25), delta(0.0, -1.25)]
    );
    Ok(())
}

#[test]
fn scroll_respects_clipping_and_keeps_a_retired_leaf_from_exposing_its_parent() -> Result<()> {
    use solor::pointer::{PointerInput::Scroll, ScrollDelta};
    let mut ui = Ui::new();
    let enabled = ui.context().signal(true);
    let parent = ui.context().signal(0);
    let child = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div()
            .on_scroll(move |_, cx| cx.update(parent, |n| *n += 1))
            .child(
                div()
                    .size(px(15.0))
                    .overflow_hidden()
                    .child_when(enabled, move || {
                        div()
                            .w(px(40.0))
                            .h(px(10.0))
                            .on_scroll(move |_, cx| cx.update(child, |n| *n += 1))
                    }),
            )
    }))?;
    let scroll = |x| {
        Scroll(
            sample(1, x, 2.0),
            ScrollDelta {
                x: px(0.0),
                y: px(2.0),
            },
        )
    };
    accept(&mut ui, view, 64.0)?;
    ui.dispatch_pointer(view, scroll(2.0))?;
    ui.dispatch_pointer(view, scroll(20.0))?;
    ui.context().set(enabled, false)?;
    ui.flush()?;
    ui.dispatch_pointer(view, scroll(2.0))?;
    assert_eq!(*ui.context().read(child)?, 1);
    assert_eq!(*ui.context().read(parent)?, 1);
    accept(&mut ui, view, 64.0)?;
    ui.dispatch_pointer(view, scroll(2.0))?;
    assert_eq!(*ui.context().read(parent)?, 2);
    Ok(())
}

#[test]
fn resize_grip_delegates_to_children_and_respects_pointer_capture() -> Result<()> {
    use solor::{ResizeEdge, WindowControl};

    let mut ui = Ui::new();
    let activated = ui.context().signal(false);
    let capture = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .window_resize_region(ResizeEdge::BottomRight)
            .on_pointer_down(move |_, cx| {
                if *cx.read(capture)? {
                    cx.capture_pointer();
                }
                Ok(())
            })
            .child(
                div()
                    .size(px(10.0))
                    .on_click(move |cx| cx.set(activated, true)),
            )
    }))?;
    accept(&mut ui, view, 80.0)?;
    let grip = sample(1, 40.0, 20.0);
    let button = sample(1, 5.0, 5.0);

    for input in [
        Down(button, Primary),
        Up(button, Primary),
        Down(grip, Secondary),
        Up(grip, Secondary),
    ] {
        assert_eq!(ui.dispatch_pointer(view, input)?, None);
    }
    assert!(*ui.context().read(activated)?);
    assert_eq!(
        ui.dispatch_pointer(view, Down(grip, Primary))?,
        Some(WindowControl::Resize(ResizeEdge::BottomRight))
    );
    assert_eq!(ui.dispatch_pointer(view, Up(grip, Primary))?, None);
    ui.context().set(capture, true)?;
    for input in [Down(grip, Primary), Move(button), Up(button, Primary)] {
        assert_eq!(ui.dispatch_pointer(view, input)?, None);
    }
    Ok(())
}

#[test]
fn hover_without_a_tooltip_tracks_mouse_presence_across_accepted_frames() -> Result<()> {
    use std::cell::RefCell;

    let mut ui = Ui::new();
    let show = ui.context().signal(true);
    let log = Rc::new(RefCell::new(Vec::new()));
    let listen = |name| {
        let log = log.clone();
        move |inside, _: &mut solor::Context<'_>| {
            log.borrow_mut().push((name, inside));
            Ok(())
        }
    };
    let view = ui.mount(component(|_| {
        div().on_hover(listen("outer")).child(
            div()
                .size(px(20.0))
                .visible_when(show)
                .on_hover(listen("inner")),
        )
    }))?;
    let one = sample(1, 5.0, 5.0);
    let two = sample(2, 6.0, 6.0);
    ui.dispatch_pointer(view, Move(one))?;
    assert!(log.borrow().is_empty());
    accept(&mut ui, view, 80.0)?;
    assert_eq!(log.take(), [("outer", true), ("inner", true)]);
    ui.dispatch_pointer(view, Move(two))?;
    ui.dispatch_pointer(view, Leave(one.id))?;
    ui.dispatch_pointer(view, Move(two))?;
    assert!(log.borrow().is_empty());
    assert!(ui.next_redraw(view).is_none());
    ui.context().set(show, false)?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(80.0),
            height: px(40.0),
        },
    )?;
    let prepared = ui.prepare_pointer_frame(view)?;
    assert!(log.borrow().is_empty());
    ui.accept_pointer_frame(prepared)?;
    assert_eq!(log.take(), [("inner", false)]);
    ui.cancel_pointers(view)?;
    assert_eq!(log.take(), [("outer", false)]);
    ui.dispatch_pointer(
        view,
        Move(PointerSample {
            kind: PointerKind::Touch,
            ..one
        }),
    )?;
    assert!(log.borrow().is_empty());
    Ok(())
}

#[test]
fn hover_position_follows_accepted_padding_and_the_remaining_mouse() -> Result<()> {
    use std::cell::RefCell;

    let mut ui = Ui::new();
    let padding = ui.context().signal(px(2.0));
    let positions = Rc::new(RefCell::new(Vec::new()));
    let moves = Rc::new(Cell::new(0));
    let view = ui.mount(component(|_| {
        let positions = positions.clone();
        let moves = moves.clone();
        div()
            .p(padding)
            .on_hover_position(move |hover, _| {
                positions
                    .borrow_mut()
                    .push(hover.map(|h| (h.position.x, h.size.width)));
                Ok(())
            })
            .child(div().size(px(30.0)).on_pointer_move(move |_, _| {
                moves.set(moves.get() + 1);
                Ok(())
            }))
    }))?;
    let first = sample(7, 12.0, 12.0);
    let second = sample(3, 22.0, 12.0);
    ui.dispatch_pointer(view, Move(first))?;
    accept(&mut ui, view, 80.0)?;
    assert_eq!(positions.take(), [Some((px(10.0), px(76.0)))]);
    ui.dispatch_pointer(view, Move(second))?;
    assert_eq!(positions.take(), [Some((px(20.0), px(76.0)))]);
    ui.context().set(padding, px(5.0))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(80.0),
            height: px(40.0),
        },
    )?;
    let changed = ui.prepare_pointer_frame(view)?;
    assert!(positions.borrow().is_empty());
    ui.accept_pointer_frame(changed)?;
    assert_eq!(positions.take(), [Some((px(17.0), px(70.0)))]);
    accept(&mut ui, view, 80.0)?;
    ui.dispatch_pointer(view, Move(second))?;
    assert!(positions.borrow().is_empty());
    assert_eq!(moves.get(), 2);
    ui.dispatch_pointer(view, Leave(second.id))?;
    assert_eq!(positions.take(), [Some((px(7.0), px(70.0)))]);
    ui.cancel_pointers(view)?;
    assert_eq!(positions.take(), [None]);
    Ok(())
}

#[test]
fn cursors_follow_the_accepted_branch_for_each_mouse_without_listeners() -> Result<()> {
    use solor::style::{Cursor, PointerEvents};

    let mut ui = Ui::new();
    let tool = ui.context().signal(Cursor::ZoomIn);
    let show = ui.context().signal(true);
    let view = ui.mount(component(|_| {
        div().cursor_pointer().child(
            div()
                .size(px(30.0))
                .cursor(tool)
                .visible_when(show)
                .child(div().size(px(10.0)).cursor(Cursor::None))
                .child(
                    div()
                        .size(px(10.0))
                        .cursor(Cursor::Grab)
                        .pointer_events(PointerEvents::None),
                ),
        )
    }))?;
    let a = sample(1, 4.0, 4.0);
    let b = sample(2, 4.0, 15.0);
    ui.dispatch_pointer(view, Move(a))?;
    assert_eq!(ui.pointer_cursor(view, a.id), Cursor::Default);
    accept(&mut ui, view, 80.0)?;
    ui.dispatch_pointer(view, Move(b))?;
    assert_eq!(ui.pointer_cursor(view, a.id), Cursor::None);
    assert_eq!(ui.pointer_cursor(view, b.id), Cursor::ZoomIn);
    assert!(ui.next_redraw(view).is_none());

    ui.context().set(tool, Cursor::ZoomOut)?;
    accept(&mut ui, view, 80.0)?;
    assert_eq!(ui.pointer_cursor(view, b.id), Cursor::ZoomOut);
    assert_eq!(ui.pointer_cursor(view, a.id), Cursor::None);

    ui.context().set(show, false)?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(80.0),
            height: px(40.0),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    assert_eq!(ui.pointer_cursor(view, b.id), Cursor::ZoomOut);
    ui.accept_pointer_frame(frame)?;
    assert_eq!(ui.pointer_cursor(view, b.id), Cursor::Pointer);
    ui.dispatch_pointer(view, Leave(b.id))?;
    assert_eq!(ui.pointer_cursor(view, b.id), Cursor::Default);
    assert_eq!(ui.pointer_cursor(view, a.id), Cursor::Pointer);
    Ok(())
}

#[test]
fn resize_cursor_tracks_the_effective_control_and_respects_an_explicit_style() -> Result<()> {
    use solor::{ResizeEdge, style::Cursor};
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div()
            .window_resize_region(ResizeEdge::TopLeft)
            .child(div().size(px(10.0)).on_click(|_| Ok(())))
            .child(div().size(px(10.0)).cursor(Cursor::Crosshair))
    }))?;
    accept(&mut ui, view, 80.0)?;
    for (x, y, cursor) in [
        (50.0, 5.0, Cursor::Resize(ResizeEdge::TopLeft)),
        (4.0, 5.0, Cursor::Default),
        (4.0, 15.0, Cursor::Crosshair),
    ] {
        let mouse = sample(1, x, y);
        ui.dispatch_pointer(view, Move(mouse))?;
        assert_eq!(ui.pointer_cursor(view, mouse.id), cursor);
    }
    Ok(())
}

#[test]
fn fixed_window_keeps_element_cursor_styles_and_click_handlers() -> Result<()> {
    use solor::{ResizeEdge, WindowControl, style::Cursor};
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let view = ui.mount(component(move |_| {
        div().window_resize_region(ResizeEdge::Left).child(
            div()
                .size(px(10.0))
                .window_maximize_button()
                .cursor(Cursor::Resize(ResizeEdge::Right))
                .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
        )
    }))?;
    accept(&mut ui, view, 80.0)?;
    let border = sample(1, 50.0, 5.0);
    let button = sample(2, 5.0, 5.0);
    ui.dispatch_pointer(view, Move(border))?;
    ui.dispatch_pointer(view, Move(button))?;
    ui.set_window_resizable(view, false)?;
    assert_eq!(ui.pointer_cursor(view, border.id), Cursor::Default);
    assert_eq!(
        ui.pointer_cursor(view, button.id),
        Cursor::Resize(ResizeEdge::Right)
    );
    assert_eq!(ui.dispatch_pointer(view, Down(border, Primary))?, None);
    ui.dispatch_pointer(view, Up(border, Primary))?;
    ui.dispatch_pointer(view, Down(button, Primary))?;
    assert_eq!(ui.dispatch_pointer(view, Up(button, Primary))?, None);
    assert_eq!(*ui.context().read(clicks)?, 1);
    ui.set_window_resizable(view, true)?;
    assert_eq!(
        ui.pointer_cursor(view, border.id),
        Cursor::Resize(ResizeEdge::Left)
    );
    assert_eq!(
        ui.dispatch_pointer(view, Down(border, Primary))?,
        Some(WindowControl::Resize(ResizeEdge::Left))
    );
    Ok(())
}

#[test]
fn captured_pointer_keeps_owner_cursor_while_dragging_over_other_elements() -> Result<()> {
    use solor::style::Cursor;

    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div()
            .flex()
            .flex_row()
            .child(
                div()
                    .size(px(10.0))
                    .cursor(Cursor::EwResize)
                    .on_pointer_down(|event, cx| {
                        if event.is_primary_action() {
                            cx.capture_pointer();
                        }
                        Ok(())
                    }),
            )
            .child(div().size(px(10.0)).cursor(Cursor::Text))
    }))?;
    accept(&mut ui, view, 80.0)?;

    let over_a = sample(1, 5.0, 5.0);
    let over_b = sample(1, 15.0, 5.0);
    let over_empty = sample(1, 50.0, 5.0);

    ui.dispatch_pointer(view, Move(over_a))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::EwResize);

    ui.dispatch_pointer(view, Down(over_a, Primary))?;
    ui.dispatch_pointer(view, Move(over_b))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::EwResize);

    ui.dispatch_pointer(view, Move(over_empty))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::EwResize);

    ui.dispatch_pointer(view, Move(over_b))?;
    ui.dispatch_pointer(view, Up(over_b, Primary))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::Text);

    // Cancel also releases capture and restores the underlying hover cursor.
    ui.dispatch_pointer(view, Down(over_a, Primary))?;
    ui.dispatch_pointer(view, Move(over_empty))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::EwResize);
    ui.dispatch_pointer(view, Cancel(PointerId(1)))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::Default);
    Ok(())
}

#[test]
fn scroll_listener_shares_the_viewport_and_only_excess_reaches_the_parent() -> Result<()> {
    use solor::pointer::{PointerInput::Scroll, ScrollDelta};
    let mut ui = Ui::new();
    let received = ui.context().signal(px(0.));
    let excess = ui.context().signal(px(0.));
    let handle = solor::ScrollHandle::new();
    let tracked = handle.clone();
    let view = ui.mount(component(move |_| {
        div()
            .on_scroll(move |e, cx| cx.set(excess, e.delta.y))
            .child(
                div()
                    .size(px(40.))
                    .overflow_y_scroll()
                    .track_scroll(&tracked)
                    .on_scroll(move |e, cx| {
                        cx.set(received, e.delta.y)?;
                        if e.delta.y < px(0.) {
                            cx.propagate_remaining(ScrollDelta {
                                y: e.delta.y * 0.5,
                                ..e.delta
                            })?;
                        }
                        Ok(())
                    })
                    .child(div().h(px(100.)).flex_shrink(0.)),
            )
    }))?;
    for (input, offset, remainder) in [(25., 25., 0.), (-10., 20., 0.), (48., 60., 8.)] {
        accept(&mut ui, view, 60.)?;
        ui.dispatch_pointer(
            view,
            Scroll(
                sample(1, 5., 5.),
                ScrollDelta {
                    x: px(0.),
                    y: px(input),
                },
            ),
        )?;
        assert_eq!(*ui.context().read(received)?, px(input));
        assert_eq!(handle.metrics().unwrap().offset.y, px(offset));
        assert_eq!(*ui.context().read(excess)?, px(remainder));
    }
    Ok(())
}

#[test]
fn dominant_wheel_axis_uses_each_event_and_chains_at_the_viewport_edge() -> Result<()> {
    use solor::pointer::{PointerInput::Scroll, ScrollDelta};
    let mut ui = Ui::new();
    let dominant = ui.context().signal(false);
    let parent = Rc::new(Cell::new(ScrollDelta::default()));
    let received = parent.clone();
    let view = ui.mount(component(move |_| {
        div()
            .on_scroll(move |event, _| {
                received.set(event.delta);
                Ok(())
            })
            .child(
                div()
                    .size(px(40.0))
                    .overflow_scroll()
                    .dominant_scroll_axis(dominant)
                    .child(div().min_w(px(60.0)).h(px(80.0))),
            )
    }))?;
    accept(&mut ui, view, 60.0)?;
    let pane = ui.children(view, ui.root(view)?)?.next().unwrap();
    let delta = |x, y| ScrollDelta { x: px(x), y: px(y) };
    let wheel = |ui: &mut Ui, x, y| -> Result<(ScrollDelta, ScrollDelta)> {
        ui.dispatch_pointer(view, Scroll(sample(1, 4.0, 4.0), delta(x, y)))?;
        let offset = ui.scroll_metrics(view, pane).unwrap().offset;
        Ok((
            ScrollDelta {
                x: offset.x,
                y: offset.y,
            },
            parent.take(),
        ))
    };
    ui.context().set(dominant, true)?;
    ui.flush()?;
    assert_eq!(
        wheel(&mut ui, 2.0, 3.0)?,
        (delta(2.0, 3.0), delta(0.0, 0.0))
    );
    accept(&mut ui, view, 60.0)?;
    for (input, offset, remainder) in [
        ((8.5, 1.0), (10.5, 3.0), (0.0, 0.0)),
        ((-2.5, 2.5), (10.5, 5.5), (0.0, 0.0)),
        ((-0.5, -4.0), (10.5, 1.5), (0.0, 0.0)),
        ((14.0, 3.0), (20.0, 1.5), (4.5, 0.0)),
        ((5.0, 2.0), (20.0, 1.5), (5.0, 2.0)),
    ] {
        assert_eq!(
            wheel(&mut ui, input.0, input.1)?,
            (delta(offset.0, offset.1), delta(remainder.0, remainder.1))
        );
    }
    Ok(())
}

#[test]
fn horizontal_strip_returns_unused_wheel_distance_on_the_input_axis() -> Result<()> {
    use solor::pointer::{PointerInput::Scroll, ScrollDelta};

    let mut ui = Ui::new();
    let remap = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .overflow_y_scroll()
            .child(
                div()
                    .size(px(40.0))
                    .overflow_x_scroll()
                    .vertical_wheel_as_horizontal(remap)
                    .child(div().min_w(px(60.0)).h(px(40.0))),
            )
            .child(div().h(px(80.0)))
    }))?;
    accept(&mut ui, view, 60.0)?;
    let page = ui.root(view)?;
    let strip = ui.children(view, page)?.next().unwrap();
    let wheel = |ui: &mut Ui, x, y| -> Result<()> {
        ui.dispatch_pointer(
            view,
            Scroll(sample(1, 4.0, 4.0), ScrollDelta { x: px(x), y: px(y) }),
        )?;
        Ok(())
    };
    let offsets = |ui: &Ui| {
        (
            ui.scroll_metrics(view, strip).unwrap().offset.x,
            ui.scroll_metrics(view, page).unwrap().offset.y,
        )
    };
    ui.context().set(remap, true)?;
    ui.flush()?;
    wheel(&mut ui, 0.0, 2.0)?;
    assert_eq!(offsets(&ui), (px(0.0), px(2.0)));
    accept(&mut ui, view, 60.0)?;
    wheel(&mut ui, 0.0, 28.5)?;
    assert_eq!(offsets(&ui), (px(20.0), px(10.5)));
    wheel(&mut ui, 0.0, -25.0)?;
    assert_eq!(offsets(&ui), (px(0.0), px(5.5)));
    wheel(&mut ui, 3.25, 4.0)?;
    assert_eq!(offsets(&ui), (px(3.25), px(9.5)));
    Ok(())
}

#[test]
fn container_seek_shares_wheel_offsets_and_switches_hits_on_submission() -> Result<()> {
    use solor::{
        Draw, ScrollMetrics,
        pointer::{PointerInput, ScrollDelta},
        rgb,
        style::Overflow,
    };

    let mut ui = Ui::new();
    let selected = ui.context().signal(None);
    let horizontal = ui.context().signal(Overflow::Scroll);
    let view = ui.mount(component(move |_| {
        div()
            .overflow_x(horizontal)
            .overflow_y_scroll()
            .children((0..3u32).map(|index| {
                div()
                    .min_w(px(100.0))
                    .min_h(px(30.0))
                    .bg(rgb(index + 1))
                    .on_click(move |cx| cx.set(selected, Some(index)))
            }))
    }))?;
    let root = ui.root(view)?;
    let origin = |x, y| Origin { x: px(x), y: px(y) };
    assert!(ui.scroll_metrics(view, root).is_none());
    assert!(ui.set_scroll_offset(view, root, origin(2.0, 1.0)).is_err());
    accept(&mut ui, view, 60.0)?;
    assert_eq!(
        ui.scroll_metrics(view, root),
        Some(ScrollMetrics {
            offset: Origin::default(),
            viewport: Size {
                width: px(60.0),
                height: px(40.0)
            },
            max_offset: Size {
                width: px(40.0),
                height: px(50.0)
            },
        })
    );
    let p = sample(1, 3.0, 2.0);
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            p,
            ScrollDelta {
                x: px(0.5),
                y: px(1.25),
            },
        ),
    )?;
    assert_eq!(
        ui.scroll_metrics(view, root).unwrap().offset,
        origin(0.5, 1.25)
    );
    assert!(ui.set_scroll_offset(view, root, origin(7.75, 31.25))?);
    let frame = ui.record_frame(view)?;
    assert!(frame.draws().iter().any(|d|matches!(d, Draw::Fill {origin: at,fill,..} if *fill == rgb(2).into() && *at == origin(-7.75,-1.25))));
    let click = |ui: &mut Ui| -> Result<()> {
        ui.dispatch_pointer(view, Down(p, Primary))?;
        ui.dispatch_pointer(view, Up(p, Primary))?;
        Ok(())
    };
    click(&mut ui)?;
    assert_eq!(*ui.context().read(selected)?, Some(0));
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    click(&mut ui)?;
    assert_eq!(*ui.context().read(selected)?, Some(1));
    assert!(!ui.set_scroll_offset(view, root, origin(7.75, 31.25))?);
    assert!(ui.next_redraw(view).is_none());
    assert!(ui.set_scroll_offset(view, root, origin(-100.0, 500.0))?);
    assert!(
        ui.set_scroll_offset(view, root, origin(0.0, f32::NAN))
            .is_err()
    );
    assert_eq!(
        ui.scroll_metrics(view, root).unwrap().offset,
        origin(0.0, 50.0)
    );
    ui.context().set(horizontal, Overflow::Hidden)?;
    accept(&mut ui, view, 60.0)?;
    assert!(!ui.set_scroll_offset(view, root, origin(12.0, 50.0))?);
    let child = ui.children(view, root)?.next().unwrap();
    assert!(ui.scroll_metrics(view, child).is_none());
    ui.unmount(view)?;
    assert!(ui.scroll_metrics(view, root).is_none());
    Ok(())
}

#[test]
fn display_none_removes_the_box_and_restores_the_same_interactive_subtree() -> Result<()> {
    use solor::{Draw, Fill, rgb, style::Display};

    let mut ui = Ui::new();
    let display = ui.context().signal(Display::Flex);
    let sibling_clicks = ui.context().signal(0);
    let view = ui.mount(component(move |_| {
        div()
            .gap(px(3.))
            .child(div().display(display).child(component(|cx| {
                let ink = cx.signal(rgb(0xff0000));
                div()
                    .size(px(12.))
                    .focusable()
                    .bg(ink)
                    .on_click(move |cx| cx.set(ink, rgb(0x0000ff)))
            })))
            .child(
                div()
                    .size(px(12.))
                    .focusable()
                    .on_click(move |cx| cx.update(sibling_clicks, |count| *count += 1)),
            )
    }))?;
    let root = ui.root(view)?;
    let nodes: Vec<_> = ui.children(view, root)?.collect();
    let (panel, sibling) = (nodes[0], nodes[1]);
    let child = ui.children(view, panel)?.next().unwrap();
    let point = sample(1, 4., 4.);
    accept(&mut ui, view, 40.)?;
    assert_eq!(ui.geometry(view, sibling).unwrap().origin.y, px(15.));
    ui.dispatch_pointer(view, Down(point, Primary))?;
    ui.dispatch_pointer(view, Up(point, Primary))?;
    assert_eq!(ui.focused(view)?, Some(child));

    ui.context().set(display, Display::None)?;
    accept(&mut ui, view, 40.)?;
    assert!(ui.geometry(view, panel).is_none() && ui.geometry(view, child).is_none());
    assert_eq!(ui.geometry(view, sibling).unwrap().origin.y, px(0.));
    assert!(ui.record_frame(view)?.draws().is_empty());
    assert_eq!(ui.focused(view)?, None);
    assert_eq!(ui.focus_next(view)?, Some(sibling));
    ui.dispatch_pointer(view, Down(point, Primary))?;
    ui.dispatch_pointer(view, Up(point, Primary))?;
    assert_eq!(*ui.context().read(sibling_clicks)?, 1);

    ui.context().set(display, Display::Flex)?;
    accept(&mut ui, view, 40.)?;
    assert_eq!(ui.focus_next(view)?, Some(child));
    assert_eq!(ui.geometry(view, sibling).unwrap().origin.y, px(15.));
    assert!(
        matches!(ui.record_frame(view)?.draws(), [Draw::Fill {fill: Fill::Solid(c), ..}] if *c == rgb(0x0000ff))
    );
    Ok(())
}

#[test]
fn a_hidden_root_resumes_with_the_latest_child_display_and_visibility() -> Result<()> {
    use solor::{rgb, style::Display};

    let mut ui = Ui::new();
    let root_display = ui.context().signal(Display::None);
    let child_display = ui.context().signal(Display::None);
    let extra = ui.context().signal(false);
    let visible = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        div()
            .display(root_display)
            .items_start()
            .child(div().hidden().size(px(17.)).bg(rgb(0xffffff)))
            .child_when(extra, || div().size(px(4.)))
            .child(
                div()
                    .display(child_display)
                    .visible_when(visible)
                    .size(px(12.))
                    .bg(rgb(0xff0000)),
            )
    }))?;
    let root = ui.root(view)?;
    let child = ui.children(view, root)?.last().unwrap();
    accept(&mut ui, view, 40.)?;
    assert!(ui.geometry(view, root).is_none());
    ui.context().set(child_display, Display::Flex)?;
    accept(&mut ui, view, 40.)?;
    assert!(ui.geometry(view, child).is_none());
    ui.context().set(root_display, Display::Flex)?;
    accept(&mut ui, view, 40.)?;
    assert_eq!(ui.geometry(view, child).unwrap().origin.x, px(0.));
    assert_eq!(ui.geometry(view, child).unwrap().origin.y, px(0.));
    assert!(ui.record_frame(view)?.draws().is_empty());
    ui.context().set(visible, true)?;
    accept(&mut ui, view, 40.)?;
    assert_eq!(ui.record_frame(view)?.draws().len(), 1);
    for (mounted, x) in [(true, 4.), (false, 0.)] {
        ui.context().set(extra, mounted)?;
        accept(&mut ui, view, 40.)?;
        let origin = ui.geometry(view, child).unwrap().origin;
        assert_eq!(origin.x, px(x));
        assert_eq!(origin.y, px(0.));
    }
    ui.context().set(root_display, Display::None)?;
    accept(&mut ui, view, 40.)?;
    assert!(ui.geometry(view, child).is_none());
    Ok(())
}

#[test]
fn an_anchored_badge_tracks_the_painted_hit_target_across_resize() -> Result<()> {
    use solor::{Draw, rgb};
    let mut ui = Ui::new();
    let target = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div()
            .child(
                div()
                    .w_full()
                    .h(px(12.))
                    .on_click(move |cx| cx.set(target, 1)),
            )
            .child(
                div()
                    .absolute()
                    .right(px(2.))
                    .top(px(1.))
                    .size(px(8.))
                    .bg(rgb(0x44aa88))
                    .on_click(move |cx| cx.set(target, 2)),
            )
    }))?;
    let click = |ui: &mut Ui, x| -> Result<i32> {
        let p = sample(1, x, 3.);
        ui.dispatch_pointer(view, Down(p, Primary))?;
        ui.dispatch_pointer(view, Up(p, Primary))?;
        Ok(*ui.context().read(target)?)
    };
    accept(&mut ui, view, 40.)?;
    assert_eq!(click(&mut ui, 31.)?, 2);
    ui.layout(
        view,
        Size {
            width: px(60.),
            height: px(24.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    assert!(
        matches!(frame.draws(), [Draw::Fill { origin, .. }] if origin.x == px(50.) && origin.y == px(1.))
    );
    assert_eq!(click(&mut ui, 31.)?, 2);
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    assert_eq!(click(&mut ui, 31.)?, 1);
    assert_eq!(click(&mut ui, 51.)?, 2);
    Ok(())
}

#[test]
fn rounded_overflow_routes_only_visible_hits_after_a_radius_change() -> Result<()> {
    let mut ui = Ui::new();
    let radius = ui.context().signal(px(12.));
    let hit = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div().on_click(move |cx| cx.set(hit, 1)).child(
            div()
                .size(px(32.))
                .rounded_tl(radius)
                .overflow_hidden()
                .on_click(move |cx| cx.set(hit, 2))
                .child(div().w_full().h(px(16.)).on_click(move |cx| cx.set(hit, 3))),
        )
    }))?;
    for (radius_value, x, expected) in [(12., 1., 1), (12., 16., 3), (0., 1., 3)] {
        ui.context().set(radius, px(radius_value))?;
        accept(&mut ui, view, 40.)?;
        let point = sample(1, x, 1.);
        ui.dispatch_pointer(view, Down(point, Primary))?;
        ui.dispatch_pointer(view, Up(point, Primary))?;
        assert_eq!(*ui.context().read(hit)?, expected);
    }
    Ok(())
}

#[test]
fn g2_overflow_routes_child_hits_up_to_the_continuous_corner() -> Result<()> {
    let mut ui = Ui::new();
    let hit = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .size(px(32.))
            .rounded_g2(px(16.))
            .overflow_hidden()
            .child(div().size(px(32.)).on_click(move |cx| cx.set(hit, true)))
    }))?;
    accept(&mut ui, view, 40.)?;
    for (d, expected) in [(1., false), (3.5, true)] {
        let point = sample(1, d, d);
        ui.dispatch_pointer(view, Down(point, Primary))?;
        ui.dispatch_pointer(view, Up(point, Primary))?;
        assert_eq!(*ui.context().read(hit)?, expected);
    }
    Ok(())
}

#[test]
fn captured_batch_row_keeps_viewport_cursor_even_after_scrolling_out() -> Result<()> {
    use solor::style::Cursor;

    let mut ui = Ui::new();
    let moved = Rc::new(Cell::new(None));
    let view = ui.mount(component(|_| {
        let rows = (0..20).map(|index| {
            let moved = moved.clone();
            div()
                .w_full()
                .min_h(px(10.))
                .on_pointer_down(|_, cx| {
                    cx.capture_pointer();
                    Ok(())
                })
                .on_pointer_move(move |event, _| {
                    moved.set(Some((index, event.bounds().origin.y)));
                    Ok(())
                })
        });
        div()
            .flex_row()
            .child(
                div()
                    .size(px(40.))
                    .overflow_y_scroll()
                    .cursor(Cursor::EwResize)
                    .children(rows),
            )
            .child(div().size(px(40.)).cursor(Cursor::Text))
    }))?;
    accept(&mut ui, view, 80.)?;
    let viewport = ui.children(view, ui.root(view)?)?.next().unwrap();
    let row = sample(1, 4., 4.);
    let text = sample(1, 60., 4.);
    ui.dispatch_pointer(view, Move(row))?;
    ui.dispatch_pointer(view, Down(row, Primary))?;
    for offset in [0., 90.] {
        ui.set_scroll_offset(
            view,
            viewport,
            Origin {
                x: px(0.),
                y: px(offset),
            },
        )?;
        accept(&mut ui, view, 80.)?;
        moved.set(None);
        ui.dispatch_pointer(view, Move(text))?;
        assert_eq!(moved.get(), Some((0, px(-offset))));
        assert_eq!(ui.pointer_cursor(view, row.id), Cursor::EwResize);
    }
    ui.dispatch_pointer(view, Up(text, Primary))?;
    assert_eq!(ui.pointer_cursor(view, row.id), Cursor::Text);
    Ok(())
}

#[test]
fn a_press_after_recording_keeps_capture_and_focus_on_the_scrolled_out_row() -> Result<()> {
    let mut ui = Ui::new();
    let moved = Rc::new(Cell::new(None));
    let view = ui.mount(component(|_| {
        div().overflow_y_scroll().children((0..16).map(|index| {
            let moved = moved.clone();
            div()
                .w_full()
                .min_h(px(10.0))
                .pt(px(1.5))
                .focusable()
                .on_pointer_down(|_, cx| {
                    cx.capture_pointer();
                    Ok(())
                })
                .on_pointer_move(move |event, cx| {
                    moved.set(Some((
                        index,
                        event.bounds(),
                        event.content_position(),
                        cx.focused_bounds(),
                    )));
                    Ok(())
                })
        }))
    }))?;
    accept(&mut ui, view, 40.0)?;
    let root = ui.root(view)?;
    let scroll = |ui: &mut Ui, y| {
        ui.set_scroll_offset(
            view,
            root,
            Origin {
                x: px(0.0),
                y: px(y),
            },
        )
    };
    scroll(&mut ui, 82.5)?;
    let queued = ui.prepare_pointer_frame(view)?;
    let pointer = sample(1, 2.0, 12.0);
    ui.dispatch_pointer(view, Down(pointer, Primary))?;
    ui.accept_pointer_frame(queued)?;
    scroll(&mut ui, 86.5)?;
    let near = ui.prepare_pointer_frame(view)?;
    scroll(&mut ui, 96.25)?;
    let farther = ui.prepare_pointer_frame(view)?;
    scroll(&mut ui, 40.0)?;
    ui.layout(
        view,
        Size {
            width: px(56.0),
            height: px(40.0),
        },
    )?;
    let next = ui.prepare_pointer_frame(view)?;

    for (frame, expected_y, width) in [
        (None, -72.5, 40.0),
        (Some(near), -76.5, 40.0),
        (Some(farther), -86.25, 40.0),
        (Some(next), -30.0, 56.0),
    ] {
        if let Some(frame) = frame {
            ui.accept_pointer_frame(frame)?;
        }
        ui.dispatch_pointer(view, Move(pointer))?;
        let (row, bounds, content, focus) = moved.take().expect("captured move");
        assert_eq!(row, 1);
        assert_eq!(bounds.origin.y, px(expected_y));
        assert_eq!(bounds.size.width, px(width));
        assert_eq!(content.y, pointer.position.y - bounds.origin.y - px(1.5));
        assert_eq!(focus, Some(bounds));
    }
    ui.dispatch_pointer(view, Up(pointer, Primary))?;
    ui.dispatch_pointer(view, Move(pointer))?;
    assert_eq!(moved.take().expect("visible row").0, 5);
    Ok(())
}

#[test]
fn context_menu_routes_secondary_press_across_clickable_children_and_nested_handlers() -> Result<()>
{
    let mut ui = Ui::new();
    let outer_count = ui.context().signal(0usize);
    let inner_count = ui.context().signal(0usize);
    let child_clicks = ui.context().signal(0usize);
    let last_pos = ui.context().signal((0.0f32, 0.0f32));
    let inner_disabled = ui.context().signal(false);

    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .w(px(200.0))
            .h(px(40.0))
            .on_context_menu(move |event, cx| {
                cx.set(
                    last_pos,
                    (event.sample.position.x.get(), event.sample.position.y.get()),
                )?;
                cx.update(outer_count, |n| *n += 1)
            })
            .child(
                div()
                    .w(px(100.0))
                    .h(px(40.0))
                    .on_click(move |cx| cx.update(child_clicks, |n| *n += 1)),
            )
            .child(
                div()
                    .w(px(100.0))
                    .h(px(40.0))
                    .disabled(inner_disabled)
                    .on_context_menu(move |_, cx| cx.update(inner_count, |n| *n += 1)),
            )
    }))?;

    accept(&mut ui, view, 200.0)?;

    // Secondary click over a clickable child fires the outer on_context_menu without triggering primary click.
    let over_clickable = sample(1, 20.0, 15.0);
    ui.dispatch_pointer(view, Down(over_clickable, Secondary))?;
    ui.dispatch_pointer(view, Up(over_clickable, Secondary))?;
    assert_eq!(*ui.context().read(outer_count)?, 1);
    assert_eq!(*ui.context().read(child_clicks)?, 0);
    assert_eq!(*ui.context().read(last_pos)?, (20.0, 15.0));

    // Primary click over the clickable child still fires its own on_click normally.
    ui.dispatch_pointer(view, Down(over_clickable, Primary))?;
    ui.dispatch_pointer(view, Up(over_clickable, Primary))?;
    assert_eq!(*ui.context().read(child_clicks)?, 1);
    assert_eq!(*ui.context().read(outer_count)?, 1);

    // Secondary click on nested on_context_menu overrides the outer handler.
    let over_inner = sample(1, 120.0, 15.0);
    ui.dispatch_pointer(view, Down(over_inner, Secondary))?;
    ui.dispatch_pointer(view, Up(over_inner, Secondary))?;
    assert_eq!(*ui.context().read(inner_count)?, 1);
    assert_eq!(*ui.context().read(outer_count)?, 1);

    // When inner handler is disabled, secondary click bubbles to outer (not disabled) or is skipped cleanly.
    ui.context().set(inner_disabled, true)?;
    accept(&mut ui, view, 200.0)?;
    ui.dispatch_pointer(view, Down(over_inner, Secondary))?;
    ui.dispatch_pointer(view, Up(over_inner, Secondary))?;
    assert_eq!(*ui.context().read(inner_count)?, 1);
    assert_eq!(*ui.context().read(outer_count)?, 2);

    Ok(())
}

#[test]
fn touch_drag_scrolls_cancels_uncaptured_press_and_respects_capture_pointer() -> Result<()> {
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0usize);
    let cancels = ui.context().signal(0usize);
    let captured_moves = ui.context().signal(0usize);
    let handle = solor::ScrollHandle::new();

    let view = ui.mount(component({
        let handle = handle.clone();
        move |_| {
            div()
                .w(px(120.0))
                .h(px(120.0))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(
                    div()
                        .w_full()
                        .h(px(40.0))
                        .flex_shrink(0.0)
                        .on_click(move |cx| cx.update(clicks, |n| *n += 1))
                        .on_pointer_cancel(move |_, cx| cx.update(cancels, |n| *n += 1)),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(40.0))
                        .flex_shrink(0.0)
                        .on_pointer_down(|_, cx| {
                            cx.capture_pointer();
                            Ok(())
                        })
                        .on_pointer_move(move |_, cx| cx.update(captured_moves, |n| *n += 1)),
                )
                .child(div().w_full().h(px(600.0)).flex_shrink(0.0))
        }
    }))?;

    let touch = |id, x, y| PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    };

    let accept_box = |ui: &mut Ui| -> Result<()> {
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(120.0),
                height: px(120.0),
            },
        )?;
        let frame = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(frame)
    };

    accept_box(&mut ui)?;

    // Short touch tap (< 8px slop) activates click without scrolling.
    ui.dispatch_pointer(view, Down(touch(1, 50.0, 20.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch(1, 50.0, 17.0)))?;
    ui.dispatch_pointer(view, Up(touch(1, 50.0, 17.0), Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert_eq!(*ui.context().read(cancels)?, 0);
    assert_eq!(handle.metrics().expect("metrics").offset.y, px(0.0));

    // Touch drag starting on the clickable button cancels the press and keeps scrolling even past the top edge.
    ui.dispatch_pointer(view, Down(touch(2, 50.0, 20.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch(2, 50.0, 10.0)))?;
    ui.dispatch_pointer(view, Move(touch(2, 50.0, -30.0)))?;
    ui.dispatch_pointer(view, Up(touch(2, 50.0, -30.0), Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert_eq!(*ui.context().read(cancels)?, 1);
    accept_box(&mut ui)?;
    let scrolled_y = handle.metrics().expect("metrics").offset.y.get();
    assert!(
        scrolled_y >= 40.0,
        "expected touch drag to scroll >= 40px, got {scrolled_y}"
    );

    // Reset to top and verify a widget calling capture_pointer() keeps touch drags without scrolling.
    handle.scroll_to_offset(Origin::default())?;
    accept_box(&mut ui)?;
    assert_eq!(handle.metrics().expect("metrics").offset.y, px(0.0));

    ui.dispatch_pointer(view, Down(touch(3, 50.0, 60.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch(3, 50.0, 20.0)))?;
    ui.dispatch_pointer(view, Up(touch(3, 50.0, 20.0), Primary))?;
    accept_box(&mut ui)?;
    assert_eq!(*ui.context().read(captured_moves)?, 1);
    assert_eq!(handle.metrics().expect("metrics").offset.y, px(0.0));

    Ok(())
}

#[test]
fn release_velocity_keeps_recent_motion_across_event_bursts_and_stops_at_rest() {
    use solor::{Instant, pointer::PointerVelocityTracker};
    use std::time::Duration;

    let start = Instant::now();
    let mut motion = PointerVelocityTracker::new(Origin::default(), start);
    for i in 1..=32 {
        let time = start + Duration::from_micros(i * 250);
        let position = Origin {
            x: px(i as f32 * 0.25),
            y: px(i as f32 * -0.125),
        };
        motion.record(position, time);
    }
    let [x, y] = motion.velocity(start + Duration::from_millis(10));
    assert!((x - 1000.).abs() < 0.01 && (y + 500.).abs() < 0.01);
    assert_eq!(motion.velocity(start + Duration::from_millis(150)), [0.; 2]);
}

#[test]
fn touch_fling_glides_across_frames_and_stops_on_down() -> Result<()> {
    let mut ui = Ui::new();
    let handle = solor::ScrollHandle::new();
    let view = ui.mount(component({
        let handle = handle.clone();
        move |_| {
            div()
                .w(px(120.0))
                .h(px(120.0))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(div().w_full().h(px(800.0)).flex_shrink(0.0))
        }
    }))?;
    let touch = |id, x, y| PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    };

    let viewport = Size {
        width: px(120.0),
        height: px(120.0),
    };
    ui.flush()?;
    ui.layout(view, viewport)?;
    let initial = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(initial)?;
    ui.dispatch_pointer(view, Down(touch(1, 60.0, 100.0), Primary))?;
    std::thread::sleep(std::time::Duration::from_millis(12));
    ui.dispatch_pointer(view, Move(touch(1, 60.0, 80.0)))?;
    std::thread::sleep(std::time::Duration::from_millis(12));
    ui.dispatch_pointer(view, Move(touch(1, 60.0, 40.0)))?;
    ui.dispatch_pointer(view, Up(touch(1, 60.0, 40.0), Primary))?;

    ui.flush()?;
    ui.layout(view, viewport)?;
    let frame_after_up = ui.record_frame(view)?;
    assert!(
        frame_after_up.requests_animation_frame(),
        "fast touch release should start momentum fling"
    );
    ui.accept_pointer_frame(frame_after_up.into_pointer_frame())?;
    let y_before_fling = handle.metrics().expect("metrics").offset.y.get();

    // Advance two 16ms animation frames and confirm momentum carries scrolling further.
    for ms in [16_u64, 32] {
        ui.dispatch_frame(view, std::time::Duration::from_millis(ms))?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
    }
    let y_during_fling = handle.metrics().expect("metrics").offset.y.get();
    assert!(
        y_during_fling > y_before_fling + 10.0,
        "fling should glide beyond release offset ({y_before_fling} -> {y_during_fling})"
    );

    // A new touch contact stops the active fling immediately.
    ui.dispatch_pointer(view, Down(touch(2, 60.0, 60.0), Primary))?;
    ui.dispatch_pointer(view, Up(touch(2, 60.0, 60.0), Primary))?;
    ui.flush()?;
    ui.layout(view, viewport)?;
    let stopped = ui.record_frame(view)?;
    assert!(
        !stopped.requests_animation_frame(),
        "new touch contact must halt active fling"
    );
    Ok(())
}

#[test]
fn touch_up_applies_coalesced_final_delta_and_starts_fling() -> Result<()> {
    let mut ui = Ui::new();
    let handle = solor::ScrollHandle::new();
    let view = ui.mount(component({
        let handle = handle.clone();
        move |_| {
            div()
                .w(px(120.0))
                .h(px(120.0))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(div().w_full().h(px(800.0)).flex_shrink(0.0))
        }
    }))?;
    let touch = |id, x, y| PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    };
    let viewport = Size {
        width: px(120.0),
        height: px(120.0),
    };
    ui.flush()?;
    ui.layout(view, viewport)?;
    let initial = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(initial)?;

    // Simulate a fast flick where intermediate moves are coalesced and Up carries the remaining travel.
    ui.dispatch_pointer(view, Down(touch(1, 60.0, 110.0), Primary))?;
    std::thread::sleep(std::time::Duration::from_millis(12));
    ui.dispatch_pointer(view, Move(touch(1, 60.0, 95.0)))?;
    std::thread::sleep(std::time::Duration::from_millis(18));
    ui.dispatch_pointer(view, Up(touch(1, 60.0, 20.0), Primary))?;

    ui.flush()?;
    ui.layout(view, viewport)?;
    let frame = ui.record_frame(view)?;
    let offset = handle.metrics().expect("metrics").offset.y.get();
    assert!(
        (offset - 90.0).abs() <= 1.0,
        "Up should settle the full 90px travel from Down(110) to Up(20), got {offset}"
    );
    assert!(
        frame.requests_animation_frame(),
        "coalesced fast flick should still trigger momentum fling"
    );
    Ok(())
}

#[test]
fn touch_fling_glides_with_natural_friction_and_settles_smoothly() -> Result<()> {
    let mut ui = Ui::new();
    let handle = solor::ScrollHandle::new();
    let view = ui.mount(component({
        let handle = handle.clone();
        move |_| {
            div()
                .w(px(120.0))
                .h(px(120.0))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(div().w_full().h(px(4000.0)).flex_shrink(0.0))
        }
    }))?;
    let touch = |id, x, y| PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    };
    let viewport = Size {
        width: px(120.0),
        height: px(120.0),
    };
    ui.flush()?;
    ui.layout(view, viewport)?;
    let initial = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(initial)?;

    ui.dispatch_pointer(view, Down(touch(1, 60.0, 110.0), Primary))?;
    std::thread::sleep(std::time::Duration::from_millis(20));
    ui.dispatch_pointer(view, Move(touch(1, 60.0, 90.0)))?;
    std::thread::sleep(std::time::Duration::from_millis(20));
    ui.dispatch_pointer(view, Move(touch(1, 60.0, 50.0)))?;
    ui.dispatch_pointer(view, Up(touch(1, 60.0, 50.0), Primary))?;

    ui.flush()?;
    ui.layout(view, viewport)?;
    let release_frame = ui.record_frame(view)?;
    assert!(release_frame.requests_animation_frame());
    ui.accept_pointer_frame(release_frame.into_pointer_frame())?;
    let y_release = handle.metrics().expect("metrics").offset.y.get();

    // Advance in 16ms steps; with native-like friction (~2.2/s), a fast flick keeps gliding past 200ms.
    let mut still_gliding_at_160ms = false;
    let mut y_160 = y_release;
    let mut settled = false;
    for step in 1..=200 {
        ui.dispatch_frame(view, std::time::Duration::from_millis(step * 16))?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        let active = frame.requests_animation_frame();
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        if step == 10 {
            still_gliding_at_160ms = active;
            y_160 = handle.metrics().expect("metrics").offset.y.get();
        }
        if !active {
            settled = true;
            break;
        }
    }
    let y_final = handle.metrics().expect("metrics").offset.y.get();
    assert!(
        still_gliding_at_160ms,
        "fling should still glide smoothly at 160ms"
    );
    assert!(
        y_160 > y_release + 120.0,
        "expected substantial glide by 160ms ({y_release} -> {y_160})"
    );
    assert!(
        y_final > y_160 + 80.0,
        "expected continued deceleration tail after 160ms ({y_160} -> {y_final})"
    );
    assert!(settled, "fling should eventually come to rest");
    Ok(())
}

#[test]
fn touch_pan_claims_vertical_preserves_taps_honors_exclusions_and_second_contact() -> Result<()> {
    use solor::pointer::{TouchPanPhase, TouchPanResponse};

    let mut ui = Ui::new();
    let clicks = ui.context().signal(0usize);
    let captured_moves = ui.context().signal(0usize);
    let pan_claimed_dy = ui.context().signal(0.0_f32);
    let pan_cancels = ui.context().signal(0usize);
    let scroll_handle = solor::ScrollHandle::new();

    let view = ui.mount(component({
        let scroll_handle = scroll_handle.clone();
        move |_| {
            div()
                .w(px(120.0))
                .h(px(160.0))
                .on_touch_pan(move |event, cx| match event.phase {
                    TouchPanPhase::Start => Ok(TouchPanResponse::Pending),
                    TouchPanPhase::Move => {
                        let dx = (event.sample.position.x - event.start.x).get().abs();
                        let dy = (event.sample.position.y - event.start.y).get().abs();
                        if dx > 8.0 && dx >= dy {
                            return Ok(TouchPanResponse::Ignore);
                        }
                        if dy >= 8.0 {
                            cx.update(pan_claimed_dy, |v| *v += event.delta.y.get())?;
                            return Ok(TouchPanResponse::Claim);
                        }
                        Ok(TouchPanResponse::Pending)
                    }
                    TouchPanPhase::End => Ok(TouchPanResponse::Ignore),
                    TouchPanPhase::Cancel => {
                        cx.update(pan_cancels, |n| *n += 1)?;
                        Ok(TouchPanResponse::Ignore)
                    }
                })
                .child(
                    div()
                        .w_full()
                        .h(px(40.0))
                        .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(40.0))
                        .on_pointer_down(|_, cx| {
                            cx.capture_pointer();
                            Ok(())
                        })
                        .on_pointer_move(move |_, cx| cx.update(captured_moves, |n| *n += 1)),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(80.0))
                        .touch_pan_exclude(true)
                        .overflow_y_scroll()
                        .track_scroll(&scroll_handle)
                        .child(div().w_full().h(px(300.0)).flex_shrink(0.0)),
                )
        }
    }))?;

    let touch = |id, x, y| PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    };
    let accept_box = |ui: &mut Ui| -> Result<()> {
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(120.0),
                height: px(160.0),
            },
        )?;
        let frame = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(frame)
    };
    accept_box(&mut ui)?;

    // 1. Short tap on button (< 8px slop) still delivers click.
    ui.dispatch_pointer(view, Down(touch(1, 50.0, 20.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch(1, 50.0, 22.0)))?;
    ui.dispatch_pointer(view, Up(touch(1, 50.0, 22.0), Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 1);

    // 2. Vertical drag over button claims gesture and cancels button click.
    ui.dispatch_pointer(view, Down(touch(2, 50.0, 20.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch(2, 50.0, 50.0)))?;
    ui.dispatch_pointer(view, Up(touch(2, 50.0, 50.0), Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert!((*ui.context().read(pan_claimed_dy)? - 30.0).abs() <= 0.1);

    // 3. Captured child (like Slider) bypasses ancestor touch_pan.
    ui.dispatch_pointer(view, Down(touch(3, 50.0, 60.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch(3, 50.0, 100.0)))?;
    ui.dispatch_pointer(view, Up(touch(3, 50.0, 100.0), Primary))?;
    assert_eq!(*ui.context().read(captured_moves)?, 1);
    assert!((*ui.context().read(pan_claimed_dy)? - 30.0).abs() <= 0.1);

    // 4. touch_pan_exclude(true) subtree bypasses ancestor touch_pan and uses built-in TouchScroll.
    ui.dispatch_pointer(view, Down(touch(4, 50.0, 140.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch(4, 50.0, 90.0)))?;
    ui.dispatch_pointer(view, Up(touch(4, 50.0, 90.0), Primary))?;
    accept_box(&mut ui)?;
    assert!(scroll_handle.metrics().expect("metrics").offset.y >= px(40.0));
    assert!((*ui.context().read(pan_claimed_dy)? - 30.0).abs() <= 0.1);

    // 5. A second touch contact cancels the active touch_pan cleanly.
    ui.dispatch_pointer(view, Down(touch(5, 50.0, 20.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch(5, 50.0, 35.0)))?;
    ui.dispatch_pointer(view, Down(touch(6, 70.0, 20.0), Primary))?;
    assert_eq!(*ui.context().read(pan_cancels)?, 1);

    Ok(())
}

#[test]
fn wrapping_changes_the_presented_scroll_range_and_clamps_displaced_content() -> Result<()> {
    use solor::{
        ScrollHandle, SharedString,
        pointer::{PointerInput::Scroll, ScrollDelta},
        rgb,
    };
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let label = ui.context().signal(SharedString::from("Audio"));
    let parent = ui.context().signal(px(0.));
    let clicks = ui.context().signal(0);
    let handle = ScrollHandle::new();
    let tracked = handle.clone();
    let view = ui.mount(component(move |_| {
        div()
            .on_scroll(move |e, cx| cx.update(parent, |total| *total += e.delta.y))
            .child(
                div()
                    .w(px(140.))
                    .h(px(40.))
                    .overflow_y_scroll()
                    .track_scroll(&tracked)
                    .child(
                        text(label)
                            .w_full()
                            .line_height(px(20.))
                            .whitespace_normal()
                            .flex_shrink(0.),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(24.))
                            .size(px(8.))
                            .overflow_hidden()
                            .child(
                                div()
                                    .size(px(12.))
                                    .bg(rgb(0x225588))
                                    .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
                            ),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(144.))
                    .size(px(8.))
                    .bg(rgb(0x778899)),
            )
    }))?;
    let size = Size {
        width: px(160.),
        height: px(40.),
    };
    let wheel = |ui: &mut Ui| -> Result<()> {
        ui.dispatch_pointer(
            view,
            Scroll(
                sample(1, 5., 5.),
                ScrollDelta {
                    x: px(0.),
                    y: px(25.),
                },
            ),
        )?;
        Ok(())
    };
    accept(&mut ui, view, 160.)?;
    ui.context()
        .set(label, "Audio settings and output device settings".into())?;
    ui.flush()?;
    ui.layout(view, size)?;
    let expanded = ui.record_frame(view)?;
    assert_eq!(handle.metrics().unwrap().max_offset.height, px(20.));
    wheel(&mut ui)?;
    assert_eq!(*ui.context().read(parent)?, px(25.));
    ui.accept_pointer_frame(expanded.into_pointer_frame())?;
    wheel(&mut ui)?;
    assert_eq!(*ui.context().read(parent)?, px(30.));
    assert_eq!(handle.metrics().unwrap().offset.y, px(20.));
    let marker = |frame: &solor::ViewFrame| {
        let [
            _,
            solor::Draw::Fill {
                origin,
                clip: Some(clip),
                ..
            },
            _,
        ] = frame.draws()
        else {
            panic!("expected clipped marker")
        };
        assert_eq!(clip.y, Some(origin.y..origin.y + px(8.)));
        origin.y
    };
    let scrolled = ui.record_frame(view)?;
    assert_eq!(marker(&scrolled), px(4.));
    ui.accept_pointer_frame(scrolled.into_pointer_frame())?;
    let viewport = ui.children(view, ui.root(view)?)?.next().unwrap();
    ui.set_scroll_offset(
        view,
        viewport,
        Origin {
            x: px(0.),
            y: px(12.25),
        },
    )?;
    let shifted = ui.record_frame(view)?;
    assert_eq!(marker(&shifted), px(11.75));
    ui.accept_pointer_frame(shifted.pointer_frame().clone())?;
    ui.context().set(label, "Audio".into())?;
    ui.flush()?;
    ui.layout(view, size)?;
    assert_eq!(handle.metrics().unwrap().offset.y, px(0.));
    let clamped = ui.record_frame(view)?;
    assert_eq!(marker(&clamped), px(24.));
    assert_eq!(shifted.common_draw_edges(&clamped), (0, 1));
    let click = |ui: &mut Ui, y| -> Result<()> {
        let p = sample(1, 4., y);
        ui.dispatch_pointer(view, Down(p, Primary))?;
        ui.dispatch_pointer(view, Up(p, Primary))?;
        Ok(())
    };
    click(&mut ui, 14.)?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    ui.accept_pointer_frame(clamped.into_pointer_frame())?;
    click(&mut ui, 14.)?;
    click(&mut ui, 34.)?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    click(&mut ui, 26.)?;
    assert_eq!(*ui.context().read(clicks)?, 2);
    wheel(&mut ui)?;
    assert_eq!(*ui.context().read(parent)?, px(55.));
    Ok(())
}

#[test]
fn scrolling_presents_new_rows_and_reuses_surrounding_draws() -> Result<()> {
    use solor::{Draw, rgb};
    let mut ui = Ui::new();
    let selected = ui.context().signal(None);
    let inert = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .bg(rgb(0xffffff))
            .child(
                div()
                    .inert(inert)
                    .w(px(40.))
                    .h_full()
                    .overflow_y_scroll()
                    .children((0..100).map(|row| {
                        div()
                            .w_full()
                            .min_h(px(10.))
                            .bg(rgb(row))
                            .on_click(move |cx| cx.set(selected, Some(row)))
                    })),
            )
            .child(div().size(px(8.)).bg(rgb(0x772211)))
    }))?;
    accept(&mut ui, view, 60.)?;
    let list = ui.children(view, ui.root(view)?)?.next().unwrap();
    let scroll = |ui: &mut Ui, y| {
        ui.set_scroll_offset(
            view,
            list,
            Origin {
                x: px(0.),
                y: px(y),
            },
        )?;
        ui.record_frame(view)
    };
    let click = |ui: &mut Ui| -> Result<_> {
        let p = sample(1, 4., 4.);
        ui.context().set(selected, None)?;
        ui.dispatch_pointer(view, Down(p, Primary))?;
        ui.dispatch_pointer(view, Up(p, Primary))?;
        Ok(*ui.context().read(selected)?)
    };
    let first = scroll(&mut ui, 12.)?;
    ui.accept_pointer_frame(first.into_pointer_frame())?;
    let before = scroll(&mut ui, 14.5)?;
    ui.accept_pointer_frame(before.pointer_frame().clone())?;
    let after = scroll(&mut ui, 30.)?;
    assert_eq!(before.common_draw_edges(&after), (1, 1));
    let [_, rows @ .., _] = after.draws() else {
        panic!("missing surrounding fills")
    };
    assert_eq!(rows.len(), 4);
    for (index, draw) in rows.iter().enumerate() {
        assert!(matches!(draw, Draw::Fill {origin, fill, ..}
            if origin.y == px(index as f32 * 10.) && *fill == rgb(index as u32 + 3).into()));
    }
    assert_eq!(click(&mut ui)?, Some(1));
    ui.accept_pointer_frame(after.into_pointer_frame())?;
    assert_eq!(click(&mut ui)?, Some(3));
    let far = scroll(&mut ui, 824.25)?;
    assert_eq!(before.common_draw_edges(&far), (1, 1));
    assert_eq!(far.draws().len(), 7);
    let back = scroll(&mut ui, 0.)?;
    ui.accept_pointer_frame(far.into_pointer_frame())?;
    assert_eq!(click(&mut ui)?, Some(82));
    ui.accept_pointer_frame(back.pointer_frame().clone())?;
    assert_eq!(click(&mut ui)?, Some(0));
    ui.context().set(inert, true)?;
    accept(&mut ui, view, 60.)?;
    assert_eq!(click(&mut ui)?, None);
    assert_eq!(ui.record_frame(view)?.draws(), back.draws());
    Ok(())
}

fn touch_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn prepare_view(ui: &mut Ui, view: solor::ViewId, viewport: Size) -> Result<()> {
    ui.flush()?;
    ui.layout(view, viewport)?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)?;
    Ok(())
}

fn flick_and_measure_fling(
    ui: &mut Ui,
    view: solor::ViewId,
    viewport: Size,
    start: (f32, f32),
    mid: (f32, f32),
    end: (f32, f32),
) -> Result<(bool, u32)> {
    ui.dispatch_pointer(view, Down(touch_sample(1, start.0, start.1), Primary))?;
    std::thread::sleep(std::time::Duration::from_millis(20));
    ui.dispatch_pointer(view, Move(touch_sample(1, mid.0, mid.1)))?;
    std::thread::sleep(std::time::Duration::from_millis(20));
    ui.dispatch_pointer(view, Move(touch_sample(1, end.0, end.1)))?;
    ui.dispatch_pointer(view, Up(touch_sample(1, end.0, end.1), Primary))?;

    ui.flush()?;
    ui.layout(view, viewport)?;
    let release_frame = ui.record_frame(view)?;
    let started = release_frame.requests_animation_frame();
    ui.accept_pointer_frame(release_frame.into_pointer_frame())?;
    if !started {
        return Ok((false, 0));
    }

    let mut frames = 0;
    for step in 1..=300 {
        ui.dispatch_frame(view, std::time::Duration::from_millis(step * 16))?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        let active = frame.requests_animation_frame();
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        frames = step as u32;
        if !active {
            break;
        }
    }
    Ok((true, frames))
}

#[test]
fn ui_touch_fling_config_validation_and_global_tuning() -> Result<()> {
    let mut ui = Ui::new();
    assert_eq!(ui.touch_fling(), solor::TouchFlingConfig::default());

    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(ui.set_touch_fling_friction(invalid).is_err());
    }
    assert!(
        ui.set_touch_fling(solor::TouchFlingConfig::default().with_min_velocity(-1.0))
            .is_err()
    );
    assert!(
        ui.set_touch_fling(solor::TouchFlingConfig::default().with_stop_velocity(0.0))
            .is_err()
    );
    assert!(
        ui.set_touch_fling(
            solor::TouchFlingConfig::default()
                .with_min_velocity(200.0)
                .with_max_velocity(100.0)
        )
        .is_err()
    );
    assert!(
        ui.set_touch_fling(
            solor::TouchFlingConfig::default()
                .with_min_velocity(50.0)
                .with_max_velocity(100.0)
                .with_stop_velocity(120.0)
        )
        .is_err()
    );

    let viewport = Size {
        width: px(120.0),
        height: px(120.0),
    };
    let run_with_friction = |friction: f32| -> Result<(f32, u32)> {
        let mut ui = Ui::new();
        ui.set_touch_fling_friction(friction)?;
        let handle = solor::ScrollHandle::new();
        let view = ui.mount(component({
            let handle = handle.clone();
            move |_| {
                div()
                    .w(px(120.0))
                    .h(px(120.0))
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .child(div().w_full().h(px(5000.0)).flex_shrink(0.0))
            }
        }))?;
        prepare_view(&mut ui, view, viewport)?;
        let (started, frames) = flick_and_measure_fling(
            &mut ui,
            view,
            viewport,
            (60.0, 110.0),
            (60.0, 90.0),
            (60.0, 50.0),
        )?;
        assert!(started);
        Ok((handle.metrics().expect("metrics").offset.y.get(), frames))
    };

    let (glide_low, frames_low) = run_with_friction(1.2)?;
    let (glide_high, frames_high) = run_with_friction(8.0)?;
    assert!(
        glide_low > glide_high + 150.0 && frames_low > frames_high,
        "lower global friction should glide farther and longer (low={glide_low}/{frames_low}, high={glide_high}/{frames_high})"
    );

    ui.set_touch_fling(solor::TouchFlingConfig::disabled())?;
    let disabled_handle = solor::ScrollHandle::new();
    let disabled_view = ui.mount(component({
        let handle = disabled_handle.clone();
        move |_| {
            div()
                .w(px(120.0))
                .h(px(120.0))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(div().w_full().h(px(2000.0)).flex_shrink(0.0))
        }
    }))?;
    prepare_view(&mut ui, disabled_view, viewport)?;
    let (started, _) = flick_and_measure_fling(
        &mut ui,
        disabled_view,
        viewport,
        (60.0, 110.0),
        (60.0, 90.0),
        (60.0, 50.0),
    )?;
    assert!(!started, "disabled global fling must not start momentum");
    let direct_drag = disabled_handle.metrics().expect("metrics").offset.y.get();
    assert!(
        (direct_drag - 60.0).abs() <= 1.0,
        "direct touch drag should still scroll 60px, got {direct_drag}"
    );
    Ok(())
}

#[test]
fn container_touch_fling_overrides_sibling_defaults_and_rejects_invalid_mount() -> Result<()> {
    let mut bad_ui = Ui::new();
    assert!(
        bad_ui
            .mount(component(|_| {
                div()
                    .w(px(100.0))
                    .h(px(100.0))
                    .overflow_y_scroll()
                    .touch_fling_friction(0.0)
                    .child(div().w_full().h(px(400.0)))
            }))
            .is_err(),
        "zero container friction must fail at mount"
    );

    let mut ui = Ui::new();
    ui.set_touch_fling_friction(2.0)?;
    let fast_stop_handle = solor::ScrollHandle::new();
    let default_handle = solor::ScrollHandle::new();
    let disabled_handle = solor::ScrollHandle::new();
    let view = ui.mount(component({
        let fast_stop_handle = fast_stop_handle.clone();
        let default_handle = default_handle.clone();
        let disabled_handle = disabled_handle.clone();
        move |_| {
            div()
                .w(px(360.0))
                .h(px(120.0))
                .flex()
                .flex_row()
                .child(
                    div()
                        .w(px(120.0))
                        .h(px(120.0))
                        .overflow_y_scroll()
                        .track_scroll(&fast_stop_handle)
                        .touch_fling_friction(9.0)
                        .child(div().w_full().h(px(4000.0)).flex_shrink(0.0)),
                )
                .child(
                    div()
                        .w(px(120.0))
                        .h(px(120.0))
                        .overflow_y_scroll()
                        .track_scroll(&default_handle)
                        .child(div().w_full().h(px(4000.0)).flex_shrink(0.0)),
                )
                .child(
                    div()
                        .w(px(120.0))
                        .h(px(120.0))
                        .overflow_y_scroll()
                        .track_scroll(&disabled_handle)
                        .touch_fling(solor::TouchFlingConfig::disabled())
                        .child(div().w_full().h(px(4000.0)).flex_shrink(0.0)),
                )
        }
    }))?;
    let viewport = Size {
        width: px(360.0),
        height: px(120.0),
    };
    prepare_view(&mut ui, view, viewport)?;

    let (started_fast_stop, _) = flick_and_measure_fling(
        &mut ui,
        view,
        viewport,
        (60.0, 110.0),
        (60.0, 90.0),
        (60.0, 50.0),
    )?;
    let (started_default, _) = flick_and_measure_fling(
        &mut ui,
        view,
        viewport,
        (180.0, 110.0),
        (180.0, 90.0),
        (180.0, 50.0),
    )?;
    let (started_disabled, _) = flick_and_measure_fling(
        &mut ui,
        view,
        viewport,
        (300.0, 110.0),
        (300.0, 90.0),
        (300.0, 50.0),
    )?;

    assert!(started_fast_stop && started_default && !started_disabled);
    let y_fast_stop = fast_stop_handle.metrics().expect("metrics").offset.y.get();
    let y_default = default_handle.metrics().expect("metrics").offset.y.get();
    let y_disabled = disabled_handle.metrics().expect("metrics").offset.y.get();
    assert!(
        y_default > y_fast_stop + 150.0,
        "sibling using Ui default friction should glide farther than high-friction override ({y_default} vs {y_fast_stop})"
    );
    assert!((y_disabled - 60.0).abs() <= 1.0);
    Ok(())
}

#[test]
fn reactive_signal_touch_fling_friction_updates_subsequent_gestures() -> Result<()> {
    let mut ui = Ui::new();
    let friction = ui.context().signal(1.2_f32);
    let handle = solor::ScrollHandle::new();
    let view = ui.mount(component({
        let handle = handle.clone();
        move |_| {
            div()
                .w(px(120.0))
                .h(px(120.0))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .touch_fling_friction(friction)
                .child(div().w_full().h(px(8000.0)).flex_shrink(0.0))
        }
    }))?;
    let viewport = Size {
        width: px(120.0),
        height: px(120.0),
    };
    prepare_view(&mut ui, view, viewport)?;

    let (started_low, _) = flick_and_measure_fling(
        &mut ui,
        view,
        viewport,
        (60.0, 110.0),
        (60.0, 90.0),
        (60.0, 50.0),
    )?;
    assert!(started_low);
    let after_first = handle.metrics().expect("metrics").offset.y.get();
    let first_delta = after_first;

    ui.context().set(friction, 9.0)?;
    let (started_high, _) = flick_and_measure_fling(
        &mut ui,
        view,
        viewport,
        (60.0, 110.0),
        (60.0, 90.0),
        (60.0, 50.0),
    )?;
    assert!(started_high);
    let second_delta = handle.metrics().expect("metrics").offset.y.get() - after_first;
    assert!(
        first_delta > second_delta + 150.0,
        "updating friction signal must take effect on next gesture (first={first_delta}, second={second_delta})"
    );
    Ok(())
}

#[test]
fn nested_scroll_containers_resolve_fling_config_from_consuming_axis_container() -> Result<()> {
    let mut ui = Ui::new();
    let outer_v = solor::ScrollHandle::new();
    let inner_h = solor::ScrollHandle::new();
    let view = ui.mount(component({
        let outer_v = outer_v.clone();
        let inner_h = inner_h.clone();
        move |_| {
            div()
                .w(px(120.0))
                .h(px(120.0))
                .overflow_y_scroll()
                .track_scroll(&outer_v)
                .touch_fling_friction(1.2)
                .child(
                    div()
                        .w(px(120.0))
                        .h(px(120.0))
                        .overflow_x_scroll()
                        .track_scroll(&inner_h)
                        .touch_fling_friction(10.0)
                        .flex_shrink(0.0)
                        .child(div().w(px(3000.0)).h(px(120.0)).flex_shrink(0.0)),
                )
                .child(div().w_full().h(px(4000.0)).flex_shrink(0.0))
        }
    }))?;
    let viewport = Size {
        width: px(120.0),
        height: px(120.0),
    };
    prepare_view(&mut ui, view, viewport)?;

    // Vertical flick starting inside the inner horizontal scroller propagates to outer_v (friction 1.2).
    let (started_v, frames_v) = flick_and_measure_fling(
        &mut ui,
        view,
        viewport,
        (60.0, 110.0),
        (60.0, 90.0),
        (60.0, 50.0),
    )?;
    assert!(started_v);
    let vertical_glide = outer_v.metrics().expect("outer metrics").offset.y.get();

    // Horizontal flick inside inner_h is consumed by inner_h itself (friction 10.0).
    let (started_h, frames_h) = flick_and_measure_fling(
        &mut ui,
        view,
        viewport,
        (110.0, 60.0),
        (90.0, 60.0),
        (50.0, 60.0),
    )?;
    assert!(started_h);
    let horizontal_glide = inner_h.metrics().expect("inner metrics").offset.x.get();

    assert!(
        vertical_glide > horizontal_glide + 150.0 && frames_v > frames_h,
        "vertical gesture should use outer low friction ({vertical_glide}/{frames_v}), horizontal should use inner high friction ({horizontal_glide}/{frames_h})"
    );
    Ok(())
}

#[test]
fn uniform_list_forwards_touch_fling_overrides() -> Result<()> {
    let viewport = Size {
        width: px(120.0),
        height: px(120.0),
    };
    let run_list = |friction: f32| -> Result<f64> {
        let mut ui = Ui::new();
        let handle = solor::ListScrollHandle::new();
        let items: Vec<usize> = (0..300).collect();
        let view = ui.mount(component({
            let handle = handle.clone();
            move |_| {
                solor::uniform_list(items.clone(), px(20.0), move |i| {
                    div()
                        .w_full()
                        .h(px(20.0))
                        .child(solor::text(format!("{i}")))
                })
                .w(px(120.0))
                .h(px(120.0))
                .scroll_handle(&handle)
                .touch_fling_friction(friction)
            }
        }))?;
        prepare_view(&mut ui, view, viewport)?;
        let (started, _) = flick_and_measure_fling(
            &mut ui,
            view,
            viewport,
            (60.0, 110.0),
            (60.0, 90.0),
            (60.0, 50.0),
        )?;
        assert!(started);
        Ok(handle.position().expect("position").offset_px)
    };

    let low = run_list(1.2)?;
    let high = run_list(9.0)?;
    assert!(
        low > high + 150.0,
        "uniform_list should honor touch_fling_friction (low={low}, high={high})"
    );

    let mut ui = Ui::new();
    let disabled_handle = solor::ListScrollHandle::new();
    let view = ui.mount(component({
        let handle = disabled_handle.clone();
        move |_| {
            solor::uniform_list((0..100).collect::<Vec<_>>(), px(20.0), move |i| {
                div()
                    .w_full()
                    .h(px(20.0))
                    .child(solor::text(format!("{i}")))
            })
            .w(px(120.0))
            .h(px(120.0))
            .scroll_handle(&handle)
            .touch_fling(solor::TouchFlingConfig::disabled())
        }
    }))?;
    prepare_view(&mut ui, view, viewport)?;
    let (started, _) = flick_and_measure_fling(
        &mut ui,
        view,
        viewport,
        (60.0, 110.0),
        (60.0, 90.0),
        (60.0, 50.0),
    )?;
    assert!(!started);
    assert!((disabled_handle.position().expect("position").offset_px - 60.0).abs() <= 1.0);
    Ok(())
}

#[test]
fn horizontal_drag_stays_on_axis_through_release_and_fling() -> Result<()> {
    let mut ui = Ui::new();
    let outer = solor::ScrollHandle::new();
    let inner = solor::ScrollHandle::new();
    let view = ui.mount(component({
        let outer = outer.clone();
        let inner = inner.clone();
        move |_| {
            div()
                .w(px(120.))
                .h(px(120.))
                .overflow_y_scroll()
                .track_scroll(&outer)
                .child(
                    div()
                        .w(px(120.))
                        .h(px(120.))
                        .flex_shrink(0.)
                        .overflow_x_scroll()
                        .track_scroll(&inner)
                        .child(div().min_w(px(1600.)).h(px(120.)).flex_shrink(0.)),
                )
                .child(div().h(px(1000.)).flex_shrink(0.))
        }
    }))?;
    let size = Size {
        width: px(120.),
        height: px(120.),
    };
    prepare_view(&mut ui, view, size)?;
    let (started, _) =
        flick_and_measure_fling(&mut ui, view, size, (110., 110.), (75., 102.), (26., 36.))?;
    assert!(started);
    assert!(inner.metrics().unwrap().offset.x > px(84.));
    assert_eq!(outer.metrics().unwrap().offset.y, px(0.));
    Ok(())
}

#[test]
fn boundary_can_isolate_drag_and_forward_only_fling_to_a_sibling() -> Result<()> {
    use solor::pointer::ScrollPhase;
    let mut ui = Ui::new();
    let outer = solor::ScrollHandle::new();
    let source = solor::ScrollHandle::new();
    let target = solor::ScrollHandle::new();
    let view = ui.mount(component({
        let outer = outer.clone();
        let source = source.clone();
        let target = target.clone();
        move |_| {
            let sibling = target.clone();
            div()
                .w(px(240.))
                .h(px(120.))
                .overflow_y_scroll()
                .track_scroll(&outer)
                .child(
                    div()
                        .h(px(120.))
                        .flex_row()
                        .flex_shrink(0.)
                        .child(
                            div()
                                .size(px(120.))
                                .overflow_y_scroll()
                                .track_scroll(&source)
                                .on_scroll_remainder(move |_, cx| {
                                    if let ScrollPhase::Fling { velocity } = cx.phase() {
                                        assert!(velocity[1] > 0.);
                                        cx.forward_to(&sibling)?;
                                    } else {
                                        cx.stop_propagation();
                                    }
                                    Ok(())
                                })
                                .child(div().h(px(165.)).flex_shrink(0.)),
                        )
                        .child(
                            div()
                                .size(px(120.))
                                .overflow_y_scroll()
                                .track_scroll(&target)
                                .child(div().h(px(240.)).flex_shrink(0.)),
                        ),
                )
                .child(div().h(px(1000.)).flex_shrink(0.))
        }
    }))?;
    let size = Size {
        width: px(240.),
        height: px(120.),
    };
    prepare_view(&mut ui, view, size)?;
    let (started, frames) =
        flick_and_measure_fling(&mut ui, view, size, (80., 110.), (80., 70.), (80., 15.))?;
    assert!(started && frames < 300);
    assert_eq!(source.metrics().unwrap().offset.y, px(45.));
    assert_eq!(target.metrics().unwrap().offset.y, px(120.));
    assert_eq!(outer.metrics().unwrap().offset.y, px(0.));
    Ok(())
}

#[test]
fn successive_scroll_targets_share_one_remainder() -> Result<()> {
    use solor::{
        ScrollHandle,
        pointer::{PointerInput::Scroll, ScrollDelta},
    };
    let mut ui = Ui::new();
    let handles = [
        ScrollHandle::new(),
        ScrollHandle::new(),
        ScrollHandle::new(),
    ];
    let [first, second, third] = handles.clone();
    let view = ui.mount(component(move |_| {
        let column = |handle: &ScrollHandle, height| {
            div()
                .w(px(30.))
                .h(px(40.))
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(div().h(px(height)).flex_shrink(0.))
        };
        let next = column(&second, 55.);
        let last = column(&third, 90.);
        div()
            .flex_row()
            .child(column(&first, 50.).on_scroll_remainder(move |_, cx| {
                cx.forward_to(&second)?;
                cx.forward_to(&third)
            }))
            .child(next)
            .child(last)
    }))?;
    accept(&mut ui, view, 100.)?;
    ui.dispatch_pointer(
        view,
        Scroll(
            sample(1, 10., 10.),
            ScrollDelta {
                x: px(0.),
                y: px(40.),
            },
        ),
    )?;
    accept(&mut ui, view, 100.)?;
    assert_eq!(
        handles.map(|h| h.metrics().unwrap().offset.y.get()),
        [10., 15., 15.]
    );
    Ok(())
}

#[test]
fn ctrl_wheel_reaches_hit_on_scroll_without_scrolling_built_in_containers() -> Result<()> {
    use solor::{
        ScrollHandle,
        pointer::{Modifiers, PointerInput::Scroll, ScrollDelta},
    };

    let mut ui = Ui::new();
    let handle = ScrollHandle::new();
    let received = ui
        .context()
        .signal(Vec::<(Origin, ScrollDelta, bool)>::new());
    let tracked = handle.clone();
    let view = ui.mount(component(move |_| {
        div()
            .p(px(10.))
            .on_scroll(move |event, cx| {
                cx.update(received, |log| {
                    log.push((
                        event.pointer.local_position(),
                        event.delta,
                        event.pointer.sample.modifiers.control,
                    ))
                })
            })
            .child(
                div()
                    .size(px(40.))
                    .overflow_y_scroll()
                    .track_scroll(&tracked)
                    .child(div().h(px(120.)).flex_shrink(0.)),
            )
    }))?;
    accept(&mut ui, view, 80.)?;

    // Plain wheel scrolls the inner container and does not reach the outer listener.
    ui.dispatch_pointer(
        view,
        Scroll(
            sample(1, 25., 25.),
            ScrollDelta {
                x: px(0.),
                y: px(20.),
            },
        ),
    )?;
    accept(&mut ui, view, 80.)?;
    assert_eq!(handle.metrics().unwrap().offset.y, px(20.));
    assert!(ui.context().read(received)?.is_empty());

    // Ctrl+wheel bypasses built-in scrolling and reaches the ancestor on_scroll with control=true.
    let mut ctrl_sample = sample(1, 25., 25.);
    ctrl_sample.modifiers = Modifiers {
        control: true,
        ..Default::default()
    };
    let delta = ScrollDelta {
        x: px(0.),
        y: px(-12.),
    };
    ui.dispatch_pointer(view, Scroll(ctrl_sample, delta))?;
    accept(&mut ui, view, 80.)?;
    assert_eq!(handle.metrics().unwrap().offset.y, px(20.));
    assert_eq!(
        *ui.context().read(received)?,
        vec![(
            Origin {
                x: px(25.),
                y: px(25.)
            },
            delta,
            true
        )]
    );
    Ok(())
}

#[test]
fn pinch_events_deliver_local_position_relative_scale_and_bubbling() -> Result<()> {
    use solor::pointer::{PinchPhase, PointerInput::Pinch};

    let mut ui = Ui::new();
    let propagate_inner = ui.context().signal(false);
    let log = ui
        .context()
        .signal(Vec::<(&'static str, Origin, f32, PinchPhase)>::new());
    let view = ui.mount(component(move |_| {
        div()
            .p(px(10.))
            .on_pinch(move |event, cx| {
                cx.update(log, |entries| {
                    entries.push((
                        "outer",
                        event.pointer.content_position(),
                        event.scale,
                        event.phase,
                    ))
                })
            })
            .child(div().size(px(40.)).on_pinch(move |event, cx| {
                cx.update(log, |entries| {
                    entries.push((
                        "inner",
                        event.pointer.local_position(),
                        event.scale,
                        event.phase,
                    ))
                })?;
                if *cx.read(propagate_inner)? {
                    cx.propagate();
                }
                Ok(())
            }))
    }))?;
    accept(&mut ui, view, 80.)?;

    // Invalid scales must fail cleanly.
    for bad_scale in [0.0, -0.5, f32::NAN, f32::INFINITY] {
        assert!(
            ui.dispatch_pointer(
                view,
                Pinch {
                    sample: sample(1, 25., 25.),
                    scale: bad_scale,
                    phase: PinchPhase::Update,
                }
            )
            .is_err()
        );
    }

    // Inner consumes Start -> Update -> End.
    ui.dispatch_pointer(
        view,
        Pinch {
            sample: sample(1, 25., 30.),
            scale: 1.0,
            phase: PinchPhase::Start,
        },
    )?;
    ui.dispatch_pointer(
        view,
        Pinch {
            sample: sample(1, 26., 31.),
            scale: 1.25,
            phase: PinchPhase::Update,
        },
    )?;
    ui.dispatch_pointer(
        view,
        Pinch {
            sample: sample(1, 26., 31.),
            scale: 1.0,
            phase: PinchPhase::End,
        },
    )?;
    assert_eq!(
        *ui.context().read(log)?,
        vec![
            (
                "inner",
                Origin {
                    x: px(15.),
                    y: px(20.)
                },
                1.0,
                PinchPhase::Start
            ),
            (
                "inner",
                Origin {
                    x: px(16.),
                    y: px(21.)
                },
                1.25,
                PinchPhase::Update
            ),
            (
                "inner",
                Origin {
                    x: px(16.),
                    y: px(21.)
                },
                1.0,
                PinchPhase::End
            ),
        ]
    );

    // When inner propagates, pinch bubbles to outer with outer's content_position.
    ui.context().set(propagate_inner, true)?;
    ui.context().update(log, Vec::clear)?;
    ui.dispatch_pointer(
        view,
        Pinch {
            sample: sample(1, 22., 18.),
            scale: 0.8,
            phase: PinchPhase::Update,
        },
    )?;
    assert_eq!(
        *ui.context().read(log)?,
        vec![
            (
                "inner",
                Origin {
                    x: px(12.),
                    y: px(8.)
                },
                0.8,
                PinchPhase::Update
            ),
            (
                "outer",
                Origin {
                    x: px(12.),
                    y: px(8.)
                },
                0.8,
                PinchPhase::Update
            ),
        ]
    );
    Ok(())
}

#[test]
fn two_finger_touch_pinch_emits_start_update_end_and_cancels_presses() -> Result<()> {
    use solor::pointer::{
        PinchPhase,
        PointerButton::Primary,
        PointerInput::{Down, Move, Up},
        PointerKind,
    };

    let mut ui = Ui::new();
    let cancelled = ui.context().signal(0usize);
    let pinches = ui.context().signal(Vec::<(Origin, f32, PinchPhase)>::new());
    let view = ui.mount(component(move |_| {
        div()
            .w(px(120.))
            .h(px(40.))
            .on_pointer_down(|_, _| Ok(()))
            .on_pointer_cancel(move |_, cx| cx.update(cancelled, |n| *n += 1))
            .on_pinch(move |event, cx| {
                cx.update(pinches, |entries| {
                    entries.push((event.pointer.local_position(), event.scale, event.phase))
                })
            })
    }))?;
    accept(&mut ui, view, 120.)?;

    let touch = |id, x, y| PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    };

    ui.dispatch_pointer(view, Down(touch(1, 20., 20.), Primary))?;
    ui.dispatch_pointer(view, Down(touch(2, 60., 20.), Primary))?;
    ui.dispatch_pointer(view, Move(touch(2, 100., 20.)))?;
    ui.dispatch_pointer(view, Up(touch(2, 100., 20.), Primary))?;
    ui.dispatch_pointer(view, Up(touch(1, 20., 20.), Primary))?;

    assert_eq!(*ui.context().read(cancelled)?, 1);
    let entries = ui.context().read(pinches)?.clone();
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries[0],
        (
            Origin {
                x: px(40.),
                y: px(20.)
            },
            1.0,
            PinchPhase::Start
        )
    );
    assert_eq!(
        entries[1].0,
        Origin {
            x: px(60.),
            y: px(20.)
        }
    );
    assert!(
        (entries[1].1 - 2.0).abs() < 1e-4,
        "expected 2x scale, got {}",
        entries[1].1
    );
    assert_eq!(entries[1].2, PinchPhase::Update);
    assert_eq!(
        entries[2],
        (
            Origin {
                x: px(60.),
                y: px(20.)
            },
            1.0,
            PinchPhase::End
        )
    );
    Ok(())
}
