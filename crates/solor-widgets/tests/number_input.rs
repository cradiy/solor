//! Integration tests for [`NumberInput`] numeric spin behavior, scrubbing, text editing,
//! keyboard bindings, and accessibility semantics.
use std::time::Duration;

use anyhow::Result;
use solor::{
    IntoElement, NodeId, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::Size,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Cancel, Down, Move, Scroll, Up},
        PointerKind, PointerSample, ScrollDelta,
    },
    px,
    semantics::{Role, SemanticAction, SemanticNodeId},
    style::Cursor,
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    Button, ControlSize, NumberInput, NumberInputAction, NumberInputSpec, NumberInputState,
    NumberStepperStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, provide_widget_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32, modifiers: Modifiers) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers,
    }
}

fn key_down_with(key: Key, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        modifiers,
        ..KeyEvent::new(key, KeyState::Down)
    }
}

fn key_down(key: Key) -> KeyEvent {
    key_down_with(key, Modifiers::default())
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

fn find_button_by_label(ui: &Ui, view: ViewId, label: &str) -> Result<NodeId> {
    let tree = ui.semantic_tree(view)?;
    find_nodes_by_role(ui, view, Role::Button)?
        .into_iter()
        .find(|&id| {
            tree.get(SemanticNodeId::Element(id))
                .and_then(|n| n.label.as_deref())
                == Some(label)
        })
        .ok_or_else(|| anyhow::anyhow!("missing button labeled {label:?}"))
}

#[test]
fn number_input_appearance_styles_and_custom_hooks_resolve() -> Result<()> {
    let mut ui = Ui::new();
    for variant in ["default", "invalid", "filled", "subtle"] {
        for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
            let style = UnstyledTheme.number_input_style(
                NumberInputSpec {
                    variant: Some(variant),
                    size,
                    full_width: false,
                },
                NumberInputState::default(),
            );
            assert!(style.height.get() > 0.0);
            assert!(style.stepper_width.get() > 0.0);

            let _widget = NumberInput::new()
                .variant(variant)
                .size(size)
                .w(px(180.0))
                .style_with(|s, _| {
                    s.input_padding_x = px(8.0);
                    s.stepper_width = px(22.0);
                })
                .decorate(|d, _| Ok(d.into_element()));
        }
    }
    let view = ui.mount(component(|_| {
        NumberInput::new()
            .variant("filled")
            .size(ControlSize::Sm)
            .w(px(180.0))
            .style_with(|s, _| s.stepper_width = px(22.0))
    }))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    Ok(())
}

#[test]
fn uncontrolled_and_controlled_initial_formatting_and_spinbutton_semantics() -> Result<()> {
    let mut ui = Ui::new();
    let controlled = ui.context().signal(12.5_f64);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div()
                .w(px(480.0))
                .h(px(220.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    NumberInput::new()
                        .default_value(25.0)
                        .range(0.0, 100.0)
                        .step(5.0)
                        .precision(1)
                        .accessible_label("Opacity"),
                )
                .child(
                    NumberInput::new()
                        .value(controlled)
                        .precision(2)
                        .stepper(NumberStepperStyle::Split)
                        .accessible_label("Price"),
                ),
        )
    }))?;

    accept(&mut ui, view, 480.0, 220.0)?;
    let spins = find_nodes_by_role(&ui, view, Role::SpinButton)?;
    assert_eq!(spins.len(), 2);

    let tree = ui.semantic_tree(view)?;
    let first = tree
        .get(SemanticNodeId::Element(spins[0]))
        .expect("first spin");
    assert_eq!(first.label.as_deref(), Some("Opacity"));
    assert_eq!(first.numeric_value, Some(25.0));
    assert_eq!(first.min_value, Some(0.0));
    assert_eq!(first.max_value, Some(100.0));
    assert_eq!(first.step_value, Some(5.0));

    let inputs = find_nodes_by_role(&ui, view, Role::TextInput)?;
    assert_eq!(inputs.len(), 2);
    assert_eq!(
        tree.get(SemanticNodeId::Element(inputs[0]))
            .and_then(|n| n.value.as_deref()),
        Some("25.0")
    );
    assert_eq!(
        tree.get(SemanticNodeId::Element(inputs[1]))
            .and_then(|n| n.value.as_deref()),
        Some("12.50")
    );
    Ok(())
}

