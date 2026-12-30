//! Retained navigation across layout and system Back.
use anyhow::Result;
use solor::{
    BackEdge, BackEvent, IntoElement, ListScrollHandle, ScrollAlignment, Styled, Ui, ViewId,
    component, div,
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px, uniform_list,
};
use std::{cell::RefCell, rc::Rc};

fn submit(ui: &mut Ui, view: ViewId) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(240.),
            height: px(200.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.into_pointer_frame())
}

#[test]
fn back_restores_the_list_and_its_click_targets() -> Result<()> {
    let mut ui = Ui::new();
    let stack = ui.context().navigation_stack(None::<usize>);
    let handle = ListScrollHandle::new();
    let list = handle.clone();
    let view = ui.mount(component(move |_| {
        stack.host(move |route| match *route {
            None => uniform_list(100_000usize, px(20.), move |index| {
                div()
                    .h(px(20.))
                    .on_click(move |cx| stack.push(Some(index), cx))
            })
            .scroll_handle(&list)
            .flex_1()
            .into_element(),
            Some(_) => div()
                .flex_1()
                .on_click(move |cx| stack.pop(cx))
                .into_element(),
        })
    }))?;
    submit(&mut ui, view)?;
    assert!(!ui.handles_back(view)?);
    handle.scroll_to(414, ScrollAlignment::Top);
    submit(&mut ui, view)?;
    let position = handle.position().unwrap();
    assert_eq!(position.viewport_height, px(200.));
    assert_eq!(position.first_visible_index, 414);
    let click = |ui: &mut Ui| -> Result<()> {
        let p = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Touch,
            position: Origin {
                x: px(50.),
                y: px(10.),
            },
            modifiers: Default::default(),
        };
        ui.dispatch_pointer(view, PointerInput::Down(p, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(p, PointerButton::Primary))?;
        submit(ui, view)
    };
    click(&mut ui)?;
    assert_eq!(*stack.current(&ui.context())?, Some(414));
    assert!(ui.dispatch_back(view, BackEvent::Committed)?);
    submit(&mut ui, view)?;
    assert_eq!(handle.position(), Some(position));
    click(&mut ui)?;
    assert_eq!(*stack.current(&ui.context())?, Some(414));
    click(&mut ui)?;
    assert_eq!(*stack.current(&ui.context())?, None);
    assert!(!ui.dispatch_back(view, BackEvent::Committed)?);
    Ok(())
}

#[test]
fn same_route_has_distinct_state_and_stale_back_cannot_pop_a_replacement() -> Result<()> {
    let mut ui = Ui::new();
    let stack = ui.context().navigation_stack("home");
    let mounts = Rc::new(RefCell::new(Vec::new()));
    let pages = mounts.clone();
    let view = ui.mount(component(move |_| {
        stack.host(move |_| {
            let pages = pages.clone();
            component(move |cx| {
                pages.borrow_mut().push(cx.signal(0));
                div()
            })
        })
    }))?;
    submit(&mut ui, view)?;
    for _ in 0..2 {
        stack.push("detail", &mut ui.context())?;
        submit(&mut ui, view)?;
    }
    let first = mounts.borrow()[1];
    let second = mounts.borrow()[2];
    ui.context().set(first, 42)?;
    let start = BackEvent::Started {
        edge: Some(BackEdge::Left),
    };
    ui.dispatch_back(view, start)?;
    ui.dispatch_back(view, BackEvent::Cancelled)?;
    assert_eq!(*ui.context().read(second)?, 0);
    ui.dispatch_back(view, start)?;
    stack.replace("other", &mut ui.context())?;
    submit(&mut ui, view)?;
    assert!(ui.context().read(second).is_err());
    ui.dispatch_back(view, BackEvent::Committed)?;
    assert_eq!(*stack.current(&ui.context())?, "other");
    ui.dispatch_back(view, BackEvent::Committed)?;
    submit(&mut ui, view)?;
    assert_eq!(*ui.context().read(first)?, 42);
    assert_eq!(mounts.borrow().len(), 4);
    stack.pop_to_root(&mut ui.context())?;
    submit(&mut ui, view)?;
    assert!(ui.context().read(first).is_err());
    assert!(!ui.handles_back(view)?);
    Ok(())
}

