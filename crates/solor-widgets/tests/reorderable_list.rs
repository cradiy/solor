//! Integration tests for [`ReorderableList`], [`ReorderHandle`], [`ReorderState`], and [`apply_reorder`].
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    Draw, IntoElement, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px, rgb,
    semantics::{Role, SemanticNodeId},
    style::{Background, Property},
    text,
};
use solor_widgets::{
    ReorderEvent, ReorderRowState, ReorderState, ReorderableList, ReorderableListSpec,
    ThemeRuntime, ThemeStore, UnstyledTheme, WidgetTheme, apply_reorder, default_theme,
    provide_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_event(key: Key, state: KeyState, alt: bool) -> KeyEvent {
    let modifiers = Modifiers {
        alt,
        ..Default::default()
    };
    KeyEvent {
        state,
        repeat: false,
        key,
        modifiers,
    }
}

fn accept_draws(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<Vec<Draw>> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let (draws, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(draws)
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    let _ = accept_draws(ui, view, width, height)?;
    Ok(())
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
fn reorderable_list_appearance_styles_and_custom_hooks_resolve() -> Result<()> {
    let mut ui = Ui::new();
    let state = ReorderState::new(&mut ui.context());
    let items = ui.context().signal(vec![SharedString::from("a")]);

    for variant in ["default", "plain", "compact"] {
        let spec = ReorderableListSpec {
            variant: Some(variant),
        };
        let rest = UnstyledTheme.reorderable_list_style(spec, ReorderRowState::default());
        let drag = UnstyledTheme.reorderable_list_style(
            spec,
            ReorderRowState {
                dragging: true,
                focused: false,
                handle_hovered: false,
            },
        );
        assert_eq!(
            rest.row_border_width,
            if variant == "plain" { px(0.0) } else { px(1.0) }
        );
        assert!(!drag.row_shadows.is_empty());

        let _list = ReorderableList::new(state.clone(), items, |id, _| text(id.clone()))
            .variant(variant)
            .w(px(300.0))
            .style_with(|s, _| s.row_radius = px(10.0))
            .decorate(|d, _| Ok(d.into_element()));
    }

    Ok(())
}

#[test]
fn reorder_handle_drags_variable_height_rows_down_and_up() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ReorderState::new(&mut ui.context());
    let items = ui.context().signal(vec![
        SharedString::from("row-0"),
        SharedString::from("row-1"),
        SharedString::from("row-2"),
    ]);
    let events: Rc<RefCell<Vec<ReorderEvent>>> = Rc::new(RefCell::new(Vec::new()));

    let view = ui.mount(component({
        let state = state.clone();
        let events = Rc::clone(&events);
        move |_| {
            provide_theme(
                runtime,
                div().w(px(360.0)).h(px(320.0)).child(
                    ReorderableList::new(state.clone(), items, |id, row_ctx| {
                        let h = if id.as_str() == "row-1" { 84.0 } else { 44.0 };
                        let idx_sig = row_ctx.index_signal();
                        let label = format!("Handle {id}");
                        div()
                            .w_full()
                            .h(px(h))
                            .px(px(12.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(text(Property::from_signal(idx_sig, |&i| {
                                SharedString::from(format!("Item #{i}"))
                            })))
                            .child(row_ctx.default_handle().accessible_label(label))
                    })
                    .transition_duration(Duration::ZERO)
                    .on_reorder({
                        let events = Rc::clone(&events);
                        move |ev, cx| {
                            events.borrow_mut().push(ev.clone());
                            cx.update_in_place(items, |list| {
                                apply_reorder(list, ev.from, ev.to);
                            })
                        }
                    }),
                ),
            )
        }
    }))?;

    accept(&mut ui, view, 360.0, 320.0)?;

    // Drag row-0 handle downward past row-1 center.
    let h0 = find_node_by_role_and_label(&ui, view, Role::Button, "Handle row-0")?;
    let h0_rect = view_rect(&ui, view, h0)?;
    let row_items = find_nodes_by_role(&ui, view, Role::ListItem)?;
    let r1_rect = view_rect(&ui, view, row_items[1])?;
    let start_x = h0_rect.origin.x.get() + h0_rect.size.width.get() * 0.5;
    let start_y = h0_rect.origin.y.get() + h0_rect.size.height.get() * 0.5;
    let drop_y = r1_rect.origin.y.get() + r1_rect.size.height.get() * 0.85;

    ui.dispatch_pointer(view, Down(mouse_sample(1, start_x, start_y), Primary))?;
    accept(&mut ui, view, 360.0, 320.0)?;
    assert_eq!(
        state.dragged_item(&ui.context())?,
        Some(SharedString::from("row-0"))
    );

    ui.dispatch_pointer(view, Move(mouse_sample(1, start_x, drop_y)))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, start_x, drop_y), Primary))?;
    accept(&mut ui, view, 360.0, 320.0)?;

    assert_eq!(state.dragged_item(&ui.context())?, None);
    assert_eq!(
        *ui.context().read(items)?,
        vec![
            SharedString::from("row-1"),
            SharedString::from("row-0"),
            SharedString::from("row-2"),
        ]
    );
    assert_eq!(
        events.borrow().last(),
        Some(&ReorderEvent {
            id: SharedString::from("row-0"),
            from: 0,
            to: 1,
        })
    );

    // Drag row-2 handle upward to index 0 (above tall row-1).
    let h2 = find_node_by_role_and_label(&ui, view, Role::Button, "Handle row-2")?;
    let h2_rect = view_rect(&ui, view, h2)?;
    let r0_new_rect = view_rect(&ui, view, find_nodes_by_role(&ui, view, Role::ListItem)?[0])?;
    let hx = h2_rect.origin.x.get() + h2_rect.size.width.get() * 0.5;
    let hy = h2_rect.origin.y.get() + h2_rect.size.height.get() * 0.5;
    let top_y = r0_new_rect.origin.y.get() + 4.0;

    ui.dispatch_pointer(view, Down(mouse_sample(2, hx, hy), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(2, hx, top_y)))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, hx, top_y), Primary))?;
    accept(&mut ui, view, 360.0, 320.0)?;

    assert_eq!(
        *ui.context().read(items)?,
        vec![
            SharedString::from("row-2"),
            SharedString::from("row-1"),
            SharedString::from("row-0"),
        ]
    );

    Ok(())
}