#[test]
fn stepper_buttons_increment_decrement_clamp_and_wrap() -> Result<()> {
    let mut ui = Ui::new();
    let clamped_changes = ui.context().signal(Vec::<f64>::new());
    let wrapped_val = ui.context().signal(12.0_f64);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div()
                .w(px(500.0))
                .h(px(220.0))
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    NumberInput::new()
                        .default_value(9.0)
                        .range(0.0, 10.0)
                        .step(1.0)
                        .accessible_label("Clamped")
                        .on_change(move |v, cx| {
                            cx.update_in_place(clamped_changes, |list| list.push(v))
                        }),
                )
                .child(
                    NumberInput::new()
                        .value(wrapped_val)
                        .range(1.0, 12.0)
                        .step(1.0)
                        .wrap(true)
                        .stepper(NumberStepperStyle::Split)
                        .accessible_label("Month")
                        .on_change(move |v, cx| cx.set(wrapped_val, v)),
                ),
        )
    }))?;

    accept(&mut ui, view, 500.0, 220.0)?;

    let inc_buttons = find_nodes_by_role(&ui, view, Role::Button)?
        .into_iter()
        .filter(|&id| {
            ui.semantic_tree(view)
                .ok()
                .and_then(|t| {
                    t.get(SemanticNodeId::Element(id))
                        .and_then(|n| n.label.clone())
                })
                .as_deref()
                == Some("Increment")
        })
        .collect::<Vec<_>>();
    let dec_buttons = find_nodes_by_role(&ui, view, Role::Button)?
        .into_iter()
        .filter(|&id| {
            ui.semantic_tree(view)
                .ok()
                .and_then(|t| {
                    t.get(SemanticNodeId::Element(id))
                        .and_then(|n| n.label.clone())
                })
                .as_deref()
                == Some("Decrement")
        })
        .collect::<Vec<_>>();
    assert_eq!(inc_buttons.len(), 2);
    assert_eq!(dec_buttons.len(), 2);

    // Click first Increment: 9 -> 10 (clamped ceiling), then Increment becomes disabled.
    assert!(ui.click(view, inc_buttons[0])?);
    accept(&mut ui, view, 500.0, 220.0)?;
    assert_eq!(*ui.context().read(clamped_changes)?, vec![10.0]);
    let tree = ui.semantic_tree(view)?;
    assert!(
        tree.get(SemanticNodeId::Element(inc_buttons[0]))
            .expect("inc btn")
            .disabled
    );
    assert!(!ui.click(view, inc_buttons[0])?);
    accept(&mut ui, view, 500.0, 220.0)?;
    assert_eq!(*ui.context().read(clamped_changes)?, vec![10.0]);

    // Click second Increment (Split, wrap=true): 12 -> 1, then Decrement: 1 -> 12.
    assert!(ui.click(view, inc_buttons[1])?);
    accept(&mut ui, view, 500.0, 220.0)?;
    assert_eq!(*ui.context().read(wrapped_val)?, 1.0);

    assert!(ui.click(view, dec_buttons[1])?);
    accept(&mut ui, view, 500.0, 220.0)?;
    assert_eq!(*ui.context().read(wrapped_val)?, 12.0);
    Ok(())
}

#[test]
fn tiny_steps_reach_the_bound_and_update_the_controlled_field() -> Result<()> {
    for (precision, expected) in [(None, "0.00000000000002"), (Some(15), "0.000000000000020")] {
        let mut ui = Ui::new();
        let value = ui.context().signal(1e-14);
        let view = ui.mount(component(move |cx| {
            let input = NumberInput::new()
                .value(value)
                .step(1e-14)
                .range(0.0, 2e-14)
                .wrap(true)
                .on_change(move |v, cx| cx.set(value, v));
            let input = match precision {
                Some(p) => input.precision(p),
                None => input,
            };
            provide_widget_theme(WidgetThemeRuntime::new(cx, NeutralTheme::light()), input)
        }))?;
        accept(&mut ui, view, 320.0, 80.0)?;
        let field = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
        ui.focus(view, field)?;
        assert!(ui.dispatch_key(view, &key_down(Key::ArrowUp))?);
        accept(&mut ui, view, 320.0, 80.0)?;
        assert_eq!(*ui.context().read(value)?, 2e-14);
        let tree = ui.semantic_tree(view)?;
        assert_eq!(
            tree.get(SemanticNodeId::Element(field))
                .unwrap()
                .value
                .as_deref(),
            Some(expected)
        );
        assert!(ui.dispatch_key(view, &key_down(Key::ArrowUp))?);
        assert_eq!(*ui.context().read(value)?, 0.0);
    }
    Ok(())
}