const FADE: &str = "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
        return mix(sample_first(uv), sample_second(uv), p.x);
    }";

#[test]
fn old_back_release_cannot_pop_a_page_restored_by_a_later_pop() -> Result<()> {
    use solor::{Draw, Fill, SnapshotTransitionSpec, rgb};
    use std::time::Duration;

    let mut ui = Ui::new();
    let stack = ui
        .context()
        .navigation_stack_with_transition(0x112233, |_| {
            SnapshotTransitionSpec::new(FADE, Duration::from_millis(200))
        });
    stack.push(0x778899, &mut ui.context())?;
    let view = ui.mount(component(move |_| {
        stack.host(|color| div().flex_1().bg(rgb(*color)))
    }))?;
    submit(&mut ui, view)?;
    ui.dispatch_back(
        view,
        BackEvent::Started {
            edge: Some(BackEdge::Left),
        },
    )?;
    ui.dispatch_back(view, BackEvent::Progress { progress: 0.25 })?;
    submit(&mut ui, view)?;
    stack.push(0x334455, &mut ui.context())?;
    submit(&mut ui, view)?;
    stack.pop(&mut ui.context())?;
    submit(&mut ui, view)?;
    ui.dispatch_back(view, BackEvent::Committed)?;
    for ms in [0, 300] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        submit(&mut ui, view)?;
    }
    assert_eq!(*stack.current(&ui.context())?, 0x778899);
    assert!(matches!(ui.record_frame(view)?.draws(),
        [Draw::Fill { fill: Fill::Solid(c), .. }] if *c == rgb(0x778899)));
    ui.dispatch_back(view, BackEvent::Committed)?;
    assert_eq!(*stack.current(&ui.context())?, 0x112233);
    Ok(())
}

#[test]
fn predictive_back_previews_without_popping_and_resumes_from_the_finger() -> Result<()> {
    use solor::{Draw, Fill, SnapshotTransitionSpec, rgb};
    use std::time::Duration;
    let mut ui = Ui::new();
    let stack = ui
        .context()
        .navigation_stack_with_transition(0x112233, |_| {
            SnapshotTransitionSpec::new(FADE, Duration::from_millis(400))
                .back_preview_limit(0.5)
                .easing(|t| t)
        });
    let view = ui.mount(component(move |_| {
        stack.host(|color| div().flex_1().bg(rgb(*color)))
    }))?;
    let tick = |ui: &mut Ui, ms| -> Result<()> {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        submit(ui, view)
    };
    let pair = |ui: &mut Ui, from, to, progress: f32| -> Result<()> {
        submit(ui, view)?;
        let frame = ui.record_frame(view)?;
        let [Draw::LayerPair { inputs, params, .. }] = frame.draws() else {
            panic!("expected snapshot pair: {:?}", frame.draws())
        };
        for (input, color) in inputs.iter().zip([from, to]) {
            assert!(
                matches!(&input[..], [Draw::Fill {fill: Fill::Solid(c), ..}] if *c == rgb(color)),
                "{input:?}"
            );
        }
        assert!((params[0] - progress).abs() < 0.001, "{params:?}");
        Ok(())
    };
    submit(&mut ui, view)?;
    stack.push(0x778899, &mut ui.context())?;
    pair(&mut ui, 0x112233, 0x778899, 0.)?;
    tick(&mut ui, 0)?;
    tick(&mut ui, 450)?;
    let start = BackEvent::Started {
        edge: Some(BackEdge::Right),
    };
    for (commit, interrupt) in [(false, false), (false, true), (true, false)] {
        assert!(ui.dispatch_back(view, start)?);
        if commit {
            pair(&mut ui, 0x778899, 0x112233, 0.25)?;
        }
        ui.dispatch_back(view, BackEvent::Progress { progress: 1.0 })?;
        pair(&mut ui, 0x778899, 0x112233, 0.5)?;
        assert_eq!(
            ui.context().read(stack.back_gesture())?.unwrap(),
            solor::BackGesture {
                edge: Some(BackEdge::Right),
                progress: 1.0,
                offset: None
            }
        );
        assert_eq!(stack.previous(&ui.context())?, Some(&0x112233));
        assert_eq!(*stack.current(&ui.context())?, 0x778899);
        assert!(!ui.record_frame(view)?.requests_animation_frame());
        ui.dispatch_back(
            view,
            if commit {
                BackEvent::Committed
            } else {
                BackEvent::Cancelled
            },
        )?;
        pair(&mut ui, 0x778899, 0x112233, 0.5)?;
        assert!(ui.context().read(stack.back_gesture())?.is_none());
        tick(&mut ui, 0)?;
        tick(&mut ui, 100)?;
        pair(
            &mut ui,
            0x778899,
            0x112233,
            if commit { 0.75 } else { 0.25 },
        )?;
        if interrupt {
            // Start a new gesture while the cancelled one is settling.
            continue;
        }
        tick(&mut ui, 250)?;
        let expected = if commit { 0x112233 } else { 0x778899 };
        assert_eq!(*stack.current(&ui.context())?, expected);
        let frame = ui.record_frame(view)?;
        assert!(
            matches!(frame.draws(), [Draw::Fill { fill: Fill::Solid(c), .. }] if *c == rgb(expected))
        );
        assert!(!frame.requests_animation_frame());
    }
    Ok(())
}

