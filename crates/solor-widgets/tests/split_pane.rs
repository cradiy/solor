//! Integration tests for [`SplitPane`] layout, sizing modes, drag constraints, collapse, and keyboard input.
use std::{cell::RefCell, rc::Rc, task::Waker};

use anyhow::Result;
use solor::{
    FocusHandle, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    semantics::Role,
    text,
};
use solor_widgets::{SplitAxis, SplitPane, SplitSizing};

fn mouse_sample(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    for _ in 0..4 {
        ui.poll_tasks(Waker::noop())?;
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(width),
                height: px(height),
            },
        )?;
        if !ui.has_pending_bindings() {
            break;
        }
    }
    let (_, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(())
}

fn bounds_for_label(ui: &mut Ui, view: ViewId, label: &str) -> Result<Option<SurfaceRect>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .find(|n| n.label.as_deref() == Some(label))
        .and_then(|n| n.bounds))
}

fn slider_bounds(ui: &mut Ui, view: ViewId, label: &str) -> Result<SurfaceRect> {
    let tree = ui.semantic_tree(view)?;
    tree.nodes
        .values()
        .find(|n| n.role == Role::Slider && n.label.as_deref() == Some(label))
        .and_then(|n| n.bounds)
        .ok_or_else(|| anyhow::anyhow!("missing slider handle '{label}'"))
}

fn center_of(rect: SurfaceRect) -> (f32, f32) {
    (
        (rect.origin.x + rect.size.width * 0.5).get(),
        (rect.origin.y + rect.size.height * 0.5).get(),
    )
}

fn key_down(ui: &mut Ui, view: ViewId, key: Key, shift: bool) -> Result<()> {
    ui.dispatch_key(
        view,
        &KeyEvent {
            key,
            state: KeyState::Down,
            modifiers: Modifiers {
                shift,
                ..Default::default()
            },
            repeat: false,
        },
    )?;
    Ok(())
}

#[test]
fn split_pane_variants_and_style_hooks_build_cleanly() -> Result<()> {
    for variant in ["default", "ghost", "grip"] {
        let _pane = SplitPane::horizontal(div(), div())
            .variant(variant)
            .style_with(|s| {
                s.handle_thickness = px(2.0);
                s.grip_length = px(24.0);
            });
    }

    Ok(())
}