#[test]
fn keyboard_stepping_commit_revert_and_custom_key_bindings() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(10.0_f64);
    let committed = ui.context().signal(Vec::<f64>::new());

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div().w(px(420.0)).h(px(160.0)).p(px(16.0)).child(
                NumberInput::new()
                    .value(value)
                    .range(0.0, 100.0)
                    .step(1.0)
                    .large_step(10.0)
                    .key_binding(Key::F5, NumberInputAction::IncrementLarge)
                    .on_change(move |v, cx| cx.set(value, v))
                    .on_commit(move |v, cx| cx.update_in_place(committed, |list| list.push(v))),
            ),
        )
    }))?;

    accept(&mut ui, view, 420.0, 160.0)?;
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 420.0, 160.0)?;

    // ArrowUp (+1 -> 11), Shift+ArrowUp (+10 -> 21), PageDown (-10 -> 11), F5 (+10 -> 21).
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowUp))?);
    assert_eq!(*ui.context().read(value)?, 11.0);
    assert!(ui.dispatch_key(
        view,
        &key_down_with(
            Key::ArrowUp,
            Modifiers {
                shift: true,
                ..Default::default()
            }
        )
    )?);
    assert_eq!(*ui.context().read(value)?, 21.0);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::PageDown)))?);
    assert_eq!(*ui.context().read(value)?, 11.0);
    assert!(ui.dispatch_key(view, &key_down(Key::F5))?);
    assert_eq!(*ui.context().read(value)?, 21.0);

    // Clear text, type "77", press Escape -> reverts back to "21".
    assert!(ui.dispatch_key(
        view,
        &key_down_with(Key::Character('a'), Modifiers::secondary_key(),)
    )?);
    for ch in ['7', '7'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    assert!(ui.dispatch_key(view, &key_down(Key::Escape))?);
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(value)?, 21.0);
    let tree = ui.semantic_tree(view)?;
    assert_eq!(
        tree.get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("21")
    );

    // Type "45" and press Enter -> commits 45.0.
    assert!(ui.dispatch_key(
        view,
        &key_down_with(Key::Character('a'), Modifiers::secondary_key(),)
    )?);
    for ch in ['4', '5'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(value)?, 45.0);
    assert_eq!(*ui.context().read(committed)?, vec![45.0]);
    Ok(())
}

#[test]
fn text_editing_commit_blur_clamping_and_invalid_revert() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(0.1_f64);
    let commits = ui.context().signal(Vec::<f64>::new());

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div()
                .w(px(480.0))
                .h(px(160.0))
                .p(px(16.0))
                .flex()
                .flex_row()
                .gap(px(16.0))
                .child(
                    NumberInput::new()
                        .value(value)
                        .range(0.0, 1.0)
                        .step(0.2)
                        .on_change(move |v, cx| cx.set(value, v))
                        .on_commit(move |v, cx| cx.update_in_place(commits, |list| list.push(v))),
                )
                .child(Button::new("Other")),
        )
    }))?;

    accept(&mut ui, view, 480.0, 160.0)?;
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    let other_btn = find_button_by_label(&ui, view, "Other")?;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 480.0, 160.0)?;

    // ArrowUp on 0.1 with step 0.2 -> clean 0.3 (no 0.30000000000000004 float drift).
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowUp))?);
    accept(&mut ui, view, 480.0, 160.0)?;
    assert_eq!(*ui.context().read(value)?, 0.3);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("0.3")
    );

    // Type "9.5" (above max 1.0) and blur -> clamps to 1.0 and commits.
    let select_all = KeyEvent {
        modifiers: Modifiers::secondary_key(),
        ..KeyEvent::new(Key::A, KeyState::Down)
    };
    let select_all = KeyEvent {
        key: Key::Character('a'),
        ..select_all
    };
    assert!(ui.dispatch_key(view, &select_all)?);
    for ch in ['9', '.', '5'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    ui.focus(view, other_btn)?;
    accept(&mut ui, view, 480.0, 160.0)?;
    assert_eq!(*ui.context().read(value)?, 1.0);
    assert_eq!(*ui.context().read(commits)?, vec![1.0]);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("1")
    );

    // Focus again, type invalid "abc", blur -> reverts to "1" without adding a commit.
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 480.0, 160.0)?;
    assert!(ui.dispatch_key(view, &select_all)?);
    for ch in ['a', 'b', 'c'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    ui.focus(view, other_btn)?;
    accept(&mut ui, view, 480.0, 160.0)?;
    assert_eq!(*ui.context().read(value)?, 1.0);
    assert_eq!(*ui.context().read(commits)?, vec![1.0]);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("1")
    );
    Ok(())
}