#[test]
fn disabling_preview_waits_for_commit_and_starts_from_the_current_page() -> Result<()> {
    use solor::{Draw, Fill, NavigationAction, SnapshotTransitionSpec, rgb};
    use std::time::Duration;
    let mut ui = Ui::new();
    let stack = ui
        .context()
        .navigation_stack_with_transition(0x112233, |action| {
            let duration = match action {
                NavigationAction::Push => Duration::ZERO,
                NavigationAction::Pop {
                    edge: Some(BackEdge::Right),
                    interactive: false,
                } => Duration::from_millis(170),
                _ => panic!("unexpected transition {action:?}"),
            };
            SnapshotTransitionSpec::new(
                "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
            return mix(sample_first(uv), sample_second(uv), p.x);
        }",
                duration,
            )
        })
        .follow_back_gesture(BackEdge::Right, false);
    let view = ui.mount(component(move |_| {
        stack.host(|color| div().flex_1().bg(rgb(*color)))
    }))?;
    submit(&mut ui, view)?;
    stack.push(0x778899, &mut ui.context())?;
    submit(&mut ui, view)?;
    for end in [BackEvent::Cancelled, BackEvent::Committed] {
        ui.dispatch_back(
            view,
            BackEvent::Started {
                edge: Some(BackEdge::Right),
            },
        )?;
        ui.dispatch_back(view, BackEvent::Progress { progress: 0.95 })?;
        submit(&mut ui, view)?;
        assert_eq!(
            ui.context().read(stack.back_gesture())?.unwrap().progress,
            0.95
        );
        assert!(
            matches!(ui.record_frame(view)?.draws(), [Draw::Fill {fill: Fill::Solid(c), ..}] if *c == rgb(0x778899))
        );
        ui.dispatch_back(view, end)?;
        submit(&mut ui, view)?;
        assert!(ui.context().read(stack.back_gesture())?.is_none());
        if end == BackEvent::Cancelled {
            assert_eq!(*stack.current(&ui.context())?, 0x778899);
            assert!(!ui.record_frame(view)?.requests_animation_frame());
        }
    }
    assert_eq!(*stack.current(&ui.context())?, 0x112233);
    let frame = ui.record_frame(view)?;
    let [Draw::LayerPair { inputs, params, .. }] = frame.draws() else {
        panic!("missing return transition: {:?}", frame.draws())
    };
    assert_eq!(params[0], 0.);
    assert!(
        matches!(&inputs[0][..], [Draw::Fill {fill: Fill::Solid(c), ..}] if *c == rgb(0x778899)),
        "{inputs:?}"
    );
    Ok(())
}

