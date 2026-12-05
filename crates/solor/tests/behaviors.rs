//! Behavior primitives (`Pressable`, `RovingFocus`, `Adjustable`) and touch hit slop tests.
use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use solor::{
    Adjustable, Edges, FocusHandle, Pressable, RovingFocus, RovingItem, RovingOrientation, Styled,
    Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Cancel, Down, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Orientation, SemanticAction, SemanticActionKind, SemanticNodeId},
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn touch_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_event(key: Key, state: KeyState, repeat: bool) -> KeyEvent {
    KeyEvent {
        state,
        repeat,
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

#[test]
fn touch_hit_slop_expands_touch_only_respects_clips_exact_hits_and_nearest_overlap() -> Result<()> {
    let mut ui = Ui::new();
    let hits_a = ui.context().signal(0);
    let hits_b = ui.context().signal(0);
    let hits_clipped = ui.context().signal(0);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(200.0))
            .h(px(200.0))
            .child(
                // Top row at y=20..40:
                // A is at x=20..40 (touch_min_size 40x40 => slop covers x=10..50, y=10..50)
                // gap of 12px => x=40..52
                // B is at x=52..72 (touch_hit_slop all 10 => slop covers x=42..82, y=10..50)
                // Overlap slop is x=42..50; midpoint is 46.0 (43 closer to A, 49 closer to B).
                div()
                    .flex_row()
                    .pt(px(20.0))
                    .pl(px(20.0))
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .touch_min_size(Size {
                                width: px(40.0),
                                height: px(40.0),
                            })
                            .on_click(move |cx| cx.update(hits_a, |n| *n += 1)),
                    )
                    .child(div().w(px(12.0)).h(px(20.0)))
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .touch_hit_slop(Edges::all(px(10.0)))
                            .on_click(move |cx| cx.update(hits_b, |n| *n += 1)),
                    ),
            )
            .child(
                // Clip container at (20, 80)..(60, 120), holding a 20x20 button at (20, 80)..(40, 100)
                // with huge slop=40, clipped cleanly at (20, 80)..(60, 120).
                div().pl(px(20.0)).pt(px(40.0)).child(
                    div().w(px(40.0)).h(px(40.0)).overflow_hidden().child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .touch_hit_slop(Edges::all(px(40.0)))
                            .on_click(move |cx| cx.update(hits_clipped, |n| *n += 1)),
                    ),
                ),
            )
    }))?;

    accept(&mut ui, view, 200.0, 200.0)?;

    // 1. Mouse click 4px left of A (x=16, y=30) misses A (no slop for Mouse).
    let mouse_miss = mouse_sample(1, 16.0, 30.0);
    ui.dispatch_pointer(view, Down(mouse_miss, Primary))?;
    ui.dispatch_pointer(view, Up(mouse_miss, Primary))?;
    assert_eq!(*ui.context().read(hits_a)?, 0);

    // 2. Touch tap at the exact same spot (x=16, y=30) hits A via touch_min_size!
    let touch_slop_a = touch_sample(2, 16.0, 30.0);
    ui.dispatch_pointer(view, Down(touch_slop_a, Primary))?;
    ui.dispatch_pointer(view, Up(touch_slop_a, Primary))?;
    assert_eq!(*ui.context().read(hits_a)?, 1);

    // 3. Touch tap inside overlap slop near A (x=43, y=30): dist to A=3 < dist to B=9 => hits A!
    let overlap_near_a = touch_sample(3, 43.0, 30.0);
    ui.dispatch_pointer(view, Down(overlap_near_a, Primary))?;
    ui.dispatch_pointer(view, Up(overlap_near_a, Primary))?;
    assert_eq!(*ui.context().read(hits_a)?, 2);
    assert_eq!(*ui.context().read(hits_b)?, 0);

    // 4. Touch tap inside overlap slop near B (x=49, y=30): dist to B=3 < dist to A=9 => hits B!
    let overlap_near_b = touch_sample(4, 49.0, 30.0);
    ui.dispatch_pointer(view, Down(overlap_near_b, Primary))?;
    ui.dispatch_pointer(view, Up(overlap_near_b, Primary))?;
    assert_eq!(*ui.context().read(hits_b)?, 1);

    // 5. Touch tap directly inside B's border box near its left edge (x=53, y=30) hits B even inside slop range.
    let exact_b = touch_sample(5, 53.0, 30.0);
    ui.dispatch_pointer(view, Down(exact_b, Primary))?;
    ui.dispatch_pointer(view, Up(exact_b, Primary))?;
    assert_eq!(*ui.context().read(hits_b)?, 2);

    // 6. Clipped slop: inside clip at (45, 90) hits; outside overflow_hidden clip at (65, 90) misses!
    let inside_clip = touch_sample(6, 45.0, 90.0);
    ui.dispatch_pointer(view, Down(inside_clip, Primary))?;
    ui.dispatch_pointer(view, Up(inside_clip, Primary))?;
    assert_eq!(*ui.context().read(hits_clipped)?, 1);

    let outside_clip = touch_sample(7, 65.0, 90.0);
    ui.dispatch_pointer(view, Down(outside_clip, Primary))?;
    ui.dispatch_pointer(view, Up(outside_clip, Primary))?;
    assert_eq!(*ui.context().read(hits_clipped)?, 1);

    Ok(())
}

