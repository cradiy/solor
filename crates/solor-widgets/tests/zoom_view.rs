//! Integration tests for [`ZoomView`] and [`ZoomState`].
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    Draw, IntoElement, ScrollHandle, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Scroll, Up},
        PointerKind, PointerSample, ScrollDelta,
    },
    px, rgb,
    semantics::{Role, SemanticNodeId},
    style::Background,
};
use solor_widgets::{
    ResolveContext, ScrollArea, ScrollAreaAxis, ThemeRuntime, ThemeStore, WidgetStyled, ZoomState,
    ZoomView, ZoomViewPart, default_styles, default_theme, provide_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_event(key: Key, state: KeyState, shift: bool) -> KeyEvent {
    let modifiers = Modifiers {
        shift,
        ..Default::default()
    };
    KeyEvent {
        state,
        repeat: false,
        key,
        modifiers,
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
    let (_draws, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)
}

fn find_nodes_by_role(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<solor::NodeId>> {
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

fn find_node_by_role_and_label(
    ui: &Ui,
    view: ViewId,
    role: Role,
    label: &str,
) -> Result<solor::NodeId> {
    let tree = ui.semantic_tree(view)?;
    find_nodes_by_role(ui, view, role)?
        .into_iter()
        .find(|&id| tree.get(id).and_then(|n| n.label.as_deref()) == Some(label))
        .ok_or_else(|| anyhow::anyhow!("missing node with role {role:?} and label {label:?}"))
}

fn view_rect(ui: &Ui, view: ViewId, target: solor::NodeId) -> Result<SurfaceRect> {
    let mut stack = vec![(ui.root(view)?, px(0.0), px(0.0))];
    while let Some((node, ox, oy)) = stack.pop() {
        let geom = ui.geometry(view, node).expect("laid-out node geometry");
        let abs_x = ox + geom.origin.x;
        let abs_y = oy + geom.origin.y;
        if node == target {
            return Ok(SurfaceRect {
                origin: Origin { x: abs_x, y: abs_y },
                size: geom.metrics.size,
            });
        }
        let children: Vec<solor::NodeId> = ui.children(view, node)?.collect();
        for child in children.into_iter().rev() {
            stack.push((child, abs_x, abs_y));
        }
    }
    anyhow::bail!("node {target:?} not found in view tree")
}

fn border_widths(ui: &mut Ui, view: ViewId, node: solor::NodeId) -> Result<Vec<solor::Pixels>> {
    let mut draws = Vec::new();
    ui.paint(view, node, &mut draws)?;
    Ok(draws
        .into_iter()
        .filter_map(|draw| match draw {
            Draw::Border { paint, .. } => Some(paint.widths.top),
            _ => None,
        })
        .collect())
}

#[test]
fn zoom_view_recipe_validates_variants_parts_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    let mut ui = Ui::new();
    let state = ZoomState::new(
        &mut ui.context(),
        Size {
            width: px(1200.0),
            height: px(800.0),
        },
    )?;

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;
        for variant in ["default", "plain"] {
            let zv = ZoomView::new(state.clone(), div().w_full().h_full())
                .variant(variant)
                .part(ZoomViewPart::Viewport, |s| s.opacity(0.98))
                .part(ZoomViewPart::Content, |s| s.opacity(0.95));
            zv.validate(&ctx, &styles)?;
        }

        let unknown = ZoomView::new(state.clone(), div()).variant("unknown");
        assert!(unknown.validate(&ctx, &styles).is_err());
    }

    Ok(())
}

#[test]
fn zoom_state_validates_bounds_and_clamps_pan() -> Result<()> {
    let mut ui = Ui::new();
    assert!(
        ZoomState::new(
            &mut ui.context(),
            Size {
                width: px(0.0),
                height: px(100.0),
            }
        )
        .is_err()
    );
    assert!(
        ZoomState::new(
            &mut ui.context(),
            Size {
                width: px(100.0),
                height: px(-10.0),
            }
        )
        .is_err()
    );

    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ZoomState::new(
        &mut ui.context(),
        Size {
            width: px(800.0),
            height: px(400.0),
        },
    )?;

    let view = ui.mount(component({
        let state = state.clone();
        move |_| {
            provide_theme(
                runtime,
                div().w(px(400.0)).h(px(300.0)).child(ZoomView::new(
                    state.clone(),
                    div().w_full().h_full().bg(Background::from(rgb(0x2563eb))),
                )),
            )
        }
    }))?;

    accept(&mut ui, view, 400.0, 300.0)?;
    assert!(state.set_max_zoom(&mut ui.context(), 0.5).is_err());

    state.set_max_zoom(&mut ui.context(), 4.0)?;
    let snap = state.zoom_to(&mut ui.context(), 6.0)?;
    assert_eq!(snap.zoom, 4.0);

    // At 4x on the default 1px-bordered 400x300 viewport (398x298 inner -> 398x199 fit),
    // max pan is ((398*4 - 398)/2, (199*4 - 298)/2) = (597, 249).
    let panned = state.pan_by(&mut ui.context(), 2000.0, -2000.0)?;
    assert!((panned.offset.x.get() - 597.0).abs() < 1.0);
    assert!((panned.offset.y.get() + 249.0).abs() < 1.0);

    state.set_content_size(
        &mut ui.context(),
        Size {
            width: px(600.0),
            height: px(600.0),
        },
    )?;
    assert_eq!(state.zoom(&ui.context())?, 1.0);
    assert_eq!(state.offset(&ui.context())?, Origin::default());

    Ok(())
}

#[test]
fn zoom_view_wheel_anchors_pointer_and_respects_wheel_zoom_flag() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ZoomState::new(
        &mut ui.context(),
        Size {
            width: px(1200.0),
            height: px(800.0),
        },
    )?;
    let wheel_enabled = ui.context().signal(true);
    let outer_scroll = ScrollHandle::new();

    let view = ui.mount(component({
        let state = state.clone();
        let outer_scroll = outer_scroll.clone();
        move |_| {
            provide_theme(
                runtime,
                ScrollArea::new(
                    div().w_full().flex().flex_col().gap(px(12.0)).children([
                        div()
                            .w(px(360.0))
                            .h(px(240.0))
                            .child(
                                ZoomView::new(
                                    state.clone(),
                                    div().w_full().h_full().bg(Background::from(rgb(0x0ea5e9))),
                                )
                                .accessible_label("Photo Viewport")
                                .wheel_zoom(wheel_enabled),
                            )
                            .into_element(),
                        div().w_full().h(px(400.0)).into_element(),
                    ]),
                )
                .scroll_handle(&outer_scroll)
                .axis(ScrollAreaAxis::Vertical)
                .w(px(400.0))
                .h(px(320.0)),
            )
        }
    }))?;

    accept(&mut ui, view, 400.0, 320.0)?;
    let vp_node = find_node_by_role_and_label(&ui, view, Role::Region, "Photo Viewport")?;
    let rect = view_rect(&ui, view, vp_node)?;
    let right_pt = (
        rect.origin.x.get() + rect.size.width.get() * 0.75,
        rect.origin.y.get() + rect.size.height.get() * 0.5,
    );

    // Wheel up (negative dy) with wheel_zoom = true zooms in anchored right of center.
    ui.dispatch_pointer(
        view,
        Scroll(
            mouse_sample(1, right_pt.0, right_pt.1),
            ScrollDelta {
                x: px(0.0),
                y: px(-150.0),
            },
        ),
    )?;
    accept(&mut ui, view, 400.0, 320.0)?;
    assert!(state.zoom(&ui.context())? > 1.5);
    assert!(state.offset(&ui.context())?.x.get() < -10.0);
    assert_eq!(
        outer_scroll
            .metrics()
            .map(|m| m.offset.y.get())
            .unwrap_or(0.0),
        0.0
    );

    // Disable wheel_zoom and reset: wheel scroll now bubbles to the outer ScrollArea.
    ui.context().set(wheel_enabled, false)?;
    state.reset(&mut ui.context())?;
    accept(&mut ui, view, 400.0, 320.0)?;
    ui.dispatch_pointer(
        view,
        Scroll(
            mouse_sample(1, right_pt.0, right_pt.1),
            ScrollDelta {
                x: px(0.0),
                y: px(120.0),
            },
        ),
    )?;
    accept(&mut ui, view, 400.0, 320.0)?;
    assert_eq!(state.zoom(&ui.context())?, 1.0);
    assert!(
        outer_scroll
            .metrics()
            .map(|m| m.offset.y.get())
            .unwrap_or(0.0)
            > 50.0,
        "expected outer scroll area to advance when wheel_zoom is disabled"
    );

    Ok(())
}

#[test]
fn zoom_view_double_click_toggles_and_drag_pans_only_when_zoomed() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ZoomState::new(
        &mut ui.context(),
        Size {
            width: px(1200.0),
            height: px(800.0),
        },
    )?;

    let view = ui.mount(component({
        let state = state.clone();
        move |_| {
            provide_theme(
                runtime,
                div().w(px(400.0)).h(px(300.0)).child(
                    ZoomView::new(
                        state.clone(),
                        div().w_full().h_full().bg(Background::from(rgb(0x10b981))),
                    )
                    .accessible_label("Stage"),
                ),
            )
        }
    }))?;

    accept(&mut ui, view, 400.0, 300.0)?;
    let vp_node = find_node_by_role_and_label(&ui, view, Role::Region, "Stage")?;
    let rect = view_rect(&ui, view, vp_node)?;
    let cx = rect.origin.x.get() + rect.size.width.get() * 0.5;
    let cy = rect.origin.y.get() + rect.size.height.get() * 0.5;

    // Dragging while at fit (1x) leaves offset at (0, 0).
    ui.dispatch_pointer(view, Down(mouse_sample(1, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(1, cx + 60.0, cy + 40.0)))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, cx + 60.0, cy + 40.0), Primary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert_eq!(state.offset(&ui.context())?, Origin::default());

    // Double-click zooms in to 2.5x.
    ui.dispatch_pointer(view, Down(mouse_sample(2, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Down(mouse_sample(2, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, cx, cy), Primary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert!((state.zoom(&ui.context())? - 2.5).abs() < 1e-4);

    // Dragging while zoomed pans the stage smoothly.
    ui.dispatch_pointer(view, Down(mouse_sample(3, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(3, cx + 80.0, cy - 50.0)))?;
    ui.dispatch_pointer(view, Up(mouse_sample(3, cx + 80.0, cy - 50.0), Primary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    let off = state.offset(&ui.context())?;
    assert!((off.x.get() - 80.0).abs() < 1e-3);
    assert!((off.y.get() + 50.0).abs() < 1e-3);

    // Double-click again resets back to 1.0x fit.
    ui.dispatch_pointer(view, Down(mouse_sample(4, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(4, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Down(mouse_sample(4, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(4, cx, cy), Primary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert_eq!(state.zoom(&ui.context())?, 1.0);
    assert_eq!(state.offset(&ui.context())?, Origin::default());

    Ok(())
}

#[test]
fn zoom_view_keyboard_controls_and_focus_visible_policy() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ZoomState::new(
        &mut ui.context(),
        Size {
            width: px(1000.0),
            height: px(700.0),
        },
    )?;
    let changes: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));

    let view = ui.mount(component({
        let state = state.clone();
        let changes = Rc::clone(&changes);
        move |_| {
            provide_theme(
                runtime,
                div().w(px(400.0)).h(px(300.0)).child(
                    ZoomView::new(
                        state.clone(),
                        div().w_full().h_full().bg(Background::from(rgb(0x6366f1))),
                    )
                    .accessible_label("Keyboard Viewport")
                    .on_change({
                        let changes = Rc::clone(&changes);
                        move |_, _| {
                            *changes.borrow_mut() += 1;
                            Ok(())
                        }
                    }),
                ),
            )
        }
    }))?;

    accept(&mut ui, view, 400.0, 300.0)?;
    let vp_node = find_node_by_role_and_label(&ui, view, Role::Region, "Keyboard Viewport")?;
    let rect = view_rect(&ui, view, vp_node)?;
    ui.dispatch_pointer(
        view,
        Down(
            mouse_sample(1, rect.origin.x.get() + 40.0, rect.origin.y.get() + 40.0),
            Primary,
        ),
    )?;
    ui.dispatch_pointer(
        view,
        Up(
            mouse_sample(1, rect.origin.x.get() + 40.0, rect.origin.y.get() + 40.0),
            Primary,
        ),
    )?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert!(!border_widths(&mut ui, view, vp_node)?.contains(&px(2.0)));

    // Tab focuses viewport with 2px outline; `+` zooms, ArrowLeft pans, `0` resets.
    ui.blur(view)?;
    accept(&mut ui, view, 400.0, 300.0)?;
    ui.dispatch_key(
        view,
        &key_event(NamedKey::Tab.into(), KeyState::Down, false),
    )?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert!(border_widths(&mut ui, view, vp_node)?.contains(&px(2.0)));

    ui.dispatch_key(view, &key_event(Key::Character('+'), KeyState::Down, false))?;
    ui.dispatch_key(view, &key_event(Key::Character('+'), KeyState::Down, false))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert!((state.zoom(&ui.context())? - 1.5625).abs() < 1e-4);

    ui.dispatch_key(view, &key_event(Key::ArrowLeft, KeyState::Down, false))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert!((state.offset(&ui.context())?.x.get() - 48.0).abs() < 1e-3);

    ui.dispatch_key(view, &key_event(Key::Character('0'), KeyState::Down, false))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert_eq!(state.zoom(&ui.context())?, 1.0);
    assert_eq!(state.offset(&ui.context())?, Origin::default());
    assert!(*changes.borrow() >= 4);

    Ok(())
}