fn contact(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

#[test]
fn page_drag_tracks_the_first_move_and_reverses_without_clicking() -> Result<()> {
    use solor::{Draw, SnapshotTransitionSpec, rgb};
    use std::time::Duration;
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let stack = ui
        .context()
        .navigation_stack_with_transition(0x112233, |_| {
            SnapshotTransitionSpec::new(
                "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
                return mix(sample_first(uv), sample_second(uv), p.x);
            }",
                Duration::from_millis(250),
            )
            .with_motion_params_fn(|_, p, direction| {
                let [x, y] = direction.unwrap_or_default();
                [p, x * p, y * p, 0.]
            })
        })
        .drag_back(solor::PageDrag::default());
    stack.push(0x778899, &mut ui.context())?;
    let view = ui.mount(component(move |_| {
        stack.host(move |color| {
            div()
                .flex_1()
                .bg(rgb(*color))
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(64.))
                        .h(px(48.))
                        .on_click(move |cx| cx.update(clicks, |n| *n += 1))
                        .child(div().w_full().h_full()),
                )
        })
    }))?;
    submit(&mut ui, view)?;
    // A drag starting on a button cannot become Back after leaving it.
    let button = PointerInput::Down(contact(100., 90.), PointerButton::Primary);
    ui.dispatch_pointer(view, button)?;
    ui.dispatch_pointer(view, PointerInput::Move(contact(190., 90.)))?;
    submit(&mut ui, view)?;
    assert!(matches!(
        ui.record_frame(view)?.draws(),
        [Draw::Fill { .. }]
    ));
    ui.dispatch_pointer(
        view,
        PointerInput::Up(contact(210., 90.), PointerButton::Primary),
    )?;
    assert_eq!(*stack.current(&ui.context())?, 0x778899);
    ui.dispatch_pointer(view, button)?;
    ui.dispatch_pointer(view, PointerInput::Move(contact(106., 95.)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(contact(106., 95.), PointerButton::Primary),
    )?;
    submit(&mut ui, view)?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert!(matches!(
        ui.record_frame(view)?.draws(),
        [Draw::Fill { .. }]
    ));
    let down = PointerInput::Down(contact(100., 60.), PointerButton::Primary);
    // Once a different gesture wins the initial motion, turning right cannot steal it.
    for (x, y) in [(80., 60.), (100., 40.), (100., 80.), (116., 76.)] {
        ui.dispatch_pointer(view, down)?;
        ui.dispatch_pointer(view, PointerInput::Move(contact(x, y)))?;
        ui.dispatch_pointer(view, PointerInput::Move(contact(220., 60.)))?;
        submit(&mut ui, view)?;
        assert!(matches!(
            ui.record_frame(view)?.draws(),
            [Draw::Fill { .. }]
        ));
        ui.dispatch_pointer(
            view,
            PointerInput::Up(contact(220., 60.), PointerButton::Primary),
        )?;
        assert_eq!(*stack.current(&ui.context())?, 0x778899);
    }
    ui.dispatch_pointer(view, down)?;
    ui.dispatch_pointer(view, PointerInput::Move(contact(105., 65.)))?;
    submit(&mut ui, view)?;
    assert!(matches!(
        ui.record_frame(view)?.draws(),
        [Draw::Fill { .. }]
    ));
    for (x, y) in [
        (130., 64.),
        (120., 145.),
        (196., 50.),
        (52., 10.),
        (108., 60.),
    ] {
        ui.dispatch_pointer(view, PointerInput::Move(contact(x, y)))?;
        submit(&mut ui, view)?;
        assert_eq!(
            ui.context().read(stack.back_gesture())?.unwrap().offset,
            Some(Origin {
                x: px(x - 100.),
                y: px(y - 60.)
            })
        );
        let frame = ui.record_frame(view)?;
        let [Draw::LayerPair { params, .. }] = frame.draws() else {
            panic!("missing page preview")
        };
        assert!((params[1] - (x - 100.) / 240.).abs() < 0.001);
        assert!((params[2] - (y - 60.) / 200.).abs() < 0.001);
        assert_eq!(*stack.current(&ui.context())?, 0x778899);
    }
    ui.dispatch_pointer(
        view,
        PointerInput::Up(contact(108., 60.), PointerButton::Primary),
    )?;
    assert!(ui.context().read(stack.back_gesture())?.is_none());
    for ms in [0, 300] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        submit(&mut ui, view)?;
    }
    assert_eq!(*stack.current(&ui.context())?, 0x778899);
    ui.dispatch_pointer(view, down)?;
    ui.dispatch_pointer(view, PointerInput::Move(contact(205., 90.)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(contact(205., 90.), PointerButton::Primary),
    )?;
    assert_eq!(*stack.current(&ui.context())?, 0x112233);
    assert_eq!(*ui.context().read(clicks)?, 1);
    Ok(())
}