#[test]
fn external_controlled_signal_updates_spinbutton_without_clobbering_active_edit() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(5.0_f64);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div().w(px(420.0)).h(px(160.0)).p(px(16.0)).child(
                NumberInput::new()
                    .value(value)
                    .precision(1)
                    .on_change(move |v, cx| cx.set(value, v)),
            ),
        )
    }))?;

    accept(&mut ui, view, 420.0, 160.0)?;
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    let spin_node = find_nodes_by_role(&ui, view, Role::SpinButton)?[0];

    // External update syncs displayed text via on_frame_when while not actively editing.
    ui.context().set(value, 42.0)?;
    accept(&mut ui, view, 420.0, 160.0)?;
    ui.dispatch_frame(view, Duration::from_millis(16))?;
    accept(&mut ui, view, 420.0, 160.0)?;

    let tree = ui.semantic_tree(view)?;
    assert_eq!(
        tree.get(SemanticNodeId::Element(spin_node))
            .and_then(|n| n.numeric_value),
        Some(42.0)
    );
    assert_eq!(
        tree.get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("42.0")
    );

    // Focus and type draft "99" (active edit): external signal change must NOT clobber draft.
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert!(ui.dispatch_key(
        view,
        &key_down_with(Key::Character('a'), Modifiers::secondary_key(),)
    )?);
    for ch in ['9', '9'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    ui.context().set(value, 7.0)?;
    accept(&mut ui, view, 420.0, 160.0)?;
    ui.dispatch_frame(view, Duration::from_millis(16))?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("99")
    );
    Ok(())
}

#[test]
fn prefix_pointer_scrub_adjusts_value_and_click_focuses_input() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(10.0_f64);
    let commits = ui.context().signal(Vec::<f64>::new());

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div().w(px(420.0)).h(px(160.0)).p(px(16.0)).child(
                NumberInput::new()
                    .value(value)
                    .prefix("X")
                    .suffix("px")
                    .step(1.0)
                    .large_step(10.0)
                    .scrub_sensitivity(5.0)
                    .on_change(move |v, cx| cx.set(value, v))
                    .on_commit(move |v, cx| cx.update_in_place(commits, |list| list.push(v))),
            ),
        )
    }))?;

    accept(&mut ui, view, 420.0, 160.0)?;
    let tree = ui.semantic_tree(view)?;
    let spin_node = find_nodes_by_role(&ui, view, Role::SpinButton)?[0];
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    let rect = tree
        .get(SemanticNodeId::Element(spin_node))
        .and_then(|n| n.bounds)
        .expect("spin bounds");

    // Prefix sits on the left edge inside the spin button bounds.
    let px_start = rect.origin.x.get() + 10.0;
    let py = rect.origin.y.get() + rect.size.height.get() * 0.5;

    // Click without dragging -> focuses the embedded TextInput without changing value.
    assert!(ui.focused(view)?.is_none());
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(1, px_start, py, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(1, px_start, py, Modifiers::default()), Primary),
    )?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(ui.focused(view)?, Some(input_node));
    assert_eq!(*ui.context().read(value)?, 10.0);
    assert!(ui.context().read(commits)?.is_empty());

    // Drag right by +20px at sensitivity 5px/step -> +4 steps (10 -> 14), then Shift +10px -> +2*10 (10 + 20 = 30).
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(2, px_start, py, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(2, px_start + 20.0, py, Modifiers::default())),
    )?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(value)?, 14.0);
    assert_eq!(ui.pointer_cursor(view, PointerId(2)), Cursor::EwResize);

    // Dragging beyond the TextInput bounds onto empty canvas still keeps EwResize while captured.
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(2, px_start + 200.0, py, Modifiers::default())),
    )?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(ui.pointer_cursor(view, PointerId(2)), Cursor::EwResize);

    ui.dispatch_pointer(
        view,
        Move(mouse_sample(
            2,
            px_start + 10.0,
            py,
            Modifiers {
                shift: true,
                ..Default::default()
            },
        )),
    )?;
    let release_sample = mouse_sample(
        2,
        px_start + 200.0,
        py,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    ui.dispatch_pointer(view, Up(release_sample, Primary))?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(ui.pointer_cursor(view, PointerId(2)), Cursor::Default);
    assert_eq!(*ui.context().read(value)?, 30.0);
    assert_eq!(*ui.context().read(commits)?, vec![30.0]);
    Ok(())
}

