//! Host frame opportunities belong to visible nodes in the accepted snapshot.
use anyhow::Result;
use solor::{RefreshMode, Styled, Ui, component, div, layout::Size, px};
use std::{cell::Cell, rc::Rc, time::Duration};

#[test]
fn a_container_without_draw_commands_can_switch_refresh_modes() -> Result<()> {
    let mut ui = Ui::new();
    let mode = ui.context().signal(RefreshMode::OnDemand);
    let view = ui.mount(component(move |_| div().child(div().refresh_mode(mode))))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(40.0),
            height: px(40.0),
        },
    )?;

    for requested in [
        RefreshMode::OnDemand,
        RefreshMode::Continuous,
        RefreshMode::OnDemand,
    ] {
        ui.context().set(mode, requested)?;
        ui.flush()?;
        for _ in 0..3 {
            let frame = ui.record_frame(view)?;
            assert_eq!(
                frame.requests_animation_frame(),
                requested == RefreshMode::Continuous
            );
            let (draws, pointer) = frame.into_parts();
            assert!(draws.is_empty());
            ui.accept_pointer_frame(pointer)?;
        }
    }
    Ok(())
}

#[test]
fn frame_listeners_require_acceptance_and_retire_with_the_mount() -> Result<()> {
    let calls = Rc::new(Cell::new(0));
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let visible = ui.context().signal(true);
    let view = ui.mount(component(|_| {
        div().child_when(open, {
            let calls = calls.clone();
            move || {
                let calls = calls.clone();
                div().visible_when(visible).on_frame(move |_, _| {
                    calls.set(calls.get() + 1);
                    Ok(())
                })
            }
        })
    }))?;
    let accept = |ui: &mut Ui, active| -> Result<()> {
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(40.0),
                height: px(40.0),
            },
        )?;
        let frame = ui.record_frame(view)?;
        assert_eq!(frame.requests_animation_frame(), active);
        ui.accept_pointer_frame(frame.into_pointer_frame())
    };
    ui.dispatch_frame(view, Duration::ZERO)?;
    assert_eq!(calls.get(), 0);
    accept(&mut ui, true)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    assert_eq!(calls.get(), 1);
    ui.context().set(visible, false)?;
    accept(&mut ui, false)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    assert_eq!(calls.get(), 1);
    ui.context().set(visible, true)?;
    accept(&mut ui, true)?;
    ui.context().set(open, false)?;
    ui.flush()?;
    ui.context().set(open, true)?;
    ui.flush()?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    assert_eq!(calls.get(), 1);
    accept(&mut ui, true)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    assert_eq!(calls.get(), 2);
    Ok(())
}