#[test]
fn pressable_handles_pointer_enter_space_cancel_blur_disabled_and_semantic_click() -> Result<()> {
    let mut ui = Ui::new();
    let pressed = ui.context().signal(false);
    let presses = ui.context().signal(0);
    let is_disabled = ui.context().signal(false);
    let btn_handle = FocusHandle::new();

    let view = ui.mount(component(move |_| {
        div()
            .w(px(200.0))
            .h(px(100.0))
            .child(
                div()
                    .w(px(80.0))
                    .h(px(30.0))
                    .track_focus(btn_handle)
                    .disabled(is_disabled)
                    .pressable(
                        Pressable::new(move |cx| cx.update(presses, |n| *n += 1))
                            .pressed_signal(pressed),
                    ),
            )
            .child(div().focusable().w(px(80.0)).h(px(30.0)))
    }))?;

    accept(&mut ui, view, 200.0, 100.0)?;
    let root = ui.root(view)?;
    let children: Vec<_> = ui.children(view, root)?.collect();
    let btn = children[0];
    let other = children[1];

    // 1. Pointer Down sets pressed=true, Up clears pressed=false & invokes press.
    let click_p = mouse_sample(1, 20.0, 15.0);
    ui.dispatch_pointer(view, Down(click_p, Primary))?;
    assert!(*ui.context().read(pressed)?);
    assert_eq!(*ui.context().read(presses)?, 0);
    ui.dispatch_pointer(view, Up(click_p, Primary))?;
    assert!(!*ui.context().read(pressed)?);
    assert_eq!(*ui.context().read(presses)?, 1);

    // 2. Pointer Down followed by Cancel clears pressed without firing press.
    ui.dispatch_pointer(view, Down(click_p, Primary))?;
    assert!(*ui.context().read(pressed)?);
    ui.dispatch_pointer(view, Cancel(PointerId(1)))?;
    assert!(!*ui.context().read(pressed)?);
    assert_eq!(*ui.context().read(presses)?, 1);

    // 3. Keyboard Enter fires on key-down and ignores repeats.
    ui.focus(view, btn)?;
    assert!(ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down, false))?);
    assert_eq!(*ui.context().read(presses)?, 2);
    assert!(ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down, true))?);
    assert_eq!(*ui.context().read(presses)?, 2);

    // 4. Keyboard Space sets pressed on down, waits until key-up to invoke on_press.
    assert!(ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down, false))?);
    assert!(*ui.context().read(pressed)?);
    assert_eq!(*ui.context().read(presses)?, 2);
    assert!(ui.dispatch_key(view, &key_event(Key::Space, KeyState::Up, false))?);
    assert!(!*ui.context().read(pressed)?);
    assert_eq!(*ui.context().read(presses)?, 3);

    // 5. Space held then blurred resets pressed=false and does not fire on later Space Up.
    assert!(ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down, false))?);
    assert!(*ui.context().read(pressed)?);
    ui.focus(view, other)?;
    assert!(!*ui.context().read(pressed)?);
    assert_eq!(*ui.context().read(presses)?, 3);

    // 6. SemanticAction::Click invokes on_press.
    assert!(ui.dispatch_semantic_action(view, btn, SemanticAction::Click)?);
    assert_eq!(*ui.context().read(presses)?, 4);

    // 7. Disabled blocks pointer, keyboard, and semantic activation.
    ui.context().set(is_disabled, true)?;
    accept(&mut ui, view, 200.0, 100.0)?;
    ui.dispatch_pointer(view, Down(click_p, Primary))?;
    ui.dispatch_pointer(view, Up(click_p, Primary))?;
    assert!(!ui.dispatch_semantic_action(view, btn, SemanticAction::Click)?);
    assert_eq!(*ui.context().read(presses)?, 4);

    Ok(())
}

