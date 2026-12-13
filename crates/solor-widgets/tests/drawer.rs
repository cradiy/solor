//! Integration tests for [`Drawer`] / sheet overlays across all sides, modal/non-modal modes,
//! edge resizing, focus handling, and Enter confirmation.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, NodeId, Styled, Transform2D, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Edges, Size},
    platform::{SurfaceRect, WindowInsets},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticNodeId},
    text::TextInputState,
};
use solor_widgets::{Button, ControlSize, Drawer, DrawerSide, TextInput, provide_window_insets};

fn touch_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_down(key: Key) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

fn find_nodes_by_role(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<NodeId>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![tree.root];
    while let Some(id) = stack.pop() {
        let Some(sem) = tree.nodes.get(&id) else {
            continue;
        };
        if sem.role == role
            && let SemanticNodeId::Element(node) = id
        {
            out.push(node);
        }
        for &child in sem.children.iter().rev() {
            stack.push(child);
        }
    }
    Ok(out)
}

fn find_button_bounds(ui: &Ui, view: ViewId, label: &str) -> Result<SurfaceRect> {
    let tree = ui.semantic_tree(view)?;
    let node = tree
        .nodes
        .values()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(label))
        .expect("matching semantic button");
    Ok(node.bounds.expect("laid-out button bounds"))
}

fn find_drawer_bounds(ui: &Ui, view: ViewId, label: &str) -> Result<SurfaceRect> {
    let tree = ui.semantic_tree(view)?;
    let node = tree
        .nodes
        .values()
        .find(|n| n.role == Role::Dialog && n.label.as_deref() == Some(label))
        .expect("matching drawer semantic node");
    Ok(node.bounds.expect("laid-out drawer bounds"))
}

#[test]
fn drawer_sizes_and_custom_style_callbacks() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let view = ui.mount(component(move |_cx| {
        div().w(px(800.0)).h(px(600.0)).child(
            Drawer::new(open)
                .variant("wide")
                .size(ControlSize::Lg)
                .title("Wide Sheet")
                .style_with(|s| {
                    s.title_weight = 700;
                })
                .transition_duration(Duration::ZERO),
        )
    }))?;

    accept(&mut ui, view, 800.0, 600.0)?;
    let rect = find_drawer_bounds(&ui, view, "Wide Sheet")?;
    assert!(rect.size.width >= px(500.0));
    assert!((rect.size.height.get() - 600.0).abs() < 0.5);

    Ok(())
}

#[test]
fn drawer_all_four_sides_geometry_and_floating_variant() -> Result<()> {
    for (side, expected) in [
        (DrawerSide::Right, (500.0, 0.0, 300.0, 600.0)),
        (DrawerSide::Left, (0.0, 0.0, 300.0, 600.0)),
        (DrawerSide::Top, (0.0, 0.0, 800.0, 220.0)),
        (DrawerSide::Bottom, (0.0, 380.0, 800.0, 220.0)),
    ] {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let ext = if side == DrawerSide::Right || side == DrawerSide::Left {
            px(300.0)
        } else {
            px(220.0)
        };
        let view = ui.mount(component(move |_| {
            div().w(px(800.0)).h(px(600.0)).child(
                Drawer::new(open)
                    .side(side)
                    .extent(ext)
                    .title("Side Drawer")
                    .transition_duration(Duration::ZERO),
            )
        }))?;
        accept(&mut ui, view, 800.0, 600.0)?;
        let r = find_drawer_bounds(&ui, view, "Side Drawer")?;
        assert!(
            (r.origin.x.get() - expected.0).abs() < 0.5
                && (r.origin.y.get() - expected.1).abs() < 0.5
                && (r.size.width.get() - expected.2).abs() < 0.5
                && (r.size.height.get() - expected.3).abs() < 0.5,
            "unexpected geometry for {side:?}: got {r:?}, expected {expected:?}",
        );
    }

    // Floating variant insets drawer 12px from viewport edges.
    let mut fl_ui = Ui::new();
    let fl_open = fl_ui.context().signal(true);
    let fl_view = fl_ui.mount(component(move |_| {
        div().w(px(800.0)).h(px(600.0)).child(
            Drawer::new(fl_open)
                .side(DrawerSide::Right)
                .variant("floating")
                .extent(px(340.0))
                .title("Floating Sheet")
                .transition_duration(Duration::ZERO),
        )
    }))?;
    accept(&mut fl_ui, fl_view, 800.0, 600.0)?;
    let r = find_drawer_bounds(&fl_ui, fl_view, "Floating Sheet")?;
    assert!((r.origin.x.get() - (800.0 - 12.0 - 340.0)).abs() < 0.5);
    assert!((r.origin.y.get() - 12.0).abs() < 0.5);
    assert!((r.size.height.get() - (600.0 - 24.0)).abs() < 0.5);

    Ok(())
}

