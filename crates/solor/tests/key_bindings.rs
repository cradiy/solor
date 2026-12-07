//! Typed shortcuts dispatch application actions through the focused view.
use anyhow::Result;
use solor::{
    Overlay, OverlayPosition, ParentElement, Ui, component, div,
    keyboard::{Key, KeyBinding, KeyEvent, KeyState, Modifier, Modifiers, with_command_modifier},
};

#[derive(PartialEq)]
struct Select(u8);
struct Save;

#[test]
fn direct_actions_follow_current_focus_and_deliver_the_supplied_value() -> Result<()> {
    let mut ui = Ui::new();
    let received = ui.context().signal(None);
    let view = ui.mount(component(|_| {
        div()
            .on_action(move |choice: &Select, cx| cx.set(received, Some(("root", choice.0))))
            .child(
                div()
                    .on_action(move |_: &Save, cx| cx.set(received, Some(("save", 0))))
                    .on_action(move |choice: &Select, cx| {
                        cx.set(received, Some(("editor", choice.0)))
                    })
                    .child(div().focusable()),
            )
            .child(div().focusable())
    }))?;
    assert!(!ui.is_action_available(view, &Select(1))?);
    assert!(!ui.dispatch_action(view, &Select(1))?);
    ui.focus_next(view)?;
    assert!(ui.is_action_available(view, &Save)?);
    assert_eq!(*ui.context().read(received)?, None);
    assert!(ui.dispatch_action(view, &Select(2))?);
    assert_eq!(*ui.context().read(received)?, Some(("editor", 2)));
    ui.focus_next(view)?;
    assert!(!ui.is_action_available(view, &Save)?);
    assert!(ui.is_action_available(view, &Select(3))?);
    assert!(ui.dispatch_action(view, &Select(3))?);
    assert_eq!(*ui.context().read(received)?, Some(("root", 3)));
    assert!(!ui.dispatch_action(view, &Save)?);
    Ok(())
}

#[test]
fn shortcut_resolves_against_focus_and_uses_the_latest_binding_value() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div()
            .on_action(move |choice: &Select, cx| cx.set(selected, choice.0))
            .child(div().focusable())
            .child(
                div()
                    .focusable()
                    .on_action(move |_: &Save, cx| cx.set(selected, 99)),
            )
    }))?;
    let shortcut = Key::S.with(Modifier::Ctrl).with(Modifier::Shift);
    let alternate = Key::Space.with(Modifier::Alt);
    ui.bind_keys([
        KeyBinding::new(alternate.clone(), Select(1)),
        KeyBinding::new(shortcut.clone(), Save),
        KeyBinding::new(shortcut.clone(), Select(1)),
    ]);
    let mut event = KeyEvent {
        key: 'S'.into(),
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
        state: KeyState::Down,
        repeat: false,
    };
    ui.focus_next(view)?;
    assert_eq!(ui.shortcut_for_action(view, &Select(1))?, Some(&shortcut));
    assert_eq!(shortcut.to_string(), "Ctrl+Shift+S");
    assert!(!ui.dispatch_key(view, &event)?);
    event.modifiers.shift = true;
    assert!(ui.dispatch_key(view, &event)?);
    assert_eq!(*ui.context().read(selected)?, 1);

    ui.bind_keys([KeyBinding::new(shortcut.clone(), Select(2))]);
    assert_eq!(ui.shortcut_for_action(view, &Select(1))?, Some(&alternate));
    assert_eq!(ui.shortcut_for_action(view, &Select(2))?, Some(&shortcut));
    assert!(ui.dispatch_key(view, &event)?);
    assert_eq!(*ui.context().read(selected)?, 2);
    ui.focus_next(view)?;
    assert_eq!(ui.shortcut_for_action(view, &Select(2))?, None);
    assert!(ui.dispatch_key(view, &event)?);
    assert_eq!(*ui.context().read(selected)?, 99);
    Ok(())
}

#[test]
fn reloading_bindings_moves_the_shortcut_and_releases_tab_for_navigation() -> Result<()> {
    let mut ui = Ui::new();
    let calls = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div()
            .key_context("Editor")
            .on_action(move |_: &Select, cx| cx.update(calls, |n| *n += 1))
            .child(div().focusable())
            .child(div().focusable())
    }))?;
    let first = ui.focus_next(view)?;
    let tab = KeyEvent {
        key: Key::Tab,
        modifiers: Modifiers::default(),
        state: KeyState::Down,
        repeat: false,
    };
    ui.bind_keys([KeyBinding::new(Key::Tab, Select(1)).in_context("Editor")]);
    ui.dispatch_key(view, &tab)?;
    assert_eq!(*ui.context().read(calls)?, 1);
    assert_eq!(ui.focused(view)?, first);

    ui.set_key_bindings([KeyBinding::new(Key::F2, Select(1)).in_context("Editor")]);
    assert_eq!(
        ui.shortcut_for_action(view, &Select(1))?,
        Some(&Key::F2.into())
    );
    ui.dispatch_key(view, &tab)?;
    let second = ui.children(view, ui.root(view)?)?.nth(1).unwrap();
    assert_eq!(ui.focused(view)?, Some(second));
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::F2,
            ..tab
        },
    )?;
    assert_eq!(*ui.context().read(calls)?, 2);
    Ok(())
}