#[test]
fn roving_focus_manages_single_tab_stop_arrows_home_end_skip_disabled_and_composes_with_pressable()
-> Result<()> {
    let mut ui = Ui::new();
    let active = ui.context().signal(0usize);
    let pressed_log: Rc<RefCell<Vec<usize>>> = Default::default();
    let focus_visible_log: Rc<RefCell<Vec<(usize, bool)>>> = Default::default();

    let p_log = Rc::clone(&pressed_log);
    let fv_log = Rc::clone(&focus_visible_log);

    let view = ui.mount(component(move |_| {
        let roving = RovingFocus::bound(active)
            .orientation(RovingOrientation::Horizontal)
            .loop_navigation(true)
            .home_end(true);
        div()
            .flex_row()
            .child(div().focusable().w(px(30.0)).h(px(30.0)))
            .children((0..4).map(move |idx| {
                let p_log = Rc::clone(&p_log);
                let fv_log = Rc::clone(&fv_log);
                div()
                    .w(px(30.0))
                    .h(px(30.0))
                    .roving_item(&roving, RovingItem::new(idx).disabled(idx == 1))
                    .pressable(Pressable::new(move |_| {
                        p_log.borrow_mut().push(idx);
                        Ok(())
                    }))
                    .on_focus_visible(move |visible, _| {
                        fv_log.borrow_mut().push((idx, visible));
                        Ok(())
                    })
            }))
            .child(div().focusable().w(px(30.0)).h(px(30.0)))
    }))?;

    accept(&mut ui, view, 240.0, 50.0)?;
    let root = ui.root(view)?;
    let children: Vec<_> = ui.children(view, root)?.collect();
    let before_node = children[0];
    let items = &children[1..5];
    let after_node = children[5];

    // 1. Single Tab stop: Tab goes before -> active item (0) -> after_node (skipping items 1..3).
    assert_eq!(ui.focus_next(view)?, Some(before_node));
    assert_eq!(ui.focus_next(view)?, Some(items[0]));
    assert_eq!(ui.focus_next(view)?, Some(after_node));

    // Step back onto active item (0).
    assert_eq!(ui.focus_previous(view)?, Some(items[0]));

    // 2. ArrowRight skips disabled item 1 and moves to item 2, updating active signal & on_focus_visible.
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowRight), KeyState::Down, false),
    )?);
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(items[2]));
    assert_eq!(*ui.context().read(active)?, 2);
    assert!(
        focus_visible_log
            .borrow()
            .iter()
            .any(|&(idx, visible)| idx == 2 && visible)
    );

    // 3. ArrowRight -> item 3, then wraps around to item 0 (loop_navigation: true).
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowRight), KeyState::Down, false),
    )?);
    assert_eq!(ui.focused(view)?, Some(items[3]));
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowRight), KeyState::Down, false),
    )?);
    assert_eq!(ui.focused(view)?, Some(items[0]));

    // 4. End jumps to last enabled (item 3), Home jumps to first enabled (item 0),
    // ArrowLeft wraps backward to item 3, then skips disabled item 1 going backward from 2.
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::End), KeyState::Down, false),
    )?);
    assert_eq!(ui.focused(view)?, Some(items[3]));
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::Home), KeyState::Down, false),
    )?);
    assert_eq!(ui.focused(view)?, Some(items[0]));
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowLeft), KeyState::Down, false),
    )?);
    assert_eq!(ui.focused(view)?, Some(items[3]));
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowLeft), KeyState::Down, false),
    )?);
    assert_eq!(ui.focused(view)?, Some(items[2]));
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowLeft), KeyState::Down, false),
    )?);
    assert_eq!(ui.focused(view)?, Some(items[0]));

    // 5. RovingFocus composes cleanly with Pressable: pressing Enter activates focused roving item 0!
    assert!(ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down, false))?);
    assert_eq!(&*pressed_log.borrow(), &[0]);

    // 6. Pointer click on item 2 updates active roving index so Tab-out then Tab-back lands on item 2.
    let click_item2 = mouse_sample(1, 30.0 * 3.0 + 15.0, 15.0);
    ui.dispatch_pointer(view, Down(click_item2, Primary))?;
    ui.dispatch_pointer(view, Up(click_item2, Primary))?;
    ui.flush()?;
    assert_eq!(ui.focused(view)?, Some(items[2]));
    assert_eq!(*ui.context().read(active)?, 2);
    assert_eq!(&*pressed_log.borrow(), &[0, 2]);
    assert_eq!(ui.focus_next(view)?, Some(after_node));
    assert_eq!(ui.focus_previous(view)?, Some(items[2]));

    Ok(())
}