#[test]
fn whole_row_drag_threshold_and_handle_only_mode() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;

    // 1. handle_only = false: clicking or moving < 4px does not reorder; >= 4px reorders.
    let s1 = ReorderState::new(&mut ui.context());
    let items1 = ui.context().signal(vec![
        SharedString::from("alpha"),
        SharedString::from("beta"),
    ]);
    let view1 = ui.mount(component({
        let s1 = s1.clone();
        move |_| {
            provide_theme(
                runtime,
                div().w(px(320.0)).h(px(200.0)).child(
                    ReorderableList::new(s1.clone(), items1, |id, _| {
                        div()
                            .w_full()
                            .h(px(44.0))
                            .bg(Background::from(rgb(0xffffff)))
                            .child(text(id.clone()))
                    })
                    .transition_duration(Duration::ZERO)
                    .on_reorder(move |ev, cx| {
                        cx.update_in_place(items1, |list| {
                            apply_reorder(list, ev.from, ev.to);
                        })
                    }),
                ),
            )
        }
    }))?;
    accept(&mut ui, view1, 320.0, 200.0)?;
    let rows1 = find_nodes_by_role(&ui, view1, Role::ListItem)?;
    let r0 = view_rect(&ui, view1, rows1[0])?;
    let cx = r0.origin.x.get() + 40.0;
    let cy = r0.origin.y.get() + 20.0;

    ui.dispatch_pointer(view1, Down(mouse_sample(1, cx, cy), Primary))?;
    ui.dispatch_pointer(view1, Move(mouse_sample(1, cx, cy + 2.0)))?;
    ui.dispatch_pointer(view1, Up(mouse_sample(1, cx, cy + 2.0), Primary))?;
    accept(&mut ui, view1, 320.0, 200.0)?;
    assert_eq!(
        *ui.context().read(items1)?,
        vec![SharedString::from("alpha"), SharedString::from("beta")]
    );

    let r1 = view_rect(&ui, view1, rows1[1])?;
    let drop_y = r1.origin.y.get() + r1.size.height.get() * 0.8;
    ui.dispatch_pointer(view1, Down(mouse_sample(2, cx, cy), Primary))?;
    ui.dispatch_pointer(view1, Move(mouse_sample(2, cx, drop_y)))?;
    ui.dispatch_pointer(view1, Up(mouse_sample(2, cx, drop_y), Primary))?;
    accept(&mut ui, view1, 320.0, 200.0)?;
    assert_eq!(
        *ui.context().read(items1)?,
        vec![SharedString::from("beta"), SharedString::from("alpha")]
    );

    // 2. handle_only = true: dragging row body does NOT reorder, while ReorderHandle still works.
    let s2 = ReorderState::new(&mut ui.context());
    let items2 = ui
        .context()
        .signal(vec![SharedString::from("one"), SharedString::from("two")]);
    let view2 = ui.mount(component({
        let s2 = s2.clone();
        move |_| {
            provide_theme(
                runtime,
                div().w(px(320.0)).h(px(200.0)).child(
                    ReorderableList::new(s2.clone(), items2, |id, row_ctx| {
                        let lbl = format!("Grab {id}");
                        div()
                            .w_full()
                            .h(px(44.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(text(id.clone()))
                            .child(row_ctx.default_handle().accessible_label(lbl))
                    })
                    .handle_only(true)
                    .transition_duration(Duration::ZERO)
                    .on_reorder(move |ev, cx| {
                        cx.update_in_place(items2, |list| {
                            apply_reorder(list, ev.from, ev.to);
                        })
                    }),
                ),
            )
        }
    }))?;
    accept(&mut ui, view2, 320.0, 200.0)?;
    let rows2 = find_nodes_by_role(&ui, view2, Role::ListItem)?;
    let row0 = view_rect(&ui, view2, rows2[0])?;
    let row1 = view_rect(&ui, view2, rows2[1])?;
    ui.dispatch_pointer(
        view2,
        Down(
            mouse_sample(3, row0.origin.x.get() + 20.0, row0.origin.y.get() + 20.0),
            Primary,
        ),
    )?;
    ui.dispatch_pointer(
        view2,
        Move(mouse_sample(
            3,
            row0.origin.x.get() + 20.0,
            row1.origin.y.get() + 36.0,
        )),
    )?;
    ui.dispatch_pointer(
        view2,
        Up(
            mouse_sample(3, row0.origin.x.get() + 20.0, row1.origin.y.get() + 36.0),
            Primary,
        ),
    )?;
    accept(&mut ui, view2, 320.0, 200.0)?;
    assert_eq!(
        *ui.context().read(items2)?,
        vec![SharedString::from("one"), SharedString::from("two")]
    );

    let h = find_node_by_role_and_label(&ui, view2, Role::Button, "Grab one")?;
    let hr = view_rect(&ui, view2, h)?;
    let hx = hr.origin.x.get() + hr.size.width.get() * 0.5;
    let hy = hr.origin.y.get() + hr.size.height.get() * 0.5;
    ui.dispatch_pointer(view2, Down(mouse_sample(4, hx, hy), Primary))?;
    ui.dispatch_pointer(view2, Move(mouse_sample(4, hx, row1.origin.y.get() + 36.0)))?;
    ui.dispatch_pointer(
        view2,
        Up(mouse_sample(4, hx, row1.origin.y.get() + 36.0), Primary),
    )?;
    accept(&mut ui, view2, 320.0, 200.0)?;
    assert_eq!(
        *ui.context().read(items2)?,
        vec![SharedString::from("two"), SharedString::from("one")]
    );

    Ok(())
}

#[test]
fn escape_cancels_drag_and_disabled_blocks_reordering() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ReorderState::new(&mut ui.context());
    let enabled = ui.context().signal(true);
    let items = ui.context().signal(vec![
        SharedString::from("first"),
        SharedString::from("second"),
    ]);
    let count = Rc::new(RefCell::new(0usize));

    let view = ui.mount(component({
        let state = state.clone();
        let count = Rc::clone(&count);
        move |_| {
            provide_theme(
                runtime,
                div().w(px(320.0)).h(px(200.0)).child(
                    ReorderableList::new(state.clone(), items, |id, row_ctx| {
                        let lbl = format!("Drag {id}");
                        div()
                            .w_full()
                            .h(px(44.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(text(id.clone()))
                            .child(row_ctx.default_handle().accessible_label(lbl))
                    })
                    .enabled(enabled)
                    .transition_duration(Duration::ZERO)
                    .on_reorder({
                        let count = Rc::clone(&count);
                        move |ev, cx| {
                            *count.borrow_mut() += 1;
                            cx.update_in_place(items, |list| {
                                apply_reorder(list, ev.from, ev.to);
                            })
                        }
                    }),
                ),
            )
        }
    }))?;
    accept(&mut ui, view, 320.0, 200.0)?;

    let h = find_node_by_role_and_label(&ui, view, Role::Button, "Drag first")?;
    let hr = view_rect(&ui, view, h)?;
    let rows = find_nodes_by_role(&ui, view, Role::ListItem)?;
    let r1 = view_rect(&ui, view, rows[1])?;
    let hx = hr.origin.x.get() + hr.size.width.get() * 0.5;
    let hy = hr.origin.y.get() + hr.size.height.get() * 0.5;

    ui.dispatch_pointer(view, Down(mouse_sample(1, hx, hy), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(1, hx, r1.origin.y.get() + 36.0)))?;
    accept(&mut ui, view, 320.0, 200.0)?;
    assert!(state.dragged_item(&ui.context())?.is_some());

    // Focus list row or dispatch Escape -> cancels active drag without committing reorder.
    ui.focus(view, rows[0])?;
    ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::Escape), KeyState::Down, false),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(1, hx, r1.origin.y.get() + 36.0), Primary),
    )?;
    accept(&mut ui, view, 320.0, 200.0)?;
    assert_eq!(state.dragged_item(&ui.context())?, None);
    assert_eq!(*count.borrow(), 0);

    // Disabling ignores both handle drag and Alt+ArrowDown.
    ui.context().set(enabled, false)?;
    accept(&mut ui, view, 320.0, 200.0)?;
    ui.dispatch_pointer(view, Down(mouse_sample(2, hx, hy), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(2, hx, r1.origin.y.get() + 36.0)))?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(2, hx, r1.origin.y.get() + 36.0), Primary),
    )?;
    ui.focus(view, rows[0])?;
    ui.dispatch_key(view, &key_event(Key::ArrowDown, KeyState::Down, true))?;
    accept(&mut ui, view, 320.0, 200.0)?;
    assert_eq!(*count.borrow(), 0);

    Ok(())
}