#[test]
fn focused_key_handler_can_consume_a_bound_press_before_action_dispatch() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(0);
    ui.bind_keys([KeyBinding::new(Key::Enter, Select(7))]);
    let view = ui.mount(component(|_| {
        div()
            .on_action(move |choice: &Select, cx| cx.set(value, choice.0))
            .child(div().focusable().on_key_down(move |event, cx| {
                if matches!(event.key, Key::Space | Key::Enter) {
                    cx.prevent_default();
                    cx.set(value, 3)?;
                }
                Ok(())
            }))
    }))?;
    ui.focus_next(view)?;
    assert!(ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Enter,
            modifiers: Default::default(),
            state: KeyState::Down,
            repeat: false,
        }
    )?);
    assert_eq!(*ui.context().read(value)?, 3);
    Ok(())
}

#[test]
fn one_handler_resolves_the_same_shortcut_across_nested_and_sibling_regions() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div()
            .on_action(move |choice: &Select, cx| cx.set(selected, choice.0))
            .child(
                div()
                    .key_context("Atlas")
                    .child(div().key_context("Palette").child(div().focusable()))
                    .child(div().focusable()),
            )
            .child(div().focusable())
    }))?;
    ui.bind_keys([
        KeyBinding::new(Key::Home, Select(1)).in_context("Palette"),
        KeyBinding::new(Key::Home, Select(2)).in_context("Atlas"),
        KeyBinding::new(Key::Home, Select(3)),
        KeyBinding::new(Key::Home, Select(4)).in_context("Atlas"),
    ]);
    let home = KeyEvent {
        key: Key::Home,
        modifiers: Default::default(),
        state: KeyState::Down,
        repeat: false,
    };
    for expected in [1, 4, 3, 1] {
        ui.focus_next(view)?;
        for value in [1, 2, 3, 4] {
            assert_eq!(
                ui.shortcut_for_action(view, &Select(value))?.is_some(),
                value == expected
            );
        }
        assert!(ui.dispatch_key(view, &home)?);
        assert_eq!(*ui.context().read(selected)?, expected);
    }
    Ok(())
}

