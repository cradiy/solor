//! Disabled, inert, focus-trap, and focus-restoration behavior across input and focus.
use anyhow::Result;
use solor::{
    FocusHandle, Styled, Ui, ViewId, component, div,
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Scroll, Up},
        PointerKind, PointerSample, ScrollDelta,
    },
    px, rgb,
};

fn sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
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

#[test]
fn disabled_blocks_clicks_focus_tab_order_and_cancels_active_capture() -> Result<()> {
    let mut ui = Ui::new();
    let is_disabled = ui.context().signal(false);
    let capture_on_down = ui.context().signal(true);
    let clicks = ui.context().signal(0);
    let canceled = ui.context().signal(0);
    let view = ui.mount(component(move |_| {
        div()
            .child(div().focusable().size(px(20.0)))
            .child(
                div().disabled(is_disabled).child(
                    div()
                        .focusable()
                        .size(px(30.0))
                        .on_pointer_down(move |_, cx| {
                            if *cx.read(capture_on_down)? {
                                cx.capture_pointer();
                            }
                            Ok(())
                        })
                        .on_pointer_cancel(move |_, cx| cx.update(canceled, |n| *n += 1))
                        .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
                ),
            )
            .child(div().focusable().size(px(20.0)))
    }))?;
    accept(&mut ui, view, 80.0, 100.0)?;
    let root = ui.root(view)?;
    let mut children = ui.children(view, root)?;
    let first = children.next().unwrap();
    let disabled_parent = children.next().unwrap();
    let last = children.next().unwrap();
    drop(children);
    let button = ui.children(view, disabled_parent)?.next().unwrap();

    // Enabled initially: focusable, clickable, and participates in Tab order.
    assert_eq!(ui.focus_next(view)?, Some(first));
    assert_eq!(ui.focus_next(view)?, Some(button));
    assert!(ui.click(view, button)?);
    assert_eq!(*ui.context().read(clicks)?, 1);

    // Begin a captured pointer press, then disable dynamically.
    let p = sample(1, 5.0, 25.0);
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.context().set(is_disabled, true)?;
    ui.flush()?;

    // Focused element was blurred when its subtree became disabled.
    assert_eq!(ui.focused(view)?, None);
    // Programmatic focus and click are rejected.
    assert!(ui.focus(view, button).is_err());
    assert!(!ui.click(view, button)?);
    assert_eq!(*ui.context().read(clicks)?, 1);

    // Accepting the updated frame cancels the captured press.
    accept(&mut ui, view, 80.0, 100.0)?;
    assert_eq!(*ui.context().read(canceled)?, 1);

    // Pointer click and Tab navigation skip the disabled subtree.
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.dispatch_pointer(view, Up(p, Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert_eq!(ui.focused(view)?, None);

    assert_eq!(ui.focus_next(view)?, Some(first));
    assert_eq!(ui.focus_next(view)?, Some(last));
    assert_eq!(ui.focus_previous(view)?, Some(first));

    // Re-enabling restores focusability and clicks.
    ui.context().set(capture_on_down, false)?;
    ui.context().set(is_disabled, false)?;
    accept(&mut ui, view, 80.0, 100.0)?;
    assert_eq!(ui.focus_next(view)?, Some(button));
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.dispatch_pointer(view, Up(p, Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 2);
    Ok(())
}

#[test]
fn inert_blocks_input_and_focus_without_hiding_visual_draws() -> Result<()> {
    let mut ui = Ui::new();
    let is_inert = ui.context().signal(true);
    let clicks = ui.context().signal(0);
    let hovered = ui.context().signal(false);
    let scrolled = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .size(px(80.0))
            .child(
                div()
                    .inert(is_inert)
                    .size(px(40.0))
                    .bg(rgb(0x112233))
                    .overflow_scroll()
                    .on_scroll(move |_, cx| {
                        cx.set(scrolled, true)?;
                        Ok(())
                    })
                    .child(
                        div()
                            .focusable()
                            .size(px(40.0))
                            .on_hover(move |inside, cx| cx.set(hovered, inside))
                            .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
                    ),
            )
            .child(div().focusable().size(px(20.0)))
    }))?;
    accept(&mut ui, view, 80.0, 80.0)?;
    let root = ui.root(view)?;
    let mut children = ui.children(view, root)?;
    let inert_box = children.next().unwrap();
    let outside = children.next().unwrap();
    drop(children);
    let inert_child = ui.children(view, inert_box)?.next().unwrap();

    // Visual draws are still produced while inert.
    let frame = ui.record_frame(view)?;
    assert!(!frame.draws().is_empty());

    // Pointer, hover, scroll, focus, and Tab order ignore the inert subtree.
    let p = sample(1, 10.0, 10.0);
    ui.dispatch_pointer(view, Move(p))?;
    ui.dispatch_pointer(view, Down(p, Primary))?;
    ui.dispatch_pointer(view, Up(p, Primary))?;
    ui.dispatch_pointer(
        view,
        Scroll(
            p,
            ScrollDelta {
                x: px(0.0),
                y: px(10.0),
            },
        ),
    )?;
    assert!(!*ui.context().read(hovered)?);
    assert_eq!(*ui.context().read(clicks)?, 0);
    assert!(!*ui.context().read(scrolled)?);
    assert!(ui.focus(view, inert_child).is_err());
    assert_eq!(ui.focus_next(view)?, Some(outside));
    assert_eq!(ui.focus_next(view)?, Some(outside));

    // Lifting inertness restores interaction; re-applying blurs focused descendant.
    ui.context().set(is_inert, false)?;
    accept(&mut ui, view, 80.0, 80.0)?;
    ui.focus(view, inert_child)?;
    assert_eq!(ui.focused(view)?, Some(inert_child));

    ui.context().set(is_inert, true)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, None);
    Ok(())
}