#[test]
fn adjustable_handles_keyboard_bounds_large_step_and_semantic_actions() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(50.0_f64);

    let view = ui.mount(component(move |_| {
        div().w(px(120.0)).h(px(40.0)).adjustable(
            Adjustable::bound(value)
                .range(0.0, 100.0)
                .step(5.0)
                .large_step(20.0)
                .orientation(Orientation::Horizontal),
        )
    }))?;

    accept(&mut ui, view, 120.0, 40.0)?;
    let slider = ui.root(view)?;
    ui.focus(view, slider)?;

    // Verify semantic attributes & actions.
    let tree = ui.semantic_tree(view)?;
    let node = &tree.nodes[&SemanticNodeId::Element(slider)];
    assert_eq!(node.numeric_value, Some(50.0));
    assert_eq!(node.min_value, Some(0.0));
    assert_eq!(node.max_value, Some(100.0));
    assert_eq!(node.step_value, Some(5.0));
    assert_eq!(node.orientation, Some(Orientation::Horizontal));
    assert!(node.actions.contains(&SemanticActionKind::Increment));
    assert!(node.actions.contains(&SemanticActionKind::Decrement));
    assert!(node.actions.contains(&SemanticActionKind::SetNumericValue));

    // Keyboard stepping: ArrowRight/ArrowUp (+5), ArrowLeft/ArrowDown (-5), PageUp (+20), PageDown (-20).
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowRight), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 55.0);
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowUp), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 60.0);
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowLeft), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 55.0);
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowDown), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 50.0);

    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::PageUp), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 70.0);
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::PageDown), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 50.0);

    // Home / End clamp at range endpoints.
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::End), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 100.0);
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::ArrowRight), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 100.0);
    assert!(ui.dispatch_key(
        view,
        &key_event(Key::Named(NamedKey::Home), KeyState::Down, false),
    )?);
    assert_eq!(*ui.context().read(value)?, 0.0);

    // Semantic actions: Increment, Decrement, SetNumericValue (and clamping out-of-bounds).
    assert!(ui.dispatch_semantic_action(view, slider, SemanticAction::Increment)?);
    assert_eq!(*ui.context().read(value)?, 5.0);
    assert!(ui.dispatch_semantic_action(view, slider, SemanticAction::Decrement)?);
    assert_eq!(*ui.context().read(value)?, 0.0);
    assert!(ui.dispatch_semantic_action(view, slider, SemanticAction::SetNumericValue(42.5))?);
    assert_eq!(*ui.context().read(value)?, 42.5);
    assert!(ui.dispatch_semantic_action(view, slider, SemanticAction::SetNumericValue(150.0))?);
    assert_eq!(*ui.context().read(value)?, 100.0);

    Ok(())
}
