//! Integration tests for [`Tooltip`], [`TooltipHandle`], [`TooltipPart`], and [`TooltipSide`].
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, NodeId, SharedString, Signal, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifier, Modifiers, NamedKey, with_command_modifier},
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticNodeId},
};
use solor_widgets::{
    Button, ResolveContext, ThemeRuntime, ThemeStore, Token, Tooltip, TooltipHandle, TooltipPart,
    TooltipSide, WidgetStyled, default_styles, default_theme, provide_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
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

fn collect_subtree_labels(ui: &Ui, view: ViewId, root: NodeId) -> Result<Vec<String>> {
    let tree = ui.semantic_tree(view)?;
    let mut labels = Vec::new();
    let mut stack = vec![SemanticNodeId::Element(root)];
    while let Some(id) = stack.pop() {
        let Some(sem) = tree.nodes.get(&id) else {
            continue;
        };
        if let Some(label) = sem.label.as_deref() {
            labels.push(label.to_string());
        }
        for &child in sem.children.iter().rev() {
            stack.push(child);
        }
    }
    Ok(labels)
}

fn view_rect(ui: &Ui, view: ViewId, target: NodeId) -> Result<SurfaceRect> {
    let tree = ui.semantic_tree(view)?;
    tree.nodes
        .get(&SemanticNodeId::Element(target))
        .and_then(|n| n.bounds)
        .ok_or_else(|| anyhow::anyhow!("laid-out bounds not found for node"))
}

fn rect_center(rect: SurfaceRect) -> (f32, f32) {
    (
        rect.origin.x.get() + rect.size.width.get() * 0.5,
        rect.origin.y.get() + rect.size.height.get() * 0.5,
    )
}

fn collect_group_alphas(draws: &[Draw], out: &mut Vec<u8>) {
    for draw in draws {
        if let Draw::Group { alpha, draws, .. } = draw {
            out.push(*alpha);
            collect_group_alphas(draws, out);
        }
    }
}

#[test]
fn tooltip_recipe_validates_parts_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    let recipe = styles.recipe("tooltip")?;
    assert!(recipe.parts.contains("shortcut"));

    for mode in ["light", "dark"] {
        let context = ResolveContext::new(&theme, mode, "neutral")?;
        Tooltip::new("Save file", Button::new("Save"))
            .shortcut("Ctrl+S")
            .part(TooltipPart::Shortcut, |s| {
                s.text_color(Token::new("foreground_muted"))
                    .text_size(px(12.0))
            })
            .validate(&context, &styles)?;

        assert!(
            Tooltip::new("Invalid variant", Button::new("Save"))
                .variant("nonexistent")
                .validate(&context, &styles)
                .is_err()
        );
        assert!(
            Tooltip::new("Invalid token", Button::new("Save"))
                .part(TooltipPart::Shortcut, |s| {
                    s.text_color(Token::new("missing_token"))
                })
                .validate(&context, &styles)
                .is_err()
        );
    }

    Ok(())
}