#[test]
fn focus_trap_cycles_within_active_scope_and_supports_nested_traps() -> Result<()> {
    let mut ui = Ui::new();
    let show_outer = ui.context().signal(false);
    let show_inner = ui.context().signal(false);
    let outer_a = FocusHandle::new();
    let outer_b = FocusHandle::new();
    let inner_a = FocusHandle::new();
    let inner_b = FocusHandle::new();
    let background = FocusHandle::new();

    let view = ui.mount(component(move |_| {
        div()
            .child(div().track_focus(background))
            .child_when(show_outer, move || {
                div()
                    .focus_trap(true)
                    .restore_focus(true)
                    .child(div().track_focus(outer_a).auto_focus())
                    .child(div().track_focus(outer_b))
                    .child_when(show_inner, move || {
                        div()
                            .focus_trap(true)
                            .restore_focus(true)
                            .child(div().track_focus(inner_a).auto_focus())
                            .child(div().track_focus(inner_b))
                    })
            })
    }))?;
    ui.flush()?;
    let root = ui.root(view)?;
    let bg_id = ui.children(view, root)?.next().unwrap();
    ui.focus(view, bg_id)?;
    assert_eq!(ui.focused(view)?, Some(bg_id));

    // Opening outer trap captures prior focus; Tab enters the trap and cycles within it.
    ui.context().set(show_outer, true)?;
    ui.flush()?;
    let outer_dialog = ui.children(view, root)?.nth(1).unwrap();
    let mut outer_children = ui.children(view, outer_dialog)?;
    let outer_a_id = outer_children.next().unwrap();
    let outer_b_id = outer_children.next().unwrap();
    drop(outer_children);
    assert_eq!(ui.focus_next(view)?, Some(outer_a_id));

    assert_eq!(ui.focus_next(view)?, Some(outer_b_id));
    assert_eq!(ui.focus_next(view)?, Some(outer_a_id));
    assert_eq!(ui.focus_previous(view)?, Some(outer_b_id));

    // Opening nested inner trap saves outer_b_id and traps Tab inside inner_a <-> inner_b.
    ui.context().set(show_inner, true)?;
    ui.flush()?;
    let inner_dialog = ui.children(view, outer_dialog)?.nth(2).unwrap();
    let mut inner_children = ui.children(view, inner_dialog)?;
    let inner_a_id = inner_children.next().unwrap();
    let inner_b_id = inner_children.next().unwrap();
    drop(inner_children);
    ui.focus(view, inner_a_id)?;
    assert_eq!(ui.focused(view)?, Some(inner_a_id));

    assert_eq!(ui.focus_next(view)?, Some(inner_b_id));
    assert_eq!(ui.focus_next(view)?, Some(inner_a_id));

    // Closing inner trap restores focus to outer_b_id and resumes outer trap.
    ui.context().set(show_inner, false)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(outer_b_id));
    assert_eq!(ui.focus_next(view)?, Some(outer_a_id));

    // Closing outer trap restores focus to background.
    ui.context().set(show_outer, false)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(bg_id));
    Ok(())
}