#[test]
fn split_pane_horizontal_and_vertical_drag_clamps_and_double_click_resets() -> Result<()> {
    let mut ui = Ui::new();
    let resized: Rc<RefCell<Vec<(f32, f32)>>> = Rc::new(RefCell::new(Vec::new()));
    let resized_cb = Rc::clone(&resized);

    let view = ui.mount(component(move |_| {
        let resized_inner = Rc::clone(&resized_cb);
        SplitPane::horizontal(
            div().w_full().h_full().label("pane_left"),
            div().w_full().h_full().label("pane_right"),
        )
        .initial_ratio(0.5)
        .min_first(px(100.0))
        .max_first(px(400.0))
        .min_second(px(150.0))
        .accessible_label("main_split")
        .on_resize(move |size, ratio, _| {
            resized_inner.borrow_mut().push((size.get(), ratio));
            Ok(())
        })
    }))?;
    accept(&mut ui, view, 801.0, 400.0)?;

    let left0 = bounds_for_label(&mut ui, view, "pane_left")?.expect("pane_left");
    let right0 = bounds_for_label(&mut ui, view, "pane_right")?.expect("pane_right");
    assert!((left0.size.width.get() - 400.0).abs() < 1.0);
    assert!((right0.size.width.get() - 400.0).abs() < 1.0);

    // Drag sash left past min_first -> clamps to 100px.
    let handle = slider_bounds(&mut ui, view, "main_split")?;
    let (hx, hy) = center_of(handle);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hx, hy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(20.0, hy)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(20.0, hy), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 801.0, 400.0)?;

    let left_clamped = bounds_for_label(&mut ui, view, "pane_left")?.expect("clamped left");
    assert!((left_clamped.size.width.get() - 100.0).abs() < 1.0);

    // Drag sash right past max_first (400) -> clamps to 400px.
    let handle2 = slider_bounds(&mut ui, view, "main_split")?;
    let (hx2, hy2) = center_of(handle2);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hx2, hy2), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(700.0, hy2)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(700.0, hy2), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 801.0, 400.0)?;
    let left_max = bounds_for_label(&mut ui, view, "pane_left")?.expect("max left");
    assert!((left_max.size.width.get() - 400.0).abs() < 1.0);

    // Drag to valid middle position (~250px), then double-click sash to reset to 400px (0.5).
    let handle3 = slider_bounds(&mut ui, view, "main_split")?;
    let (hx3, hy3) = center_of(handle3);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hx3, hy3), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(hx3 - 150.0, hy3)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(hx3 - 150.0, hy3), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 801.0, 400.0)?;
    let left_mid = bounds_for_label(&mut ui, view, "pane_left")?.expect("mid left");
    assert!((left_mid.size.width.get() - 250.0).abs() < 2.0);

    let handle4 = slider_bounds(&mut ui, view, "main_split")?;
    let (hx4, hy4) = center_of(handle4);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hx4, hy4), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(hx4, hy4), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hx4, hy4), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(hx4, hy4), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 801.0, 400.0)?;
    let left_reset = bounds_for_label(&mut ui, view, "pane_left")?.expect("reset left");
    assert!((left_reset.size.width.get() - 400.0).abs() < 1.0);
    assert!(!resized.borrow().is_empty());

    // Vertical orientation test.
    let mut ui_v = Ui::new();
    let view_v = ui_v.mount(component(|_| {
        SplitPane::new(
            SplitAxis::Vertical,
            div().w_full().h_full().label("pane_top"),
            div().w_full().h_full().label("pane_bottom"),
        )
        .initial_ratio(0.25)
        .min_first(px(60.0))
        .min_second(px(60.0))
        .accessible_label("vert_split")
    }))?;
    accept(&mut ui_v, view_v, 400.0, 401.0)?;
    let top0 = bounds_for_label(&mut ui_v, view_v, "pane_top")?.expect("pane_top");
    assert!((top0.size.height.get() - 100.0).abs() < 1.0);

    let vhandle = slider_bounds(&mut ui_v, view_v, "vert_split")?;
    let (vhx, vhy) = center_of(vhandle);
    ui_v.dispatch_pointer(
        view_v,
        PointerInput::Down(mouse_sample(vhx, vhy), PointerButton::Primary),
    )?;
    ui_v.dispatch_pointer(view_v, PointerInput::Move(mouse_sample(vhx, vhy + 80.0)))?;
    ui_v.dispatch_pointer(
        view_v,
        PointerInput::Up(mouse_sample(vhx, vhy + 80.0), PointerButton::Primary),
    )?;
    accept(&mut ui_v, view_v, 400.0, 401.0)?;
    let top1 = bounds_for_label(&mut ui_v, view_v, "pane_top")?.expect("pane_top after drag");
    assert!((top1.size.height.get() - 180.0).abs() < 1.5);

    Ok(())
}

#[test]
fn split_pane_fixed_first_and_fixed_second_preserve_pinned_size_on_resize() -> Result<()> {
    let mut ui = Ui::new();
    let sidebar_w = ui.context().signal(px(200.0));
    let view = ui.mount(component(move |_| {
        SplitPane::horizontal(
            div().w_full().h_full().label("fixed_first"),
            div().w_full().h_full().label("flex_second"),
        )
        .sizing(SplitSizing::FixedFirst)
        .initial_size(px(200.0))
        .size_px(sidebar_w)
    }))?;
    accept(&mut ui, view, 600.0, 300.0)?;
    let f1 = bounds_for_label(&mut ui, view, "fixed_first")?.expect("f1");
    assert!((f1.size.width.get() - 200.0).abs() < 1.0);

    // Resizing window wider preserves fixed_first at 200px while flex_second grows.
    accept(&mut ui, view, 900.0, 300.0)?;
    let f2 = bounds_for_label(&mut ui, view, "fixed_first")?.expect("f2");
    let s2 = bounds_for_label(&mut ui, view, "flex_second")?.expect("s2");
    assert!((f2.size.width.get() - 200.0).abs() < 1.0);
    assert!((s2.size.width.get() - 699.0).abs() < 1.5);

    // FixedSecond preserves trailing pane across window resize.
    let mut ui2 = Ui::new();
    let term_h = ui2.context().signal(px(120.0));
    let view2 = ui2.mount(component(move |_| {
        SplitPane::vertical(
            div().w_full().h_full().label("flex_first"),
            div().w_full().h_full().label("fixed_second"),
        )
        .sizing(SplitSizing::FixedSecond)
        .initial_size(px(120.0))
        .size_px(term_h)
    }))?;
    accept(&mut ui2, view2, 500.0, 400.0)?;
    accept(&mut ui2, view2, 500.0, 620.0)?;
    let sec = bounds_for_label(&mut ui2, view2, "fixed_second")?.expect("fixed_second");
    let fst = bounds_for_label(&mut ui2, view2, "flex_first")?.expect("flex_first");
    assert!((sec.size.height.get() - 120.0).abs() < 1.0);
    assert!((fst.size.height.get() - 499.0).abs() < 1.5);

    Ok(())
}