#[test]
fn drawer_modal_focus_trap_escape_backdrop_close_enter_and_auto_focus() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let bg_clicks = ui.context().signal(0usize);
    let saves = ui.context().signal(0usize);
    let closes = ui.context().signal(0usize);
    let query_state = ui.context().signal(TextInputState::new("initial"));

    let view = ui.mount(component(move |_| {
        div()
            .w(px(760.0))
            .h(px(540.0))
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(Button::new("Open Sheet").on_press(move |cx| cx.set(open, true)))
            .child(
                Button::new("Background Action")
                    .on_press(move |cx| cx.update_in_place(bg_clicks, |n| *n += 1)),
            )
            .child(
                Drawer::new(open)
                    .side(DrawerSide::Right)
                    .extent(px(360.0))
                    .title("Inspector")
                    .description("Drawer focus and Enter confirmation")
                    .transition_duration(Duration::ZERO)
                    .on_close(move |cx| cx.update_in_place(closes, |n| *n += 1))
                    .body(move || {
                        TextInput::new(query_state)
                            .accessible_label("Query")
                            .auto_focus(true)
                    })
                    .footer(move || {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Button::new("Cancel").on_press(move |cx| cx.set(open, false)))
                            .child(Button::new("Apply").variant("primary").on_press(move |cx| {
                                cx.update_in_place(saves, |n| *n += 1)?;
                                cx.set(open, false)
                            }))
                    }),
            )
    }))?;

    accept(&mut ui, view, 760.0, 540.0)?;
    let open_btn = find_nodes_by_role(&ui, view, Role::Button)?[0];
    let bg_rect = find_button_bounds(&ui, view, "Background Action")?;
    ui.focus(view, open_btn)?;

    // Open drawer -> TextInput with auto_focus(true) receives focus directly; Tab never escapes.
    ui.context().set(open, true)?;
    accept(&mut ui, view, 760.0, 540.0)?;
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    assert_eq!(ui.focused(view)?, Some(input_node));
    for _ in 0..5 {
        let next = ui.focus_next(view)?.expect("trapped focus");
        assert_ne!(next, open_btn);
    }

    // Pressing Enter inside TextInput triggers primary "Apply" button and restores focus.
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 760.0, 540.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 760.0, 540.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(saves)?, 1);
    assert_eq!(ui.focused(view)?, Some(open_btn));

    // Reopen, click backdrop scrim over Background Action -> closes without clicking background button.
    ui.context().set(open, true)?;
    accept(&mut ui, view, 760.0, 540.0)?;
    let scrim_click = mouse_sample(
        1,
        bg_rect.origin.x.get() + 10.0,
        bg_rect.origin.y.get() + 10.0,
    );
    ui.dispatch_pointer(view, Down(scrim_click, Primary))?;
    ui.dispatch_pointer(view, Up(scrim_click, Primary))?;
    accept(&mut ui, view, 760.0, 540.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(bg_clicks)?, 0);
    assert_eq!(*ui.context().read(closes)?, 1);
    assert_eq!(ui.focused(view)?, Some(open_btn));

    // Reopen and dismiss via Escape -> closes and restores focus.
    ui.context().set(open, true)?;
    accept(&mut ui, view, 760.0, 540.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 760.0, 540.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(closes)?, 2);

    // Explicitly disabling confirm_on_enter(false) suppresses Enter submission.
    let mut oo_ui = Ui::new();
    let oo_open = oo_ui.context().signal(true);
    let oo_saves = oo_ui.context().signal(0usize);
    let oo_view = oo_ui.mount(component(move |_| {
        div().w(px(760.0)).h(px(540.0)).child(
            Drawer::new(oo_open)
                .title("Locked Enter")
                .confirm_on_enter(false)
                .transition_duration(Duration::ZERO)
                .footer(move || {
                    Button::new("Save").variant("primary").on_press(move |cx| {
                        cx.update_in_place(oo_saves, |n| *n += 1)?;
                        cx.set(oo_open, false)
                    })
                }),
        )
    }))?;
    accept(&mut oo_ui, oo_view, 760.0, 540.0)?;
    oo_ui.dispatch_key(oo_view, &key_down(Key::Enter))?;
    accept(&mut oo_ui, oo_view, 760.0, 540.0)?;
    assert!(*oo_ui.context().read(oo_open)?);
    assert_eq!(*oo_ui.context().read(oo_saves)?, 0);

    Ok(())
}