#[test]
fn page_swipe_respects_scroll_axes_and_does_not_double_pop_on_system_back() -> Result<()> {
    use solor::ScrollHandle;
    let mut ui = Ui::new();
    let stack = ui
        .context()
        .navigation_stack(0)
        .drag_back(solor::PageDrag::Free);
    stack.push(1, &mut ui.context())?;
    stack.push(2, &mut ui.context())?;
    let scroll = ScrollHandle::new();
    let track = scroll.clone();
    let horizontal = ScrollHandle::new();
    let horizontal_track = horizontal.clone();
    let view = ui.mount(component(move |_| {
        stack.host(move |&route| {
            let mut page = div().flex_1().flex_col().items_stretch();
            if route == 2 {
                page = page
                    .child(
                        div()
                            .h(px(60.))
                            .overflow_x_scroll()
                            .track_scroll(&horizontal_track)
                            .child(div().min_w(px(500.)).h(px(40.)).flex_shrink(0.)),
                    )
                    .child(div().h(px(40.)).flex_shrink(0.))
                    .child(
                        div()
                            .flex_1()
                            .overflow_y_scroll()
                            .track_scroll(&track)
                            .child(div().h(px(600.)).flex_shrink(0.)),
                    );
            }
            page
        })
    }))?;
    submit(&mut ui, view)?;
    assert!(horizontal.metrics().unwrap().max_offset.width.get() > 0.);
    for (x, y, end_x, end_y) in [
        (90., 30., 215., 30.),
        (190., 30., 40., 30.),
        (90., 160., 98., 110.),
    ] {
        ui.dispatch_pointer(
            view,
            PointerInput::Down(contact(x, y), PointerButton::Primary),
        )?;
        ui.dispatch_pointer(view, PointerInput::Move(contact(end_x, end_y)))?;
        ui.dispatch_pointer(
            view,
            PointerInput::Up(contact(end_x, end_y), PointerButton::Primary),
        )?;
        submit(&mut ui, view)?;
        assert_eq!(*stack.current(&ui.context())?, 2);
    }
    assert!(scroll.metrics().unwrap().offset.y.get() > 0.);
    assert!(horizontal.metrics().unwrap().offset.x.get() > 0.);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(contact(90., 160.), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(contact(210., 160.)))?;
    ui.dispatch_back(view, BackEvent::Committed)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(contact(210., 160.), PointerButton::Primary),
    )?;
    assert_eq!(*stack.current(&ui.context())?, 1);
    Ok(())
}

#[test]
fn right_swipe_can_take_a_list_row_or_a_yielded_pan_but_never_a_claimed_pan() -> Result<()> {
    use solor::{
        PageDrag,
        pointer::{TouchPanPhase, TouchPanResponse},
    };
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let stack = ui.context().navigation_stack(0).drag_back(PageDrag::Right);
    stack.push(1, &mut ui.context())?;
    stack.push(2, &mut ui.context())?;
    let view = ui.mount(component(move |_| {
        stack.host(move |&route| match route {
            2 => uniform_list(1000usize, px(40.), move |_| {
                div()
                    .h(px(40.))
                    .on_click(move |cx| cx.update(clicks, |n| *n += 1))
            })
            .flex_1()
            .into_element(),
            _ => div()
                .flex_1()
                .on_touch_pan(|event, _| {
                    Ok(match event.phase {
                        TouchPanPhase::Start => TouchPanResponse::Pending,
                        TouchPanPhase::Move
                            if event.delta.y.get().abs() > event.delta.x.get().abs() =>
                        {
                            TouchPanResponse::Claim
                        }
                        _ => TouchPanResponse::Ignore,
                    })
                })
                .into_element(),
        })
    }))?;
    let drag = |ui: &mut Ui, path: &[(f32, f32)]| -> Result<()> {
        submit(ui, view)?;
        let mut last = contact(40., 60.);
        ui.dispatch_pointer(view, PointerInput::Down(last, PointerButton::Primary))?;
        for &(x, y) in path {
            last = contact(x, y);
            ui.dispatch_pointer(view, PointerInput::Move(last))?;
        }
        ui.dispatch_pointer(view, PointerInput::Up(last, PointerButton::Primary))?;
        Ok(())
    };
    drag(&mut ui, &[])?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    drag(&mut ui, &[(180., 60.)])?;
    assert_eq!(*stack.current(&ui.context())?, 1);
    assert_eq!(*ui.context().read(clicks)?, 1);
    drag(&mut ui, &[(42., 120.), (180., 120.)])?;
    assert_eq!(*stack.current(&ui.context())?, 1);
    drag(&mut ui, &[(180., 60.)])?;
    assert_eq!(*stack.current(&ui.context())?, 0);
    Ok(())
}