#[test]
fn secondary_modifier_adapts_at_runtime_and_ignores_opposite_modifier() -> Result<()> {
    let mut ui = Ui::new();
    let count = ui.context().signal(0u8);
    let view = ui.mount(component(|_| {
        div()
            .focusable()
            .on_action(move |_: &Save, cx| cx.update_in_place(count, |n| *n += 1))
    }))?;
    // Bind BEFORE runtime host modifier changes (e.g. solor-web mounting later).
    let shortcut = Key::Z.with(Modifier::Secondary);
    ui.bind_keys([KeyBinding::new(shortcut.clone(), Save)]);
    ui.focus_next(view)?;

    let ctrl_z = KeyEvent {
        key: 'Z'.into(),
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
        state: KeyState::Down,
        repeat: false,
    };
    let meta_z = KeyEvent {
        key: 'Z'.into(),
        modifiers: Modifiers {
            meta: true,
            ..Default::default()
        },
        state: KeyState::Down,
        repeat: false,
    };

    with_command_modifier(false, || -> Result<()> {
        assert_eq!(shortcut.to_string(), "Ctrl+Z");
        assert!(!ui.dispatch_key(view, &meta_z)?);
        assert!(ui.dispatch_key(view, &ctrl_z)?);
        assert_eq!(*ui.context().read(count)?, 1);
        Ok(())
    })?;

    with_command_modifier(true, || -> Result<()> {
        assert_eq!(shortcut.to_string(), "Cmd+Z");
        assert!(!ui.dispatch_key(view, &ctrl_z)?);
        assert!(ui.dispatch_key(view, &meta_z)?);
        assert_eq!(*ui.context().read(count)?, 2);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn shortcut_matches_handles_case_and_runtime_secondary_modifier() {
    let shortcut = Key::S.with(Modifier::Secondary).with(Modifier::Shift);
    let upper_ctrl = KeyEvent {
        key: Key::Character('S'),
        modifiers: Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        },
        state: KeyState::Down,
        repeat: false,
    };
    let lower_meta = KeyEvent {
        key: Key::Character('s'),
        modifiers: Modifiers {
            meta: true,
            shift: true,
            ..Default::default()
        },
        state: KeyState::Down,
        repeat: false,
    };

    with_command_modifier(false, || {
        assert!(shortcut.matches(&upper_ctrl));
        assert!(!shortcut.matches(&lower_meta));
    });
    with_command_modifier(true, || {
        assert!(!shortcut.matches(&upper_ctrl));
        assert!(shortcut.matches(&lower_meta));
    });
}

#[test]
fn key_down_and_key_up_bubble_along_focus_path_until_prevent_default() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Vec::<&'static str>::new());
    let stop_at_child = ui.context().signal(false);

    let view = ui.mount(component(move |_| {
        div()
            .on_key_down(move |_, cx| cx.update_in_place(log, |v| v.push("parent:down")))
            .on_key_up(move |_, cx| cx.update_in_place(log, |v| v.push("parent:up")))
            .child(
                div()
                    .focusable()
                    .on_key_down(move |_, cx| {
                        cx.update_in_place(log, |v| v.push("child:down"))?;
                        if *cx.read(stop_at_child)? {
                            cx.prevent_default();
                        }
                        Ok(())
                    })
                    .on_key_up(move |_, cx| cx.update_in_place(log, |v| v.push("child:up"))),
            )
    }))?;

    ui.focus_next(view)?;
    let key_a_down = KeyEvent {
        key: Key::A,
        modifiers: Modifiers::default(),
        state: KeyState::Down,
        repeat: false,
    };
    let key_a_up = KeyEvent {
        state: KeyState::Up,
        ..key_a_down.clone()
    };

    assert!(ui.dispatch_key(view, &key_a_down)?);
    assert!(ui.dispatch_key(view, &key_a_up)?);
    assert_eq!(
        ui.context().read(log)?.as_slice(),
        &["child:down", "parent:down", "child:up", "parent:up"]
    );

    ui.context().set(stop_at_child, true)?;
    ui.context().update_in_place(log, Vec::clear)?;
    assert!(ui.dispatch_key(view, &key_a_down)?);
    assert_eq!(ui.context().read(log)?.as_slice(), &["child:down"]);

    Ok(())
}

#[test]
fn node_on_shortcut_scopes_to_focus_path_yields_to_same_node_keymap_and_isolates_modals()
-> Result<()> {
    struct OverrideSave;

    let mut ui = Ui::new();
    let modal_open = ui.context().signal(true);
    let log = ui.context().signal(Vec::<&'static str>::new());

    let view = ui.mount(component(move |_| {
        div()
            .on_action(move |_: &OverrideSave, cx| cx.update_in_place(log, |v| v.push("bg:action")))
            .on_shortcut(Key::K.with(Modifier::Ctrl), move |cx| {
                cx.update_in_place(log, |v| v.push("bg:shortcut"))
            })
            .on_key_down(move |event, cx| {
                if event.key == Key::Character('x') {
                    cx.update_in_place(log, |v| v.push("bg:keydown"))?;
                }
                Ok(())
            })
            .child(div().focusable())
            .overlay(
                Overlay::new(modal_open, move || {
                    div()
                        .focusable()
                        .auto_focus()
                        .on_shortcut(Key::J.with(Modifier::Ctrl), move |cx| {
                            cx.update_in_place(log, |v| v.push("modal:shortcut"))
                        })
                })
                .position(OverlayPosition::Centered)
                .modal(true),
            )
    }))?;

    let ctrl_k = KeyEvent {
        key: Key::K,
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
        state: KeyState::Down,
        repeat: false,
    };
    let ctrl_j = KeyEvent {
        key: Key::J,
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
        state: KeyState::Down,
        repeat: false,
    };
    let plain_x = KeyEvent {
        key: Key::Character('x'),
        modifiers: Modifiers::default(),
        state: KeyState::Down,
        repeat: false,
    };

    ui.flush()?;
    // While modal is open and focused, modal shortcut fires while background handlers are isolated.
    assert!(!ui.dispatch_key(view, &ctrl_k)?);
    assert!(!ui.dispatch_key(view, &plain_x)?);
    assert!(ui.dispatch_key(view, &ctrl_j)?);
    assert_eq!(ui.context().read(log)?.as_slice(), &["modal:shortcut"]);

    // Close modal: background shortcuts and bubbling resume, and same-node KeyBinding overrides on_shortcut.
    ui.context().set(modal_open, false)?;
    ui.flush()?;
    ui.focus_next(view)?;
    assert!(ui.dispatch_key(view, &ctrl_k)?);
    assert!(ui.dispatch_key(view, &plain_x)?);
    assert_eq!(
        ui.context().read(log)?.as_slice(),
        &["modal:shortcut", "bg:shortcut", "bg:keydown"]
    );

    ui.bind_keys([KeyBinding::new(Key::K.with(Modifier::Ctrl), OverrideSave)]);
    assert!(ui.dispatch_key(view, &ctrl_k)?);
    assert_eq!(
        ui.context().read(log)?.as_slice(),
        &["modal:shortcut", "bg:shortcut", "bg:keydown", "bg:action"]
    );

    Ok(())
}