#[test]
fn drawer_non_modal_allows_background_interaction_and_optional_outside_dismiss() -> Result<()> {
    // Case 1: modal(false) + close_on_backdrop(false) lets clicks pass straight through to background UI.
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let bg_clicks = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(760.0))
            .h(px(540.0))
            .p(px(20.0))
            .child(
                Button::new("Canvas Tool")
                    .on_press(move |cx| cx.update_in_place(bg_clicks, |n| *n += 1)),
            )
            .child(
                Drawer::new(open)
                    .side(DrawerSide::Right)
                    .extent(px(280.0))
                    .modal(false)
                    .close_on_backdrop(false)
                    .title("Pinned Inspector")
                    .transition_duration(Duration::ZERO),
            )
    }))?;

    accept(&mut ui, view, 760.0, 540.0)?;
    let tool_rect = find_button_bounds(&ui, view, "Canvas Tool")?;
    let click_tool = mouse_sample(
        1,
        tool_rect.origin.x.get() + 10.0,
        tool_rect.origin.y.get() + 10.0,
    );
    ui.dispatch_pointer(view, Down(click_tool, Primary))?;
    ui.dispatch_pointer(view, Up(click_tool, Primary))?;
    accept(&mut ui, view, 760.0, 540.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(*ui.context().read(bg_clicks)?, 1);

    // Case 2: modal(false) + close_on_backdrop(true) dismisses on outside click without stealing the click.
    let mut dismiss_ui = Ui::new();
    let d_open = dismiss_ui.context().signal(true);
    let d_bg_clicks = dismiss_ui.context().signal(0usize);
    let d_view = dismiss_ui.mount(component(move |_| {
        div()
            .w(px(760.0))
            .h(px(540.0))
            .p(px(20.0))
            .child(
                Button::new("Canvas Action")
                    .on_press(move |cx| cx.update_in_place(d_bg_clicks, |n| *n += 1)),
            )
            .child(
                Drawer::new(d_open)
                    .side(DrawerSide::Right)
                    .extent(px(280.0))
                    .modal(false)
                    .close_on_backdrop(true)
                    .title("Transient Sheet")
                    .transition_duration(Duration::ZERO),
            )
    }))?;
    accept(&mut dismiss_ui, d_view, 760.0, 540.0)?;
    let action_rect = find_button_bounds(&dismiss_ui, d_view, "Canvas Action")?;
    let click_outside = mouse_sample(
        1,
        action_rect.origin.x.get() + 10.0,
        action_rect.origin.y.get() + 10.0,
    );
    dismiss_ui.dispatch_pointer(d_view, Down(click_outside, Primary))?;
    dismiss_ui.dispatch_pointer(d_view, Up(click_outside, Primary))?;
    accept(&mut dismiss_ui, d_view, 760.0, 540.0)?;
    assert!(!*dismiss_ui.context().read(d_open)?);
    assert_eq!(*dismiss_ui.context().read(d_bg_clicks)?, 1);

    Ok(())
}