#[test]
fn predictive_back_restarted_while_layout_is_pending_defers_capture_without_crashing() -> Result<()>
{
    use solor::{Draw, Fill, SnapshotTransitionSpec, rgb};
    use std::time::Duration;

    let mut ui = Ui::new();
    let stack = ui
        .context()
        .navigation_stack_with_transition(0x112233, |_| {
            SnapshotTransitionSpec::new(FADE, Duration::from_millis(400))
                .back_preview_limit(0.5)
                .easing(|t| t)
        });
    stack.push(0x778899, &mut ui.context())?;
    let view = ui.mount(component(move |_| {
        stack.host(|color| div().flex_1().bg(rgb(*color)))
    }))?;
    submit(&mut ui, view)?;

    // Start from left, cancel at progress 0 (rollback runs immediately and marks layout pending),
    // then immediately start from right before any layout pass runs.
    assert!(ui.dispatch_back(
        view,
        BackEvent::Started {
            edge: Some(BackEdge::Left),
        },
    )?);
    assert!(ui.dispatch_back(view, BackEvent::Cancelled)?);
    assert!(ui.dispatch_back(
        view,
        BackEvent::Started {
            edge: Some(BackEdge::Right),
        },
    )?);
    assert!(ui.dispatch_back(view, BackEvent::Progress { progress: 0.4 })?);
    assert_eq!(*stack.current(&ui.context())?, 0x778899);

    submit(&mut ui, view)?;
    let frame = ui.record_frame(view)?;
    let [Draw::LayerPair { inputs, params, .. }] = frame.draws() else {
        panic!("expected deferred snapshot pair: {:?}", frame.draws())
    };
    assert!(
        matches!(&inputs[0][..], [Draw::Fill { fill: Fill::Solid(c), .. }] if *c == rgb(0x778899)),
        "{inputs:?}"
    );
    assert!(
        matches!(&inputs[1][..], [Draw::Fill { fill: Fill::Solid(c), .. }] if *c == rgb(0x112233)),
        "{inputs:?}"
    );
    assert!((params[0] - 0.2).abs() < 0.001, "{params:?}");
    Ok(())
}

#[test]
fn predictive_back_cancelled_or_committed_while_waiting_for_layout_does_not_leak_capture()
-> Result<()> {
    use solor::{Draw, Fill, SnapshotTransitionSpec, rgb};
    use std::time::Duration;

    let mut ui = Ui::new();
    let stack = ui
        .context()
        .navigation_stack_with_transition(0x112233, |_| {
            SnapshotTransitionSpec::new(FADE, Duration::from_millis(400))
                .back_preview_limit(0.5)
                .easing(|t| t)
        });
    stack.push(0x778899, &mut ui.context())?;
    let view = ui.mount(component(move |_| {
        stack.host(|color| div().flex_1().bg(rgb(*color)))
    }))?;
    submit(&mut ui, view)?;

    // Leave layout pending, queue an interactive Back capture, then cancel before layout runs.
    ui.dispatch_back(
        view,
        BackEvent::Started {
            edge: Some(BackEdge::Left),
        },
    )?;
    ui.dispatch_back(view, BackEvent::Cancelled)?;
    ui.dispatch_back(
        view,
        BackEvent::Started {
            edge: Some(BackEdge::Right),
        },
    )?;
    ui.dispatch_back(view, BackEvent::Cancelled)?;
    submit(&mut ui, view)?;
    assert_eq!(*stack.current(&ui.context())?, 0x778899);
    assert!(
        matches!(ui.record_frame(view)?.draws(), [Draw::Fill { fill: Fill::Solid(c), .. }] if *c == rgb(0x778899))
    );

    // Repeat and commit before layout runs: page must pop cleanly and animate without crashing.
    ui.dispatch_back(
        view,
        BackEvent::Started {
            edge: Some(BackEdge::Left),
        },
    )?;
    ui.dispatch_back(view, BackEvent::Cancelled)?;
    ui.dispatch_back(
        view,
        BackEvent::Started {
            edge: Some(BackEdge::Right),
        },
    )?;
    ui.dispatch_back(view, BackEvent::Committed)?;
    assert_eq!(*stack.current(&ui.context())?, 0x112233);
    submit(&mut ui, view)?;
    let frame = ui.record_frame(view)?;
    assert!(
        matches!(frame.draws(), [Draw::LayerPair { .. }]),
        "expected pop transition pair: {:?}",
        frame.draws()
    );
    Ok(())
}