#[test]
fn semantic_actions_disabled_read_only_and_wheel_adjustment() -> Result<()> {
    let mut ui = Ui::new();
    let active_val = ui.context().signal(20.0_f64);
    let ro_val = ui.context().signal(50.0_f64);
    let dis_val = ui.context().signal(80.0_f64);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div()
                .w(px(480.0))
                .h(px(260.0))
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    NumberInput::new()
                        .value(active_val)
                        .range(0.0, 100.0)
                        .step(5.0)
                        .wheel(true)
                        .on_change(move |v, cx| cx.set(active_val, v)),
                )
                .child(
                    NumberInput::new()
                        .value(ro_val)
                        .read_only(true)
                        .on_change(move |v, cx| cx.set(ro_val, v)),
                )
                .child(
                    NumberInput::new()
                        .value(dis_val)
                        .disabled(true)
                        .on_change(move |v, cx| cx.set(dis_val, v)),
                ),
        )
    }))?;

    accept(&mut ui, view, 480.0, 260.0)?;
    let spins = find_nodes_by_role(&ui, view, Role::SpinButton)?;
    let inputs = find_nodes_by_role(&ui, view, Role::TextInput)?;
    assert_eq!(spins.len(), 3);

    assert!(ui.dispatch_semantic_action(view, spins[0], SemanticAction::Increment)?);
    assert_eq!(*ui.context().read(active_val)?, 25.0);
    assert!(ui.dispatch_semantic_action(view, spins[0], SemanticAction::Decrement)?);
    assert_eq!(*ui.context().read(active_val)?, 20.0);
    assert!(ui.dispatch_semantic_action(view, spins[0], SemanticAction::SetNumericValue(65.0))?);
    assert_eq!(*ui.context().read(active_val)?, 65.0);

    // Wheel up (negative delta.y) while focused increments by step (65 -> 70).
    ui.focus(view, inputs[0])?;
    accept(&mut ui, view, 480.0, 260.0)?;
    let rect = ui
        .semantic_tree(view)?
        .get(SemanticNodeId::Element(spins[0]))
        .and_then(|n| n.bounds)
        .expect("spin bounds");
    ui.dispatch_pointer(
        view,
        Scroll(
            mouse_sample(
                1,
                rect.origin.x.get() + 20.0,
                rect.origin.y.get() + rect.size.height.get() * 0.5,
                Modifiers::default(),
            ),
            ScrollDelta {
                x: px(0.0),
                y: px(-24.0),
            },
        ),
    )?;
    accept(&mut ui, view, 480.0, 260.0)?;
    assert_eq!(*ui.context().read(active_val)?, 70.0);

    // Read-only and disabled inputs reject semantic value mutations.
    assert!(ui.dispatch_semantic_action(view, spins[1], SemanticAction::Increment)?);
    assert_eq!(*ui.context().read(ro_val)?, 50.0);
    assert!(!ui.dispatch_semantic_action(view, spins[2], SemanticAction::Increment)?);
    assert_eq!(*ui.context().read(dis_val)?, 80.0);
    Ok(())
}