#[test]
fn drawer_resizable_edge_drag_clamps_extent_and_notifies_on_resize() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let extent = ui.context().signal(px(360.0));
    let resize_events = ui.context().signal(Vec::<f32>::new());

    let view = ui.mount(component(move |_| {
        div().w(px(800.0)).h(px(600.0)).child(
            Drawer::new(open)
                .side(DrawerSide::Right)
                .extent_signal(extent)
                .resizable(true)
                .min_extent(px(240.0))
                .max_extent(px(520.0))
                .title("Resizable Drawer")
                .transition_duration(Duration::ZERO)
                .on_resize(move |next, cx| {
                    cx.update_in_place(resize_events, |log| log.push(next.get()))
                }),
        )
    }))?;

    accept(&mut ui, view, 800.0, 600.0)?;
    let initial_bounds = find_drawer_bounds(&ui, view, "Resizable Drawer")?;
    assert!((initial_bounds.origin.x.get() - 440.0).abs() < 0.5);
    assert!((initial_bounds.size.width.get() - 360.0).abs() < 0.5);

    // Grab the left-edge resize handle at x = 442, y = 300.
    ui.dispatch_pointer(view, Down(mouse_sample(1, 442.0, 300.0), Primary))?;

    // Drag left by 80px -> Right drawer grows from 360px to 440px.
    ui.dispatch_pointer(view, Move(mouse_sample(1, 362.0, 300.0)))?;
    accept(&mut ui, view, 800.0, 600.0)?;
    assert!((ui.context().read(extent)?.get() - 440.0).abs() < 0.5);
    assert!(
        (find_drawer_bounds(&ui, view, "Resizable Drawer")?
            .size
            .width
            .get()
            - 440.0)
            .abs()
            < 0.5
    );

    // Drag left past max_extent -> clamps cleanly at 520px.
    ui.dispatch_pointer(view, Move(mouse_sample(1, 150.0, 300.0)))?;
    accept(&mut ui, view, 800.0, 600.0)?;
    assert!((ui.context().read(extent)?.get() - 520.0).abs() < 0.5);

    // Drag right past min_extent -> clamps cleanly at 240px.
    ui.dispatch_pointer(view, Move(mouse_sample(1, 700.0, 300.0)))?;
    accept(&mut ui, view, 800.0, 600.0)?;
    assert!((ui.context().read(extent)?.get() - 240.0).abs() < 0.5);

    ui.dispatch_pointer(view, Up(mouse_sample(1, 700.0, 300.0), Primary))?;
    accept(&mut ui, view, 800.0, 600.0)?;

    let log = ui.context().read(resize_events)?.clone();
    assert_eq!(log.len(), 3);
    assert!((log[0] - 440.0).abs() < 0.5);
    assert!((log[1] - 520.0).abs() < 0.5);
    assert!((log[2] - 240.0).abs() < 0.5);

    Ok(())
}

fn find_backdrop_fill(draws: &[Draw]) -> Option<&Draw> {
    draws.iter().find(|draw| {
        matches!(
            draw,
            Draw::Fill { origin, size, .. }
                if origin.x.get().abs() < 0.5
                    && origin.y.get().abs() < 0.5
                    && (size.width.get() - 800.0).abs() < 0.5
                    && (size.height.get() - 600.0).abs() < 0.5
        )
    })
}

fn find_group_transform(draws: &[Draw]) -> Option<Transform2D> {
    for draw in draws {
        if let Draw::Group {
            transform, draws, ..
        } = draw
        {
            if let Some(t) = *transform {
                return Some(t);
            }
            if let Some(t) = find_group_transform(draws) {
                return Some(t);
            }
        }
    }
    None
}