#[test]
fn split_pane_collapsible_snap_keyboard_adjust_and_disabled_lock() -> Result<()> {
    let mut ui = Ui::new();
    let collapsed = ui.context().signal(false);
    let disabled = ui.context().signal(false);
    let size_sig = ui.context().signal(px(200.0));
    let focus_handle = FocusHandle::new();
    let collapses: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));
    let collapses_cb = Rc::clone(&collapses);

    let view = ui.mount(component(move |_| {
        let collapses_inner = Rc::clone(&collapses_cb);
        SplitPane::horizontal(
            div().w_full().h_full().label("sidebar").child(text("Side")),
            div().w_full().h_full().label("content").child(text("Main")),
        )
        .sizing(SplitSizing::FixedFirst)
        .initial_size(px(200.0))
        .size_px(size_sig)
        .min_first(px(120.0))
        .min_second(px(120.0))
        .keyboard_step(px(20.0))
        .collapsible_first(true)
        .collapsed_first(collapsed)
        .disabled(disabled)
        .focus_handle(focus_handle)
        .accessible_label("sidebar_split")
        .on_collapse_change(move |c, _| {
            collapses_inner.borrow_mut().push(c);
            Ok(())
        })
    }))?;
    accept(&mut ui, view, 601.0, 300.0)?;

    // Click handle to focus it and adjust with ArrowRight (+20px) and Shift+ArrowRight (+80px).
    let handle0 = slider_bounds(&mut ui, view, "sidebar_split")?;
    let (h0x, h0y) = center_of(handle0);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(h0x, h0y), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(h0x, h0y), PointerButton::Primary),
    )?;
    key_down(&mut ui, view, Key::Named(NamedKey::ArrowRight), false)?;
    accept(&mut ui, view, 601.0, 300.0)?;
    assert!((ui.context().read(size_sig)?.get() - 220.0).abs() < 1.0);

    key_down(&mut ui, view, Key::Named(NamedKey::ArrowRight), true)?;
    accept(&mut ui, view, 601.0, 300.0)?;
    assert!((ui.context().read(size_sig)?.get() - 300.0).abs() < 1.0);

    // Pressing Enter toggles collapse on collapsible_first, then Enter restores 300px.
    key_down(&mut ui, view, Key::Enter, false)?;
    accept(&mut ui, view, 601.0, 300.0)?;
    assert!(*ui.context().read(collapsed)?);
    assert!(bounds_for_label(&mut ui, view, "sidebar")?.is_none());

    key_down(&mut ui, view, Key::Enter, false)?;
    accept(&mut ui, view, 601.0, 300.0)?;
    assert!(!*ui.context().read(collapsed)?);
    assert!((ui.context().read(size_sig)?.get() - 300.0).abs() < 1.0);

    // Dragging handle left past min_first * 0.5 (< 60px) snaps sidebar collapsed.
    let handle = slider_bounds(&mut ui, view, "sidebar_split")?;
    let (hx, hy) = center_of(handle);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hx, hy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(30.0, hy)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(30.0, hy), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 601.0, 300.0)?;
    assert!(*ui.context().read(collapsed)?);

    // Dragging collapsed handle back open past threshold expands sidebar again.
    let handle_c = slider_bounds(&mut ui, view, "sidebar_split")?;
    let (hcx, hcy) = center_of(handle_c);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hcx, hcy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(160.0, hcy)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(160.0, hcy), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 601.0, 300.0)?;
    assert!(!*ui.context().read(collapsed)?);
    assert!((ui.context().read(size_sig)?.get() - 160.0).abs() < 2.0);
    assert_eq!(*collapses.borrow(), vec![true, false, true, false]);

    // When disabled, dragging and keyboard keys leave size unchanged.
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 601.0, 300.0)?;
    key_down(&mut ui, view, Key::Named(NamedKey::ArrowRight), false)?;
    let handle_d = slider_bounds(&mut ui, view, "sidebar_split")?;
    let (hdx, hdy) = center_of(handle_d);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hdx, hdy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(hdx + 100.0, hdy)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(hdx + 100.0, hdy), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 601.0, 300.0)?;
    assert!((ui.context().read(size_sig)?.get() - 160.0).abs() < 2.0);

    Ok(())
}