#[test]
fn prefix_scrub_cancel_via_pointer_cancel_and_escape_restores_value_and_notifies_app() -> Result<()>
{
    let mut ui = Ui::new();
    let doc_value = ui.context().signal(10.0_f64);
    let changes = ui.context().signal(Vec::<f64>::new());
    let commits = ui.context().signal(Vec::<f64>::new());
    let cancels = ui.context().signal(Vec::<f64>::new());

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div().w(px(420.0)).h(px(160.0)).p(px(16.0)).child(
                NumberInput::new()
                    .value(doc_value.map(|v| *v))
                    .prefix("X")
                    .step(1.0)
                    .scrub_sensitivity(5.0)
                    .on_change(move |v, cx| {
                        cx.set(doc_value, v)?;
                        cx.update_in_place(changes, |list| list.push(v))
                    })
                    .on_commit(move |v, cx| cx.update_in_place(commits, |list| list.push(v)))
                    .on_cancel(move |restored, cx| {
                        cx.set(doc_value, restored)?;
                        cx.update_in_place(cancels, |list| list.push(restored))
                    }),
            ),
        )
    }))?;

    accept(&mut ui, view, 420.0, 160.0)?;
    let tree = ui.semantic_tree(view)?;
    let spin_node = find_nodes_by_role(&ui, view, Role::SpinButton)?[0];
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    let rect = tree
        .get(SemanticNodeId::Element(spin_node))
        .and_then(|n| n.bounds)
        .expect("spin bounds");
    let px_start = rect.origin.x.get() + 10.0;
    let py = rect.origin.y.get() + rect.size.height.get() * 0.5;

    // 1) Pointer cancel before moving past threshold does NOT trigger on_cancel.
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(1, px_start, py, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(view, Cancel(PointerId(1)))?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(doc_value)?, 10.0);
    assert!(ui.context().read(changes)?.is_empty());
    assert!(ui.context().read(cancels)?.is_empty());

    // 2) Active scrub cancelled by PointerInput::Cancel restores 10.0 and calls on_cancel once
    //    (without a spurious trailing on_change or on_commit).
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(2, px_start, py, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(2, px_start + 25.0, py, Modifiers::default())),
    )?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(doc_value)?, 15.0);
    assert_eq!(*ui.context().read(changes)?, vec![15.0]);

    ui.dispatch_pointer(view, Cancel(PointerId(2)))?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(doc_value)?, 10.0);
    assert_eq!(*ui.context().read(changes)?, vec![15.0]);
    assert!(ui.context().read(commits)?.is_empty());
    assert_eq!(*ui.context().read(cancels)?, vec![10.0]);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("10")
    );

    // 3) Active scrub cancelled by Escape restores 10.0, calls on_cancel once, and ignores
    //    subsequent pointer moves/up (no on_commit).
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(3, px_start, py, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(3, px_start + 15.0, py, Modifiers::default())),
    )?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(doc_value)?, 13.0);

    assert!(ui.dispatch_key(view, &key_down(Key::Escape))?);
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(doc_value)?, 10.0);
    assert_eq!(*ui.context().read(cancels)?, vec![10.0, 10.0]);
    assert!(ui.context().read(commits)?.is_empty());

    ui.dispatch_pointer(
        view,
        Move(mouse_sample(3, px_start + 50.0, py, Modifiers::default())),
    )?;
    ui.dispatch_pointer(
        view,
        Up(
            mouse_sample(3, px_start + 50.0, py, Modifiers::default()),
            Primary,
        ),
    )?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(doc_value)?, 10.0);
    assert!(ui.context().read(commits)?.is_empty());
    assert_eq!(*ui.context().read(cancels)?, vec![10.0, 10.0]);

    // 4) Pressing Escape on a plain text draft (not scrubbing) reverts draft without on_cancel.
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Character('9')))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Escape))?);
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(cancels)?, vec![10.0, 10.0]);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("10")
    );
    Ok(())
}