#[test]
fn page_back_handler_stays_active_during_committed_transition_while_touches_stay_inert()
-> Result<()> {
    use solor::{SnapshotTransitionSpec, rgb};
    use std::time::Duration;

    let mut ui = Ui::new();
    let editor_backs = ui.context().signal(0usize);
    let editor_clicks = ui.context().signal(0usize);
    let stack = ui
        .context()
        .navigation_stack_with_transition("editor", |_| {
            SnapshotTransitionSpec::new(FADE, Duration::from_millis(400)).easing(|t| t)
        });
    stack.push("settings", &mut ui.context())?;
    let view = ui.mount(component(move |_| {
        stack.host(move |route| match *route {
            "editor" => div()
                .flex_1()
                .bg(rgb(0x112233))
                .on_back(true, move |event, cx| {
                    if event == BackEvent::Committed {
                        cx.update(editor_backs, |n| *n += 1)?;
                    }
                    Ok(())
                })
                .child(
                    div()
                        .w(px(100.))
                        .h(px(100.))
                        .on_click(move |cx| cx.update(editor_clicks, |n| *n += 1)),
                )
                .into_element(),
            _ => div().flex_1().bg(rgb(0x778899)).into_element(),
        })
    }))?;
    submit(&mut ui, view)?;

    // Predictive back preview on Settings must NOT let Editor's `.on_back` steal or cancel it.
    assert!(ui.dispatch_back(
        view,
        BackEvent::Started {
            edge: Some(BackEdge::Left),
        },
    )?);
    submit(&mut ui, view)?;
    assert!(ui.dispatch_back(view, BackEvent::Progress { progress: 0.5 })?);
    submit(&mut ui, view)?;
    assert_eq!(
        ui.context().read(stack.back_gesture())?.map(|g| g.progress),
        Some(0.5)
    );
    assert_eq!(*ui.context().read(editor_backs)?, 0);

    // Commit Settings -> Editor: pop transition is now actively animating, stack is at root,
    // yet Editor's `.on_back` must remain active so Android keeps Back interception enabled.
    assert!(ui.dispatch_back(view, BackEvent::Committed)?);
    assert_eq!(*stack.current(&ui.context())?, "editor");
    assert!(ui.handles_back(view)?);
    submit(&mut ui, view)?;
    assert!(ui.handles_back(view)?);

    // Ordinary touch clicks inside the animating page must remain isolated (`inert`).
    let tap = contact(40., 40.);
    ui.dispatch_pointer(view, PointerInput::Down(tap, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(tap, PointerButton::Primary))?;
    submit(&mut ui, view)?;
    assert_eq!(*ui.context().read(editor_clicks)?, 0);

    // A second Back event during the transition reaches Editor instead of falling through to Host.
    assert!(ui.dispatch_back(view, BackEvent::Committed)?);
    assert_eq!(*ui.context().read(editor_backs)?, 1);

    // Once the transition finishes, clicks on Editor work again.
    for ms in [0, 500] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        submit(&mut ui, view)?;
    }
    ui.dispatch_pointer(view, PointerInput::Down(tap, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(tap, PointerButton::Primary))?;
    submit(&mut ui, view)?;
    assert_eq!(*ui.context().read(editor_clicks)?, 1);
    Ok(())
}