#[test]
fn keyboard_alt_arrow_reorders_and_mouse_drag_hides_focus_ring() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ReorderState::new(&mut ui.context());
    let items = ui.context().signal(vec![
        SharedString::from("r0"),
        SharedString::from("r1"),
        SharedString::from("r2"),
    ]);

    let view = ui.mount(component({
        let state = state.clone();
        move |_| {
            provide_theme(
                runtime,
                div().w(px(320.0)).h(px(240.0)).child(
                    ReorderableList::new(state.clone(), items, |id, _| {
                        div().w_full().h(px(44.0)).child(text(id.clone()))
                    })
                    .transition_duration(Duration::ZERO)
                    .on_reorder(move |ev, cx| {
                        cx.update_in_place(items, |list| {
                            apply_reorder(list, ev.from, ev.to);
                        })
                    }),
                ),
            )
        }
    }))?;
    accept(&mut ui, view, 320.0, 240.0)?;
    let rows = find_nodes_by_role(&ui, view, Role::ListItem)?;
    let r0 = view_rect(&ui, view, rows[0])?;

    // Pointer click/drag does NOT show the 2px keyboard focus-visible outline.
    ui.dispatch_pointer(
        view,
        Down(
            mouse_sample(1, r0.origin.x.get() + 20.0, r0.origin.y.get() + 18.0),
            Primary,
        ),
    )?;
    ui.dispatch_pointer(
        view,
        Up(
            mouse_sample(1, r0.origin.x.get() + 20.0, r0.origin.y.get() + 18.0),
            Primary,
        ),
    )?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(!border_widths(&mut ui, view, rows[0])?.contains(&px(2.0)));

    // Tab activates 2px outline on first row, and Alt+ArrowDown / Alt+ArrowUp reorders cleanly.
    ui.blur(view)?;
    accept(&mut ui, view, 320.0, 240.0)?;
    ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::Tab), KeyState::Down, false),
    )?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(border_widths(&mut ui, view, rows[0])?.contains(&px(2.0)));

    ui.dispatch_key(view, &key_event(Key::ArrowDown, KeyState::Down, true))?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert_eq!(
        *ui.context().read(items)?,
        vec![
            SharedString::from("r1"),
            SharedString::from("r0"),
            SharedString::from("r2"),
        ]
    );

    ui.dispatch_key(view, &key_event(Key::ArrowUp, KeyState::Down, true))?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert_eq!(
        *ui.context().read(items)?,
        vec![
            SharedString::from("r0"),
            SharedString::from("r1"),
            SharedString::from("r2"),
        ]
    );

    Ok(())
}