#[test]
fn prefix_scrub_cancel_without_on_cancel_falls_back_to_on_change_restore() -> Result<()> {
    let mut ui = Ui::new();
    let doc_value = ui.context().signal(20.0_f64);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div().w(px(420.0)).h(px(160.0)).p(px(16.0)).child(
                NumberInput::new()
                    .value(doc_value.map(|v| *v))
                    .prefix("Y")
                    .step(1.0)
                    .scrub_sensitivity(5.0)
                    .on_change(move |v, cx| cx.set(doc_value, v)),
            ),
        )
    }))?;

    accept(&mut ui, view, 420.0, 160.0)?;
    let spin_node = find_nodes_by_role(&ui, view, Role::SpinButton)?[0];
    let rect = ui
        .semantic_tree(view)?
        .get(SemanticNodeId::Element(spin_node))
        .and_then(|n| n.bounds)
        .expect("spin bounds");
    let px_start = rect.origin.x.get() + 10.0;
    let py = rect.origin.y.get() + rect.size.height.get() * 0.5;

    ui.dispatch_pointer(
        view,
        Down(mouse_sample(1, px_start, py, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(1, px_start + 30.0, py, Modifiers::default())),
    )?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(doc_value)?, 26.0);

    ui.dispatch_pointer(view, Cancel(PointerId(1)))?;
    accept(&mut ui, view, 420.0, 160.0)?;
    assert_eq!(*ui.context().read(doc_value)?, 20.0);
    Ok(())
}

#[test]
fn ime_commit_preserves_number_across_frames_and_commits_on_blur_and_enter() -> Result<()> {
    use solor::text::{Preedit, TextInputEvent};

    let mut ui = Ui::new();
    let value = ui.context().signal(10.0_f64);
    let ro_value = ui.context().signal(50.0_f64);
    let commits = ui.context().signal(Vec::<f64>::new());

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

        provide_widget_theme(
            runtime,
            div()
                .w(px(420.0))
                .h(px(220.0))
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    NumberInput::new()
                        .value(value)
                        .on_change(move |v, cx| cx.set(value, v))
                        .on_commit(move |v, cx| cx.update_in_place(commits, |list| list.push(v))),
                )
                .child(
                    NumberInput::new()
                        .value(ro_value)
                        .read_only(true)
                        .on_change(move |v, cx| cx.set(ro_value, v)),
                )
                .child(Button::new("BlurTarget")),
        )
    }))?;

    accept(&mut ui, view, 420.0, 220.0)?;
    let inputs = find_nodes_by_role(&ui, view, Role::TextInput)?;
    let input_node = inputs[0];
    let ro_input = inputs[1];
    let blur_target = find_button_by_label(&ui, view, "BlurTarget")?;

    // 1) Select all and commit a multi-digit string via IME; frame ticks must NOT wipe it back to "10".
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 420.0, 220.0)?;
    assert!(ui.dispatch_key(
        view,
        &key_down_with(Key::Character('a'), Modifiers::secondary_key()),
    )?);
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("256".into()))?);
    accept(&mut ui, view, 420.0, 220.0)?;
    ui.dispatch_frame(view, Duration::from_millis(16))?;
    accept(&mut ui, view, 420.0, 220.0)?;
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("256")
    );

    // Blurring commits the IME-entered number.
    ui.focus(view, blur_target)?;
    accept(&mut ui, view, 420.0, 220.0)?;
    assert_eq!(*ui.context().read(value)?, 256.0);
    assert_eq!(*ui.context().read(commits)?, vec![256.0]);

    // 2) Active IME preedit is protected from external signal sync, and IME commit with newline
    //    sanitizes cleanly and commits on Enter.
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 420.0, 220.0)?;
    assert!(ui.dispatch_key(
        view,
        &key_down_with(Key::Character('a'), Modifiers::secondary_key()),
    )?);
    assert!(ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "42".into(),
            selection: None,
        }),
    )?);
    ui.context().set(value, 99.0)?;
    accept(&mut ui, view, 420.0, 220.0)?;
    ui.dispatch_frame(view, Duration::from_millis(16))?;
    accept(&mut ui, view, 420.0, 220.0)?;

    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("42\n".into()))?);
    accept(&mut ui, view, 420.0, 220.0)?;
    ui.dispatch_frame(view, Duration::from_millis(16))?;
    accept(&mut ui, view, 420.0, 220.0)?;
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(input_node))
            .and_then(|n| n.value.as_deref()),
        Some("42")
    );
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 420.0, 220.0)?;
    assert_eq!(*ui.context().read(value)?, 42.0);
    assert_eq!(*ui.context().read(commits)?, vec![256.0, 42.0]);

    // 3) Read-only NumberInput ignores IME commit instead of mutating text.
    ui.focus(view, ro_input)?;
    accept(&mut ui, view, 420.0, 220.0)?;
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("999".into()))?);
    accept(&mut ui, view, 420.0, 220.0)?;
    assert_eq!(*ui.context().read(ro_value)?, 50.0);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(ro_input))
            .and_then(|n| n.value.as_deref()),
        Some("50")
    );
    Ok(())
}