#[test]
fn restore_focus_handles_visibility_toggle_and_respects_external_focus_change() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .child(div().focusable())
            .child(div().focusable())
            .child(
                div()
                    .visible_when(open)
                    .focus_trap(true)
                    .restore_focus(true)
                    .child(div().focusable()),
            )
    }))?;
    ui.flush()?;
    let root = ui.root(view)?;
    let mut children = ui.children(view, root)?;
    let trigger = children.next().unwrap();
    let other = children.next().unwrap();
    let modal = children.next().unwrap();
    drop(children);
    let modal_btn = ui.children(view, modal)?.next().unwrap();

    // Open while trigger is focused, move focus inside modal, then hide modal -> restores trigger.
    ui.focus(view, trigger)?;
    ui.context().set(open, true)?;
    ui.flush()?;
    ui.focus(view, modal_btn)?;
    assert_eq!(ui.focused(view)?, Some(modal_btn));

    ui.context().set(open, false)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(trigger));

    // Reopen, then move focus externally to `other` before hiding -> keeps `other`.
    ui.context().set(open, true)?;
    ui.flush()?;
    ui.focus(view, other)?;
    ui.context().set(open, false)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(other));
    Ok(())
}

#[test]
fn focus_after_revealing_a_target_respects_a_later_focus_choice() -> Result<()> {
    let mut ui = Ui::new();
    let shown = ui.context().signal(false);
    let target = FocusHandle::new();
    let view = ui.mount(component(move |_| {
        div()
            .auto_focus()
            .on_click(move |cx| {
                cx.set(shown, true)?;
                cx.focus(target)
            })
            .child(div().visible_when(shown).track_focus(target))
            .child(div().focusable())
    }))?;
    ui.flush()?;
    let root = ui.root(view)?;
    let field = ui.children(view, root)?.next().unwrap();
    let other = ui.children(view, root)?.nth(1).unwrap();
    ui.click(view, root)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(field));

    ui.context().set(shown, false)?;
    ui.flush()?;
    ui.click(view, root)?;
    ui.focus(view, other)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(other));
    Ok(())
}

#[test]
fn flush_settles_auto_focus_and_restore_focus_with_simultaneous_inert_background() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        div()
            .child(div().inert(open).child(div().focusable()))
            .child_when(open, || {
                div()
                    .focus_trap(true)
                    .restore_focus(true)
                    .child(div().auto_focus())
            })
    }))?;
    ui.flush()?;
    let root = ui.root(view)?;
    let bg = ui.children(view, root)?.next().unwrap();
    let opener = ui.children(view, bg)?.next().unwrap();

    ui.focus(view, opener)?;
    assert_eq!(ui.focused(view)?, Some(opener));

    // Opening sets background inert and mounts the modal in one flush -> modal receives auto_focus.
    ui.context().set(open, true)?;
    ui.flush()?;
    let modal = ui.children(view, root)?.nth(1).unwrap();
    let modal_btn = ui.children(view, modal)?.next().unwrap();
    assert_eq!(ui.focused(view)?, Some(modal_btn));

    // Closing unmounts the modal and clears background inertness in one flush -> opener restored.
    ui.context().set(open, false)?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(opener));
    Ok(())
}