#[test]
fn tooltip_hover_click_dismiss_escape_and_disabled() -> Result<()> {
    let pressed = Rc::new(Cell::new(0u32));
    let disabled_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let text_slot: Rc<Cell<Option<Signal<SharedString>>>> = Rc::new(Cell::new(None));

    let mut ui = Ui::new();
    let view = {
        let pressed = Rc::clone(&pressed);
        let disabled_slot = Rc::clone(&disabled_slot);
        let text_slot = Rc::clone(&text_slot);
        ui.mount(component(move |cx| {
            let store = ThemeStore::new(default_theme(), "light").unwrap();
            let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();
            let tip_disabled = cx.signal(false);
            let tip_text = cx.signal(SharedString::from("Save document"));
            disabled_slot.set(Some(tip_disabled));
            text_slot.set(Some(tip_text));

            let btn = Button::new("Save").on_press({
                let pressed = Rc::clone(&pressed);
                move |_| {
                    pressed.set(pressed.get() + 1);
                    Ok(())
                }
            });

            provide_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Tooltip::new(tip_text, btn)
                            .shortcut("Ctrl+S")
                            .show_delay(Duration::ZERO)
                            .hide_delay(Duration::ZERO)
                            .transition_duration(Duration::ZERO)
                            .disabled(tip_disabled),
                    ),
            )
        }))?
    };

    accept(&mut ui, view, 640.0, 400.0)?;
    assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());

    let btn_node = find_nodes_by_role(&ui, view, Role::Button)?[0];
    let (bx, by) = rect_center(view_rect(&ui, view, btn_node)?);

    // 1. Hover shows tooltip immediately when show_delay is zero.
    ui.dispatch_pointer(view, Move(mouse_sample(1, bx, by)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    let tips = find_nodes_by_role(&ui, view, Role::Tooltip)?;
    assert_eq!(tips.len(), 1);
    let tree = ui.semantic_tree(view)?;
    assert_eq!(
        tree.nodes
            .get(&SemanticNodeId::Element(tips[0]))
            .and_then(|n| n.label.as_deref()),
        Some("Save document")
    );

    // 2. Clicking the wrapped button dismisses tooltip AND fires button press.
    ui.dispatch_pointer(view, Down(mouse_sample(1, bx, by), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, bx, by), Primary))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    assert_eq!(pressed.get(), 1);
    assert!(
        find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty(),
        "clicking target should dismiss tooltip without consuming click"
    );

    // 3. Moving pointer away and back clears dismissed suppression and shows tooltip again.
    ui.dispatch_pointer(view, Move(mouse_sample(1, 4.0, 4.0)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    ui.dispatch_pointer(view, Move(mouse_sample(1, bx, by)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    assert_eq!(find_nodes_by_role(&ui, view, Role::Tooltip)?.len(), 1);

    // 4. Pressing Escape dismisses visible tooltip until leaving and re-entering.
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());

    // Leave clears tooltip suppression and verifies leave hides.
    ui.dispatch_pointer(view, Move(mouse_sample(1, 4.0, 4.0)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    ui.dispatch_pointer(view, Move(mouse_sample(1, bx, by)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    assert_eq!(find_nodes_by_role(&ui, view, Role::Tooltip)?.len(), 1);

    // 5. Setting disabled(true) closes tooltip immediately while target stays clickable.
    let disabled_sig = disabled_slot.take().unwrap();
    {
        let mut cx = ui.context();
        cx.set(disabled_sig, true)?;
    }
    accept(&mut ui, view, 640.0, 400.0)?;
    assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());

    ui.dispatch_pointer(view, Down(mouse_sample(1, bx, by), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, bx, by), Primary))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    assert_eq!(pressed.get(), 2, "wrapped button must remain interactive");
    assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());

    // 6. Re-enable and verify empty text also suppresses tooltip.
    let text_sig = text_slot.take().unwrap();
    {
        let mut cx = ui.context();
        cx.set(disabled_sig, false)?;
        cx.set(text_sig, SharedString::from(""))?;
    }
    ui.dispatch_pointer(view, Move(mouse_sample(1, 4.0, 4.0)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    ui.dispatch_pointer(view, Move(mouse_sample(1, bx, by)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());

    Ok(())
}

#[test]
fn tooltip_keyboard_focus_visible_shows_immediately_despite_show_delay() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").unwrap();
        let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();

        provide_theme(
            runtime,
            div().w_full().h_full().p(px(24.0)).child(
                Tooltip::new("Keyboard hint", Button::new("Focus Target"))
                    .show_delay(Duration::from_secs(10))
                    .hide_delay(Duration::ZERO)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;

    accept(&mut ui, view, 500.0, 300.0)?;
    assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());

    // Tab moves keyboard focus to the wrapped button -> tooltip opens immediately despite 10s show_delay.
    ui.dispatch_key(view, &key_down(NamedKey::Tab.into()))?;
    accept(&mut ui, view, 500.0, 300.0)?;
    assert_eq!(find_nodes_by_role(&ui, view, Role::Tooltip)?.len(), 1);

    // Blur hides tooltip when focus leaves.
    ui.blur(view)?;
    accept(&mut ui, view, 500.0, 300.0)?;
    assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());

    Ok(())
}

#[test]
fn tooltip_sides_placement_and_shortcut_rendering() -> Result<()> {
    for side in [
        TooltipSide::Top,
        TooltipSide::Bottom,
        TooltipSide::Left,
        TooltipSide::Right,
    ] {
        let handle_slot: Rc<Cell<Option<TooltipHandle>>> = Rc::new(Cell::new(None));
        let mut ui = Ui::new();
        let view = {
            let handle_slot = Rc::clone(&handle_slot);
            ui.mount(component(move |cx| {
                let store = ThemeStore::new(default_theme(), "light").unwrap();
                let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();
                let handle = TooltipHandle::new(cx);
                handle_slot.set(Some(handle.clone()));

                provide_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Tooltip::new("Placement check", Button::new("Anchor"))
                                .shortcut("Ctrl+K")
                                .side(side)
                                .gap(px(10.0))
                                .show_delay(Duration::ZERO)
                                .hide_delay(Duration::ZERO)
                                .transition_duration(Duration::ZERO)
                                .handle(handle),
                        ),
                )
            }))?
        };

        accept(&mut ui, view, 800.0, 600.0)?;
        let handle = handle_slot.take().expect("tooltip handle");
        let btn_node = find_nodes_by_role(&ui, view, Role::Button)?[0];
        let btn_rect = view_rect(&ui, view, btn_node)?;
        let (bx, by) = rect_center(btn_rect);

        ui.dispatch_pointer(view, Move(mouse_sample(1, bx, by)))?;
        accept(&mut ui, view, 800.0, 600.0)?;
        {
            let cx = ui.context();
            assert!(*cx.read(handle.visible_signal())?);
        }

        let tip_node = find_nodes_by_role(&ui, view, Role::Tooltip)?[0];
        let tip_rect = view_rect(&ui, view, tip_node)?;

        match side {
            TooltipSide::Top => assert!(
                tip_rect.origin.y.get() + tip_rect.size.height.get() <= btn_rect.origin.y.get(),
                "Top tooltip should sit above button: tip={tip_rect:?}, btn={btn_rect:?}"
            ),
            TooltipSide::Bottom => assert!(
                tip_rect.origin.y.get() >= btn_rect.origin.y.get() + btn_rect.size.height.get(),
                "Bottom tooltip should sit below button: tip={tip_rect:?}, btn={btn_rect:?}"
            ),
            TooltipSide::Left => assert!(
                tip_rect.origin.x.get() + tip_rect.size.width.get() <= btn_rect.origin.x.get(),
                "Left tooltip should sit left of button: tip={tip_rect:?}, btn={btn_rect:?}"
            ),
            TooltipSide::Right => assert!(
                tip_rect.origin.x.get() >= btn_rect.origin.x.get() + btn_rect.size.width.get(),
                "Right tooltip should sit right of button: tip={tip_rect:?}, btn={btn_rect:?}"
            ),
        }

        let labels = collect_subtree_labels(&ui, view, tip_node)?;
        assert!(
            labels.iter().any(|l| l == "Ctrl+K"),
            "shortcut text missing from tooltip labels: {labels:?}"
        );

        // Imperative dismiss via TooltipHandle.
        {
            let mut cx = ui.context();
            handle.dismiss(&mut cx)?;
        }
        accept(&mut ui, view, 800.0, 600.0)?;
        {
            let cx = ui.context();
            assert!(!*cx.read(handle.visible_signal())?);
        }
        assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());
    }

    Ok(())
}

#[test]
fn tooltip_fade_in_starts_immediately_and_settles() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").unwrap();
        let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();

        provide_theme(
            runtime,
            div()
                .w_full()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Tooltip::new(
                        "Smooth hint",
                        div().w(px(120.0)).h(px(36.0)).role(Role::Button),
                    )
                    .show_delay(Duration::ZERO)
                    .transition_duration(Duration::from_millis(120)),
                ),
        )
    }))?;

    accept(&mut ui, view, 640.0, 400.0)?;
    let btn_node = find_nodes_by_role(&ui, view, Role::Button)?[0];
    let (bx, by) = rect_center(view_rect(&ui, view, btn_node)?);

    ui.dispatch_pointer(view, Move(mouse_sample(1, bx, by)))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(640.0),
            height: px(400.0),
        },
    )?;
    let frame1 = ui.record_frame(view)?;
    assert!(
        frame1.requests_animation_frame(),
        "fading tooltip should request animation frame on first paint"
    );
    let (draws1, ptr1) = frame1.into_parts();
    ui.accept_pointer_frame(ptr1)?;

    let mut alphas1 = Vec::new();
    collect_group_alphas(&draws1, &mut alphas1);
    assert!(
        alphas1.iter().any(|&a| a > 0 && a < 255),
        "first frame should have non-zero partial fade alpha, got {alphas1:?}"
    );

    // Advance past 120ms duration and confirm animation settles cleanly.
    std::thread::sleep(Duration::from_millis(140));
    ui.dispatch_frame(view, Duration::from_millis(140))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(640.0),
            height: px(400.0),
        },
    )?;
    let frame2 = ui.record_frame(view)?;
    assert!(
        !frame2.requests_animation_frame(),
        "settled tooltip should stop requesting animation frames"
    );
    let (draws2, ptr2) = frame2.into_parts();
    ui.accept_pointer_frame(ptr2)?;

    let mut alphas2 = Vec::new();
    collect_group_alphas(&draws2, &mut alphas2);
    assert!(
        !alphas2.iter().any(|&a| a < 255),
        "settled tooltip should have full opacity (no <255 group), got {alphas2:?}"
    );

    Ok(())
}