#[test]
fn drawer_slide_in_advances_on_first_frame_without_dirtying_backdrop() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);

    let view = ui.mount(component(move |_| {
        div().w(px(800.0)).h(px(600.0)).child(
            Drawer::new(open)
                .side(DrawerSide::Right)
                .extent(px(360.0))
                .title("Animated Drawer")
                .transition_duration(Duration::from_millis(160)),
        )
    }))?;

    let step_record = |ui: &mut Ui| -> Result<(Vec<Draw>, bool)> {
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(800.0),
                height: px(600.0),
            },
        )?;
        let frame = ui.record_frame(view)?;
        let animate = frame.requests_animation_frame();
        let (draws, pointer) = frame.into_parts();
        ui.accept_pointer_frame(pointer)?;
        Ok((draws, animate))
    };

    // Frame 0: initial offscreen placement should keep full modal backdrop and request animation.
    let (draws0, animate0) = step_record(&mut ui)?;
    assert!(animate0);
    let backdrop0 = find_backdrop_fill(&draws0)
        .expect("modal backdrop draw command")
        .clone();
    let t0 = find_group_transform(&draws0).expect("initial slide-in transform");
    assert!((t0.tx - 360.0).abs() < 1.0);

    // Frame 1 at Duration::ZERO must already advance inward instead of stalling at progress 0.
    ui.dispatch_frame(view, Duration::ZERO)?;
    let (draws1, animate1) = step_record(&mut ui)?;
    assert!(animate1);
    assert_eq!(find_backdrop_fill(&draws1), Some(&backdrop0));
    let t1 = find_group_transform(&draws1).expect("first frame slide-in transform");
    assert!(t1.tx < t0.tx - 20.0 && t1.tx > 0.0);

    // Frame 2 mid-animation keeps backdrop constant and advances closer to 0.
    ui.dispatch_frame(view, Duration::from_millis(80))?;
    let (draws2, _) = step_record(&mut ui)?;
    assert_eq!(find_backdrop_fill(&draws2), Some(&backdrop0));
    let t2 = find_group_transform(&draws2).expect("mid slide-in transform");
    assert!(t2.tx < t1.tx);

    // Final settled frame clears the group transform and stops animation callbacks.
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    let (draws3, animate3) = step_record(&mut ui)?;
    assert!(!animate3);
    assert_eq!(find_backdrop_fill(&draws3), Some(&backdrop0));
    assert!(find_group_transform(&draws3).is_none());

    Ok(())
}