#[test]
fn animated_drop_preserves_exact_outer_row_heights_and_smooth_settle() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ReorderState::new(&mut ui.context());
    let items = ui.context().signal(vec![
        SharedString::from("r0"),
        SharedString::from("r1"),
        SharedString::from("r2"),
    ]);

    let view = ui.mount(component({
        let state = state.clone();
        move |_| {
            provide_theme(
                runtime,
                div().w(px(360.0)).h(px(320.0)).child(
                    ReorderableList::new(state.clone(), items, |id, row_ctx| {
                        let h = if id.as_str() == "r1" { 84.0 } else { 44.0 };
                        div()
                            .w_full()
                            .h(px(h))
                            .px(px(12.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(text(id.clone()))
                            .child(row_ctx.default_handle().accessible_label(id.clone()))
                    })
                    .gap(px(8.0))
                    .transition_duration(Duration::from_millis(180))
                    .on_reorder(move |ev, cx| {
                        cx.update_in_place(items, |list| {
                            apply_reorder(list, ev.from, ev.to);
                        })
                    }),
                ),
            )
        }
    }))?;

    accept(&mut ui, view, 360.0, 320.0)?;
    let initial_rows = find_nodes_by_role(&ui, view, Role::ListItem)?;
    let r0 = view_rect(&ui, view, initial_rows[0])?;
    let r1 = view_rect(&ui, view, initial_rows[1])?;
    let r2 = view_rect(&ui, view, initial_rows[2])?;
    // Outer `Role::ListItem` shell measures the full `content + 2px border` layout box
    // (`46.0` / `86.0`) without border-inset drift (`44.0` / `84.0`).
    assert!((r0.size.height.get() - 46.0).abs() < 0.01);
    assert!((r1.size.height.get() - 86.0).abs() < 0.01);
    assert!((r2.size.height.get() - 46.0).abs() < 0.01);
    assert!(((r1.origin.y.get() - r0.origin.y.get()) - 54.0).abs() < 0.01);

    // Drag r0 down by +92px past r1's center and release with nonzero settle duration.
    let start_x = r0.origin.x.get() + 40.0;
    let start_y = r0.origin.y.get() + 22.0;
    let drop_y = start_y + 92.0;
    ui.dispatch_pointer(view, Down(mouse_sample(1, start_x, start_y), Primary))?;
    accept(&mut ui, view, 360.0, 320.0)?;
    ui.dispatch_pointer(view, Move(mouse_sample(1, start_x, drop_y)))?;
    accept(&mut ui, view, 360.0, 320.0)?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, start_x, drop_y), Primary))?;
    let draws = accept_draws(&mut ui, view, 360.0, 320.0)?;

    // Post-drop natural Y for r0 (after r1 of outer height 86 + 8 gap) is r0.y + 94.0;
    // its visual Y started at r0.y + 92.0, so its first-frame translate delta stays -2px
    // (exact outer layout parity with zero bounce).
    let mut translates = Vec::new();
    let mut stack: Vec<&Draw> = draws.iter().collect();
    while let Some(cmd) = stack.pop() {
        if let Draw::Group {
            transform, draws, ..
        } = cmd
        {
            if let Some(m) = transform {
                translates.push(m.ty);
            }
            stack.extend(draws.iter());
        }
    }
    assert!(
        translates.iter().any(|&ty| (ty + 2.0).abs() <= 1.0),
        "expected smooth ~-2px settle delta for dropped row, got {translates:?}"
    );
    Ok(())
}