#[test]
fn number_input_select_on_focus_and_handle_select_all_work_across_mount_and_unmount() -> Result<()>
{
    use solor_widgets::NumberInputHandle;

    let mut ui = Ui::new();
    let zoom = ui.context().signal(100.0);
    let mounted = ui.context().signal(true);
    let handle = NumberInputHandle::new();
    let handle_for_view = handle.clone();
    let handle_for_btn = handle.clone();
    let handle_select_result = ui.context().signal(None::<bool>);

    // Detached handle reports false cleanly before mount.
    assert!(!handle.select_all(&mut ui.context())?);

    let view = ui.mount(component(move |_| {
        let handle_for_view = handle_for_view.clone();
        let handle_for_btn = handle_for_btn.clone();
        div()
            .flex_col()
            .gap(px(8.0))
            .child_when(mounted, move || {
                NumberInput::new()
                    .value(zoom)
                    .suffix("%")
                    .auto_focus(true)
                    .select_on_focus(true)
                    .handle(handle_for_view.clone())
                    .w(px(160.0))
            })
            .child(Button::new("BlurTarget"))
            .child(Button::new("SelectAll").on_press(move |cx| {
                let ok = handle_for_btn.focus_and_select_all(cx)?;
                cx.set(handle_select_result, Some(ok))
            }))
    }))?;

    accept(&mut ui, view, 320.0, 200.0)?;
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    let blur_btn = find_button_by_label(&ui, view, "BlurTarget")?;
    let select_btn = find_button_by_label(&ui, view, "SelectAll")?;

    // 1) auto_focus(true) + select_on_focus(true): focused on mount with full text selected,
    //    so typing "250" immediately replaces "100" instead of appending "100250".
    assert_eq!(ui.focused(view)?, Some(input_node));
    for ch in ['2', '5', '0'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 320.0, 200.0)?;
    assert_eq!(*ui.context().read(zoom)?, 250.0);

    // 2) Blur, update signal externally to 75, then re-focus -> select_on_focus selects "75".
    ui.focus(view, blur_btn)?;
    accept(&mut ui, view, 320.0, 200.0)?;
    ui.context().set(zoom, 75.0)?;
    accept(&mut ui, view, 320.0, 200.0)?;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 320.0, 200.0)?;
    for ch in ['5', '0'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 320.0, 200.0)?;
    assert_eq!(*ui.context().read(zoom)?, 50.0);

    // 3) Imperative handle.focus_and_select_all works after another external update.
    ui.focus(view, blur_btn)?;
    accept(&mut ui, view, 320.0, 200.0)?;
    ui.context().set(zoom, 125.0)?;
    accept(&mut ui, view, 320.0, 200.0)?;
    ui.dispatch_semantic_action(
        view,
        SemanticNodeId::Element(select_btn),
        SemanticAction::Click,
    )?;
    accept(&mut ui, view, 320.0, 200.0)?;
    assert_eq!(*ui.context().read(handle_select_result)?, Some(true));
    assert_eq!(ui.focused(view)?, Some(input_node));
    for ch in ['8', '0'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 320.0, 200.0)?;
    assert_eq!(*ui.context().read(zoom)?, 80.0);

    // 4) After unmount, handle.select_all safely returns Ok(false).
    ui.context().set(mounted, false)?;
    accept(&mut ui, view, 320.0, 200.0)?;
    assert!(!handle.select_all(&mut ui.context())?);
    Ok(())
}