#[test]
fn drawer_respects_window_insets_for_docked_and_floating_sides() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let insets = ui.context().signal(WindowInsets {
        safe_area: Edges {
            top: px(48.0),
            right: px(16.0),
            bottom: px(28.0),
            left: px(12.0),
        },
        ime: Edges::default(),
        consumed: Edges::default(),
    });

    let view = ui.mount(component(move |_| {
        provide_window_insets(
            insets,
            div().w(px(400.0)).h(px(800.0)).child(
                Drawer::new(open)
                    .side(DrawerSide::Right)
                    .extent(px(280.0))
                    .title("Edge Drawer")
                    .footer(|| Button::new("Apply").variant("primary"))
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 800.0)?;
    let node_rect = |ui: &Ui, id: NodeId| -> Result<SurfaceRect> {
        let tree = ui.semantic_tree(view)?;
        tree.get(id)
            .and_then(|n| n.bounds)
            .ok_or_else(|| anyhow::anyhow!("missing semantic bounds"))
    };
    let dlg = find_nodes_by_role(&ui, view, Role::Dialog)?[0];
    let surface_rect = node_rect(&ui, dlg)?;
    // Docked right drawer extends edge-to-edge vertically and pads content inside safe area.
    assert!((surface_rect.origin.y.get()).abs() < 1.0);
    assert!((surface_rect.size.height.get() - 800.0).abs() < 1.0);
    // Width includes right safe inset bonus (280 + 16 = 296).
    assert!((surface_rect.size.width.get() - 296.0).abs() < 1.0);

    let apply_btn = find_nodes_by_role(&ui, view, Role::Button)?
        .into_iter()
        .find(|&id| {
            ui.semantic_tree(view)
                .ok()
                .and_then(|t| t.get(id).and_then(|s| s.label.clone()))
                .as_deref()
                == Some("Apply")
        })
        .expect("Apply footer button");
    let apply_rect = node_rect(&ui, apply_btn)?;
    // Footer clears bottom safe area (28px) plus surface bottom padding.
    assert!(apply_rect.origin.y.get() + apply_rect.size.height.get() <= 800.0 - 28.0);
    assert!(apply_rect.origin.x.get() + apply_rect.size.width.get() <= 400.0 - 16.0);

    // Raising IME lifts footer above keyboard.
    ui.context().set(
        insets,
        WindowInsets {
            safe_area: Edges {
                top: px(48.0),
                right: px(16.0),
                bottom: px(28.0),
                left: px(12.0),
            },
            ime: Edges {
                bottom: px(260.0),
                ..Edges::default()
            },
            consumed: Edges::default(),
        },
    )?;
    accept(&mut ui, view, 400.0, 800.0)?;
    let apply_rect_ime = node_rect(&ui, apply_btn)?;
    assert!(apply_rect_ime.origin.y.get() + apply_rect_ime.size.height.get() <= 800.0 - 260.0);

    Ok(())
}

#[test]
fn drawer_touch_pan_swipes_to_dismiss_snaps_back_and_respects_opt_out() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let close_count = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        div().w(px(400.0)).h(px(700.0)).child(
            Drawer::new(open)
                .side(DrawerSide::Right)
                .extent(px(300.0))
                .title("Swipe Drawer")
                .transition_duration(Duration::ZERO)
                .on_close(move |cx| cx.update_in_place(close_count, |n| *n += 1)),
        )
    }))?;

    accept(&mut ui, view, 400.0, 700.0)?;
    assert!(*ui.context().read(open)?);

    // 1. Short swipe right (60px < 35% of 300px) snaps back and keeps drawer open.
    ui.dispatch_pointer(view, Down(touch_sample(1, 200.0, 300.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch_sample(1, 230.0, 300.0)))?;
    ui.dispatch_pointer(view, Move(touch_sample(1, 260.0, 300.0)))?;
    ui.dispatch_pointer(view, Up(touch_sample(1, 260.0, 300.0), Primary))?;
    accept(&mut ui, view, 400.0, 700.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(*ui.context().read(close_count)?, 0);

    // 2. Vertical drag (scrolling direction) does NOT dismiss horizontal drawer.
    ui.dispatch_pointer(view, Down(touch_sample(2, 200.0, 200.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch_sample(2, 205.0, 420.0)))?;
    ui.dispatch_pointer(view, Up(touch_sample(2, 205.0, 420.0), Primary))?;
    accept(&mut ui, view, 400.0, 700.0)?;
    assert!(*ui.context().read(open)?);

    // 3. Long swipe right (150px >= 35% of 300px) dismisses drawer and fires on_close.
    ui.dispatch_pointer(view, Down(touch_sample(3, 180.0, 300.0), Primary))?;
    ui.dispatch_pointer(view, Move(touch_sample(3, 240.0, 302.0)))?;
    ui.dispatch_pointer(view, Move(touch_sample(3, 330.0, 302.0)))?;
    ui.dispatch_pointer(view, Up(touch_sample(3, 330.0, 302.0), Primary))?;
    accept(&mut ui, view, 400.0, 700.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(close_count)?, 1);

    // 4. Opting out with dismiss_on_swipe(false) prevents swipe dismissal.
    let mut locked_ui = Ui::new();
    let locked_open = locked_ui.context().signal(true);
    let locked_view = locked_ui.mount(component(move |_| {
        div().w(px(400.0)).h(px(700.0)).child(
            Drawer::new(locked_open)
                .side(DrawerSide::Right)
                .extent(px(300.0))
                .dismiss_on_swipe(false)
                .transition_duration(Duration::ZERO),
        )
    }))?;
    accept(&mut locked_ui, locked_view, 400.0, 700.0)?;
    locked_ui.dispatch_pointer(locked_view, Down(touch_sample(4, 180.0, 300.0), Primary))?;
    locked_ui.dispatch_pointer(locked_view, Move(touch_sample(4, 360.0, 300.0)))?;
    locked_ui.dispatch_pointer(locked_view, Up(touch_sample(4, 360.0, 300.0), Primary))?;
    accept(&mut locked_ui, locked_view, 400.0, 700.0)?;
    assert!(*locked_ui.context().read(locked_open)?);

    Ok(())
}

#[test]
fn drawer_floating_borders_and_min_extent_follow_explicit_style() -> Result<()> {
    fn collect_borders(draws: &[Draw], out: &mut Vec<[f32; 4]>) {
        for draw in draws {
            match draw {
                Draw::Border { paint, .. } => {
                    out.push([
                        paint.widths.top.get(),
                        paint.widths.right.get(),
                        paint.widths.bottom.get(),
                        paint.widths.left.get(),
                    ]);
                }
                Draw::Group { draws, .. } => collect_borders(draws, out),
                _ => {}
            }
        }
    }

    // 1. A docked drawer (floating = false) with rounded inner corners (surface_radius > 0)
    // must still draw ONLY the inner-facing border (left edge for Right drawer) rather than
    // inferring floating borders from radius, and min_extent below 120px must be honored.
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        div().w(px(400.0)).h(px(400.0)).child(
            Drawer::new(open)
                .side(DrawerSide::Right)
                .min_extent(px(80.0))
                .extent(px(90.0))
                .title("Docked Rounded")
                .style_with(|s| {
                    s.floating = false;
                    s.surface_radius = px(16.0);
                    s.surface_border_width = px(1.0);
                })
                .transition_duration(Duration::ZERO),
        )
    }))?;
    accept(&mut ui, view, 400.0, 400.0)?;
    let rect = find_drawer_bounds(&ui, view, "Docked Rounded")?;
    assert!(
        (rect.size.width.get() - 90.0).abs() < 0.5,
        "explicit extent=90px with min_extent=80px must not be clamped to 120px, got {}",
        rect.size.width.get()
    );

    let draws = ui.record_frame(view)?.into_parts().0;
    let mut borders = Vec::new();
    collect_borders(&draws, &mut borders);
    assert!(
        borders
            .iter()
            .any(|b| b[0] == 0.0 && b[1] == 0.0 && b[2] == 0.0 && (b[3] - 1.0).abs() < 0.01),
        "expected left-only border for docked Right drawer even with surface_radius=16px: {borders:?}"
    );

    // 2. Setting floating = true explicitly paints all 4 borders even if surface_radius == 0.
    let mut fl_ui = Ui::new();
    let fl_open = fl_ui.context().signal(true);
    let fl_view = fl_ui.mount(component(move |_| {
        div().w(px(400.0)).h(px(400.0)).child(
            Drawer::new(fl_open)
                .side(DrawerSide::Right)
                .extent(px(160.0))
                .title("Square Floating")
                .style_with(|s| {
                    s.floating = true;
                    s.backdrop_padding = px(10.0);
                    s.surface_radius = px(0.0);
                    s.surface_border_width = px(1.0);
                })
                .transition_duration(Duration::ZERO),
        )
    }))?;
    accept(&mut fl_ui, fl_view, 400.0, 400.0)?;
    let fl_draws = fl_ui.record_frame(fl_view)?.into_parts().0;
    let mut fl_borders = Vec::new();
    collect_borders(&fl_draws, &mut fl_borders);
    assert!(
        fl_borders
            .iter()
            .any(|b| b.iter().all(|&w| (w - 1.0).abs() < 0.01)),
        "expected 4-sided border when floating=true even with radius=0px: {fl_borders:?}"
    );

    Ok(())
}