#[test]
fn tooltip_platform_shortcut_hint_and_escape_bubbles_to_cancel_pending_hover() -> Result<()> {
    // 1. Typed Shortcut formats dynamically via host modifier policy ("Cmd+S" vs "Ctrl+S").
    for (cmd_mode, expected) in [(false, "Ctrl+S"), (true, "Cmd+S")] {
        with_command_modifier(cmd_mode, || -> Result<()> {
            let mut ui = Ui::new();
            let handle_slot = Rc::new(Cell::new(None));
            let handle_out = Rc::clone(&handle_slot);
            let view = ui.mount(component(move |cx| {
                let handle = TooltipHandle::new(cx);
                handle_out.set(Some(handle.clone()));
                div()
                    .w(px(640.0))
                    .h(px(400.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Tooltip::new("Save", Button::new("Save Button"))
                            .shortcut(Key::S.with(Modifier::Secondary))
                            .show_delay(Duration::ZERO)
                            .transition_duration(Duration::ZERO)
                            .handle(handle),
                    )
            }))?;

            accept(&mut ui, view, 640.0, 400.0)?;
            let btn = find_nodes_by_role(&ui, view, Role::Button)?[0];
            let (bx, by) = rect_center(view_rect(&ui, view, btn)?);
            ui.dispatch_pointer(view, Move(mouse_sample(1, bx, by)))?;
            accept(&mut ui, view, 640.0, 400.0)?;

            let tip = find_nodes_by_role(&ui, view, Role::Tooltip)?[0];
            let labels = collect_subtree_labels(&ui, view, tip)?;
            assert!(
                labels.iter().any(|l| l == expected),
                "expected {expected:?} in {labels:?}"
            );
            Ok(())
        })?;
    }

    // 2. Pressing Escape on focused wrapped button bubbles up to Tooltip and cancels pending show_delay.
    let mut ui = Ui::new();
    let handle_slot = Rc::new(Cell::new(None));
    let handle_out = Rc::clone(&handle_slot);
    let view = ui.mount(component(move |cx| {
        let handle = TooltipHandle::new(cx);
        handle_out.set(Some(handle.clone()));
        div()
            .w(px(640.0))
            .h(px(400.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Tooltip::new("Delayed hint", Button::new("Hover Target"))
                    .show_delay(Duration::from_millis(45))
                    .transition_duration(Duration::ZERO)
                    .handle(handle),
            )
    }))?;

    accept(&mut ui, view, 640.0, 400.0)?;
    let handle = handle_slot.take().unwrap();
    let btn = find_nodes_by_role(&ui, view, Role::Button)?[0];
    let (bx, by) = rect_center(view_rect(&ui, view, btn)?);
    ui.dispatch_pointer(view, Move(mouse_sample(1, bx, by)))?;
    accept(&mut ui, view, 640.0, 400.0)?;
    assert!(!*ui.context().read(handle.visible_signal())?);

    ui.focus(view, btn)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    std::thread::sleep(Duration::from_millis(65));
    accept(&mut ui, view, 640.0, 400.0)?;
    assert!(
        !*ui.context().read(handle.visible_signal())?,
        "Escape bubbling from focused child should cancel pending tooltip show_delay"
    );
    assert!(find_nodes_by_role(&ui, view, Role::Tooltip)?.is_empty());

    Ok(())
}