#[test]
fn frame_gate_wakes_an_idle_view_and_preserves_the_callback_across_pauses() -> Result<()> {
    let mut ui = Ui::new();
    let running = ui.context().signal(false);
    let count = ui.context().signal(0);
    let view = ui.mount(component(move |_| {
        let mut ticks = 0;
        div().on_frame_when(running, move |_, cx| {
            ticks += 1;
            cx.set(count, ticks)
        })
    }))?;
    let size = Size {
        width: px(40.0),
        height: px(40.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let submit = |ui: &mut Ui, running| -> Result<()> {
        let frame = ui.record_frame(view)?;
        assert_eq!(frame.requests_animation_frame(), running);
        ui.accept_pointer_frame(frame.into_pointer_frame())
    };
    submit(&mut ui, false)?;
    for expected in 1..=2 {
        ui.context().set(running, true)?;
        assert!(ui.has_pending_bindings());
        ui.flush()?;
        assert_eq!(ui.layout(view, size)?, 0);
        submit(&mut ui, true)?;
        ui.dispatch_frame(view, Duration::ZERO)?;
        assert_eq!(*ui.context().read(count)?, expected);

        ui.context().set(running, false)?;
        // An opportunity from the last submission can arrive before the pause is presented.
        ui.dispatch_frame(view, Duration::ZERO)?;
        assert_eq!(*ui.context().read(count)?, expected);
        submit(&mut ui, false)?;
    }
    ui.unmount(view)?;
    ui.context().set(running, true)?;
    assert!(!ui.has_pending_bindings());
    Ok(())
}

#[test]
fn hidden_frame_listener_does_not_request_animation_frame() -> Result<()> {
    let mut ui = Ui::new();
    let visible = ui.context().signal(true);
    let running = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        div()
            .visible_when(visible)
            .on_frame_when(running, |_, _| Ok(()))
    }))?;
    let size = Size {
        width: px(40.0),
        height: px(40.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let active = ui.record_frame(view)?;
    assert!(active.requests_animation_frame());
    ui.accept_pointer_frame(active.into_pointer_frame())?;

    ui.context().set(visible, false)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let hidden = ui.record_frame(view)?;
    assert!(
        !hidden.requests_animation_frame(),
        "hidden node must not keep requesting animation frames"
    );
    Ok(())
}

#[test]
fn hidden_keyed_children_stops_redrawing_and_syncs_when_shown() -> Result<()> {
    use solor::{
        Draw, Fill, rgb,
        style::{Display, Property},
    };

    let mut ui = Ui::new();
    let display = ui.context().signal(Display::None);
    let count = ui.context().signal(1usize);
    let view = ui.mount(component(move |_| {
        div()
            .display(Property::from_signal(display, |&d| d))
            .child(div().keyed_children(count, |i| div().h(px(10.0)).bg(rgb(0x112230 + i as u32))))
    }))?;
    let size = Size {
        width: px(80.0),
        height: px(80.0),
    };

    for _ in 0..4 {
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        assert!(frame.draws().is_empty());
        assert!(!frame.requests_animation_frame());
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        assert!(
            ui.next_redraw(view).is_none(),
            "hidden keyed_children must not schedule continuous redraws"
        );
    }

    // Updates arriving while hidden stay deferred without spinning idle redraws.
    ui.context().set(count, 3usize)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let still_hidden = ui.record_frame(view)?;
    assert!(still_hidden.draws().is_empty());
    ui.accept_pointer_frame(still_hidden.into_pointer_frame())?;
    assert!(ui.next_redraw(view).is_none());

    // Re-showing reconciles the deferred keyed children immediately and settles to idle.
    ui.context().set(display, Display::Block)?;
    assert!(ui.next_redraw(view).is_some());
    ui.flush()?;
    ui.layout(view, size)?;
    let shown = ui.record_frame(view)?;
    let row_fills = shown
        .draws()
        .iter()
        .filter(|draw| {
            matches!(
                draw,
                Draw::Fill {
                    fill: Fill::Solid(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(row_fills, 3);
    assert!(!shown.requests_animation_frame());
    ui.accept_pointer_frame(shown.into_pointer_frame())?;
    assert!(ui.next_redraw(view).is_none());
    Ok(())
}

#[test]
fn hidden_tracked_scroll_defers_pending_request_without_idle_redraw() -> Result<()> {
    use solor::{
        ScrollHandle,
        layout::Origin,
        style::{Display, Property},
    };

    let mut ui = Ui::new();
    let display = ui.context().signal(Display::None);
    let handle = ScrollHandle::new();
    let tracked = handle.clone();
    let view = ui.mount(component(move |_| {
        div().display(Property::from_signal(display, |&d| d)).child(
            div()
                .w(px(60.0))
                .h(px(40.0))
                .overflow_y_scroll()
                .track_scroll(&tracked)
                .child(div().h(px(200.0))),
        )
    }))?;
    let size = Size {
        width: px(80.0),
        height: px(80.0),
    };

    handle.scroll_to_offset(Origin {
        x: px(0.0),
        y: px(50.0),
    })?;
    ui.flush()?;
    ui.layout(view, size)?;
    let hidden = ui.record_frame(view)?;
    ui.accept_pointer_frame(hidden.into_pointer_frame())?;
    assert!(handle.metrics().is_none());
    assert!(
        ui.next_redraw(view).is_none(),
        "hidden scroll container must not spin next_redraw"
    );

    ui.context().set(display, Display::Block)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let shown = ui.record_frame(view)?;
    ui.accept_pointer_frame(shown.into_pointer_frame())?;
    assert_eq!(
        handle.metrics().map(|m| m.offset.y),
        Some(px(50.0)),
        "pending scroll request should apply once shown"
    );
    assert!(ui.next_redraw(view).is_none());
    Ok(())
}

#[test]
fn opaque_fullscreen_overlay_culls_occluded_draws_and_restores_when_translucent() -> Result<()> {
    use solor::{
        Draw, Fill,
        raster::{Clip, DeviceSize, RasterScale, visible_draw_start},
        rgb, rgba,
        style::Property,
    };

    let mut ui = Ui::new();
    let overlay_color = ui.context().signal(rgb(0x101820));
    let badge_color = ui.context().signal(rgb(0x33aa55));
    let view = ui.mount(component(move |_| {
        let mut editor = div().w_full().h_full().flex_col();
        for i in 0..20u32 {
            editor = editor.child(div().w(px(20.0)).h(px(4.0)).bg(rgb(0x200000 + i)));
        }
        div().relative().w_full().h_full().child(editor).child(
            div()
                .absolute()
                .inset(px(0.0))
                .bg(Property::from_signal(overlay_color, |&c| c))
                .child(
                    div()
                        .w(px(16.0))
                        .h(px(8.0))
                        .bg(Property::from_signal(badge_color, |&c| c)),
                ),
        )
    }))?;
    let size = Size {
        width: px(100.0),
        height: px(100.0),
    };
    let canvas = Clip::canvas(DeviceSize {
        width: 100,
        height: 100,
    });

    // Frame 1 & 2 warm FixedCommands; renderer-level visible_draw_start already culls all 20 editor rows.
    ui.flush()?;
    ui.layout(view, size)?;
    let frame1 = ui.record_frame(view)?;
    assert_eq!(frame1.draws().len(), 22);
    assert_eq!(
        visible_draw_start(frame1.draws(), RasterScale::ONE, canvas),
        20
    );
    ui.accept_pointer_frame(frame1.into_pointer_frame())?;

    ui.layout(view, size)?;
    let frame2 = ui.record_frame(view)?;
    assert_eq!(frame2.draws().len(), 22);
    ui.accept_pointer_frame(frame2.into_pointer_frame())?;

    // Frame 3 uses cached FixedCommands and skips replaying all 20 occluded editor nodes.
    ui.context().set(badge_color, rgb(0x44bb66))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame3 = ui.record_frame(view)?;
    assert_eq!(frame3.draws().len(), 2);
    assert!(matches!(
        &frame3.draws()[0],
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == rgb(0x101820)
    ));
    ui.accept_pointer_frame(frame3.into_pointer_frame())?;

    // Switching the overlay to translucent immediately restores all 20 editor draws.
    ui.context().set(overlay_color, rgba(0x10182080))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let translucent = ui.record_frame(view)?;
    assert_eq!(translucent.draws().len(), 22);
    assert_eq!(
        visible_draw_start(translucent.draws(), RasterScale::ONE, canvas),
        0
    );
    Ok(())
}

#[test]
fn visible_draw_start_respects_corners_fractional_scale_and_groups() -> Result<()> {
    use solor::{
        BlendMode, Draw, Fill,
        layout::Origin,
        raster::{Clip, DeviceSize, RasterScale, visible_draw_start},
        rgb,
        style::Corners,
    };

    let solid = |origin: Origin, size: Size, corner_radii: Corners<_>| Draw::Fill {
        clip: None,
        origin,
        size,
        fill: Fill::Solid(rgb(0x222222)),
        corner_radii,
        corner_curve: Default::default(),
    };
    let full_size = Size {
        width: px(100.0),
        height: px(100.0),
    };
    let target = Clip::canvas(DeviceSize {
        width: 100,
        height: 100,
    });

    // Rounded corners cannot occlude full target.
    let rounded = [
        solid(Origin::default(), full_size, Corners::default()),
        solid(Origin::default(), full_size, Corners::all(px(4.0))),
    ];
    assert_eq!(visible_draw_start(&rounded, RasterScale::ONE, target), 0);

    // Subpixel shortage at fractional scale (100.4 * 1.5 = 150.6 < 151) must not cull.
    let fractional_target = Clip::canvas(DeviceSize {
        width: 151,
        height: 150,
    });
    let short = [
        solid(Origin::default(), full_size, Corners::default()),
        solid(
            Origin::default(),
            Size {
                width: px(100.4),
                height: px(100.0),
            },
            Corners::default(),
        ),
    ];
    assert_eq!(
        visible_draw_start(&short, RasterScale(1.5), fractional_target),
        0
    );

    // Opaque normal group occludes earlier draws, unless a later DestinationOut punches a hole.
    let opaque_group = [
        solid(Origin::default(), full_size, Corners::default()),
        Draw::Group {
            clip: None,
            transform: None,
            alpha: 255,
            gradient_map: None,
            blend_mode: BlendMode::Normal,
            draws: vec![solid(Origin::default(), full_size, Corners::default())],
        },
    ];
    assert_eq!(
        visible_draw_start(&opaque_group, RasterScale::ONE, target),
        1
    );

    let punched_group = [
        solid(Origin::default(), full_size, Corners::default()),
        Draw::Group {
            clip: None,
            transform: None,
            alpha: 255,
            gradient_map: None,
            blend_mode: BlendMode::Normal,
            draws: vec![
                solid(Origin::default(), full_size, Corners::default()),
                Draw::Group {
                    clip: None,
                    transform: None,
                    alpha: 255,
                    gradient_map: None,
                    blend_mode: BlendMode::DestinationOut,
                    draws: vec![solid(
                        Origin::default(),
                        Size {
                            width: px(10.0),
                            height: px(10.0),
                        },
                        Corners::default(),
                    )],
                },
            ],
        },
    ];
    assert_eq!(
        visible_draw_start(&punched_group, RasterScale::ONE, target),
        0
    );
    Ok(())
}