#[test]
fn split_pane_nested_horizontal_and_vertical_work_independently() -> Result<()> {
    let mut ui = Ui::new();
    let sidebar_px = ui.context().signal(px(200.0));
    let terminal_px = ui.context().signal(px(150.0));

    let view = ui.mount(component(move |_| {
        let vertical = SplitPane::vertical(
            div().w_full().h_full().label("editor"),
            div().w_full().h_full().label("terminal"),
        )
        .sizing(SplitSizing::FixedSecond)
        .initial_size(px(150.0))
        .size_px(terminal_px)
        .min_first(px(80.0))
        .min_second(px(80.0))
        .accessible_label("v_split");

        SplitPane::horizontal(div().w_full().h_full().label("nav"), vertical)
            .sizing(SplitSizing::FixedFirst)
            .initial_size(px(200.0))
            .size_px(sidebar_px)
            .min_first(px(100.0))
            .min_second(px(200.0))
            .accessible_label("h_split")
    }))?;
    accept(&mut ui, view, 800.0, 500.0)?;

    let vhandle = slider_bounds(&mut ui, view, "v_split")?;
    let (vx, vy) = center_of(vhandle);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(vx, vy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(vx, vy - 50.0)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(vx, vy - 50.0), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 800.0, 500.0)?;

    assert!((ui.context().read(terminal_px)?.get() - 200.0).abs() < 2.0);
    assert!((ui.context().read(sidebar_px)?.get() - 200.0).abs() < 1.0);

    let hhandle = slider_bounds(&mut ui, view, "h_split")?;
    let (hx, hy) = center_of(hhandle);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(hx, hy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(hx + 60.0, hy)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(hx + 60.0, hy), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 800.0, 500.0)?;

    assert!((ui.context().read(sidebar_px)?.get() - 260.0).abs() < 2.0);
    assert!((ui.context().read(terminal_px)?.get() - 200.0).abs() < 2.0);

    Ok(())
}

#[test]
fn split_pane_show_grip_is_explicit_not_inferred_from_thickness() -> Result<()> {
    fn collect_fill_sizes(draws: &[solor::Draw], out: &mut Vec<(f32, f32)>) {
        for draw in draws {
            match draw {
                solor::Draw::Fill { size, .. } => {
                    out.push((size.width.get(), size.height.get()));
                }
                solor::Draw::Group { draws, .. } => collect_fill_sizes(draws, out),
                _ => {}
            }
        }
    }

    // 1. Thick handle (8px) with show_grip = false must NOT draw a grip pill.
    let mut ui_no_grip = Ui::new();
    let view_no_grip = ui_no_grip.mount(component(|_| {
        SplitPane::horizontal(div().w_full().h_full(), div().w_full().h_full()).style_with(|s| {
            s.show_grip = false;
            s.handle_thickness = px(8.0);
            s.grip_thickness = px(4.0);
            s.grip_length = px(28.0);
        })
    }))?;
    accept(&mut ui_no_grip, view_no_grip, 300.0, 200.0)?;
    let draws_no_grip = ui_no_grip.record_frame(view_no_grip)?.into_parts().0;
    let mut fills_no_grip = Vec::new();
    collect_fill_sizes(&draws_no_grip, &mut fills_no_grip);
    assert!(
        !fills_no_grip
            .iter()
            .any(|&(w, h)| (w - 4.0).abs() < 0.1 && (h - 28.0).abs() < 0.1),
        "show_grip=false must not paint a grip pill even when handle_thickness=8px: {fills_no_grip:?}"
    );

    // 2. Thin handle (4px) with grip_thickness=4px and show_grip=true DOES draw the grip pill.
    let mut ui_with_grip = Ui::new();
    let view_with_grip = ui_with_grip.mount(component(|_| {
        SplitPane::horizontal(div().w_full().h_full(), div().w_full().h_full()).style_with(|s| {
            s.show_grip = true;
            s.handle_thickness = px(4.0);
            s.grip_thickness = px(4.0);
            s.grip_length = px(28.0);
        })
    }))?;
    accept(&mut ui_with_grip, view_with_grip, 300.0, 200.0)?;
    let draws_with_grip = ui_with_grip.record_frame(view_with_grip)?.into_parts().0;
    let mut fills_with_grip = Vec::new();
    collect_fill_sizes(&draws_with_grip, &mut fills_with_grip);
    assert!(
        fills_with_grip
            .iter()
            .any(|&(w, h)| (w - 4.0).abs() < 0.1 && (h - 28.0).abs() < 0.1),
        "show_grip=true must paint 4x28 grip pill even when handle_thickness=4px: {fills_with_grip:?}"
    );

    Ok(())
}
