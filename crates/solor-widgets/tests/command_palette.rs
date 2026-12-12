//! Integration tests for [`CommandPalette`] modal and inline command launchers.
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    IntoElement, NodeId, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyBinding, KeyEvent, KeyState, Modifier, Modifiers, NamedKey},
    layout::Size,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticNodeId},
    text::TextInputState,
};
use solor_widgets::{
    BuiltinIcon, Button, CommandItem, CommandItemState, CommandPalette, CommandPaletteAction,
    CommandPaletteSpec, ThemeRuntime, ThemeStore, UnstyledTheme, WidgetTheme, default_theme,
    key_context, provide_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_event(key: Key, state: KeyState) -> KeyEvent {
    KeyEvent {
        state,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

fn key_down(key: Key) -> KeyEvent {
    key_event(key, KeyState::Down)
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

fn sample_commands() -> Vec<CommandItem> {
    vec![
        CommandItem::new("open-file", "Open File")
            .description("Quickly navigate to any workspace file")
            .keywords("find search goto")
            .group("Navigation")
            .icon(BuiltinIcon::Search)
            .shortcut(Key::P.with(Modifier::Secondary)),
        CommandItem::new("toggle-theme", "Toggle Color Theme")
            .description("Switch between light and dark modes")
            .keywords("appearance dark light")
            .group("Appearance"),
        CommandItem::new("open-settings", "Open Settings")
            .description("Configure editor and theme preferences")
            .keywords("config prefs")
            .group("Navigation"),
        CommandItem::new("disabled-cmd", "Disabled Maintenance Command")
            .group("Appearance")
            .disabled(true),
    ]
}

#[test]
fn command_palette_appearance_styles_and_custom_hooks_resolve() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);

    for variant in ["default", "compact", "wide"] {
        let spec = CommandPaletteSpec {
            variant: Some(variant),
        };
        let style = UnstyledTheme.command_palette_style(spec);
        assert!(style.surface_width.get() > 0.0);
        let item = UnstyledTheme.command_item_style(
            spec,
            CommandItemState {
                active: true,
                disabled: false,
            },
        );
        assert!(item.min_height.get() > 0.0);

        let _palette = CommandPalette::new(open, sample_commands())
            .variant(variant)
            .w(px(600.0))
            .style_with(|s| s.surface_width = px(600.0))
            .item_style_with(|s, _| s.padding_x = px(12.0))
            .decorate(|d, _| Ok(d.into_element()));
    }
    Ok(())
}

#[test]
fn modal_palette_opens_autofocuses_filters_navigates_and_invokes() -> Result<()> {
    struct BackgroundCmd;

    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let query_state = ui.context().signal(TextInputState::new(""));
    let invoked: Rc<RefCell<Vec<SharedString>>> = Rc::new(RefCell::new(Vec::new()));
    let bg_hits = ui.context().signal(0u8);
    let invoked_log = Rc::clone(&invoked);

    ui.bind_keys([KeyBinding::new(Key::F6, BackgroundCmd)]);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        let invoked_cb = Rc::clone(&invoked_log);

        provide_theme(
            runtime,
            div()
                .w(px(900.0))
                .h(px(700.0))
                .on_action(move |_: &BackgroundCmd, cx| cx.update_in_place(bg_hits, |n| *n += 1))
                .child(Button::new("Launch Palette").on_press(move |cx| cx.set(open, true)))
                .child(
                    CommandPalette::new(open, sample_commands())
                        .query_state(query_state)
                        .on_invoke(move |item, _| {
                            invoked_cb.borrow_mut().push(item.id);
                            Ok(())
                        }),
                ),
        )
    }))?;

    accept(&mut ui, view, 900.0, 700.0)?;
    assert!(find_nodes_by_role(&ui, view, Role::Dialog)?.is_empty());

    // Focus trigger button first; F6 fires background command outside modal.
    assert!(ui.focus_next(view)?.is_some());
    let trigger_node = ui.focused(view)?.expect("trigger focus");
    assert!(ui.dispatch_key(view, &key_down(Key::F6))?);
    assert_eq!(*ui.context().read(bg_hits)?, 1);

    // Open via Space key so modal focus restoration can be verified.
    ui.dispatch_key(view, &key_down(Key::Space))?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Up))?;
    accept(&mut ui, view, 900.0, 700.0)?;
    // Second layout pass reconciles newly mounted `variable_list` rows once viewport geometry exists.
    accept(&mut ui, view, 900.0, 700.0)?;

    assert!(*ui.context().read(open)?);
    let dialogs = find_nodes_by_role(&ui, view, Role::Dialog)?;
    assert_eq!(dialogs.len(), 1);
    // Modal boundary isolates background actions while palette is open.
    let _ = ui.dispatch_key(view, &key_down(Key::F6))?;
    assert_eq!(*ui.context().read(bg_hits)?, 1);

    // Search input should be auto-focused inside the dialog.
    let inputs = find_nodes_by_role(&ui, view, Role::TextInput)?;
    assert_eq!(inputs.len(), 1);
    assert_eq!(ui.focused(view)?, Some(inputs[0]));

    // Initial options list omits nothing: 3 enabled + 1 disabled = 4 options.
    assert_eq!(find_nodes_by_role(&ui, view, Role::ListBoxOption)?.len(), 4);

    // Type "theme" -> matches "Toggle Color Theme" (label) and "Open Settings" (description).
    for ch in ['t', 'h', 'e', 'm', 'e'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    accept(&mut ui, view, 900.0, 700.0)?;
    accept(&mut ui, view, 900.0, 700.0)?;
    let tree = ui.semantic_tree(view)?;
    let filtered_opts = find_nodes_by_role(&ui, view, Role::ListBoxOption)?;
    assert_eq!(filtered_opts.len(), 2);
    assert_eq!(
        tree.get(filtered_opts[0]).and_then(|n| n.label.as_deref()),
        Some("Toggle Color Theme")
    );
    assert_eq!(
        tree.get(filtered_opts[1]).and_then(|n| n.label.as_deref()),
        Some("Open Settings")
    );

    // Clear query by setting input state back or backspacing; test navigating with ArrowDown past
    // first item in Navigation group ("open-file" -> "open-settings", skipping disabled item).
    ui.context().update_in_place(query_state, |s| {
        s.select_all();
        s.commit("");
    })?;
    accept(&mut ui, view, 900.0, 700.0)?;

    // ArrowDown twice moves highlight from "open-file" -> "open-settings" -> "toggle-theme".
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowUp)))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?);
    accept(&mut ui, view, 900.0, 700.0)?;

    assert_eq!(*invoked.borrow(), vec![SharedString::from("open-settings")]);
    assert!(!*ui.context().read(open)?);
    assert_eq!(ui.focused(view)?, Some(trigger_node));
    Ok(())
}

#[test]
fn command_palette_supports_custom_ctrl_jk_key_bindings_and_escape_dismiss() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let invoked: Rc<RefCell<Vec<SharedString>>> = Rc::new(RefCell::new(Vec::new()));
    let dismissed = ui.context().signal(0usize);
    let invoked_cb = Rc::clone(&invoked);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        let invoked_cb = Rc::clone(&invoked_cb);

        provide_theme(
            runtime,
            div().w(px(900.0)).h(px(700.0)).child(
                CommandPalette::new(open, sample_commands())
                    .key_binding(Key::J.with(Modifier::Ctrl), CommandPaletteAction::Next)
                    .key_binding(Key::K.with(Modifier::Ctrl), CommandPaletteAction::Previous)
                    .on_invoke(move |item, _| {
                        invoked_cb.borrow_mut().push(item.id);
                        Ok(())
                    })
                    .on_dismiss(move |cx| cx.update_in_place(dismissed, |n| *n += 1)),
            ),
        )
    }))?;

    accept(&mut ui, view, 900.0, 700.0)?;

    let ctrl_j = KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::J,
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    };
    let ctrl_k = KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::K,
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    };

    // Initial active is index 0 ("open-file"). Ctrl+J twice -> "toggle-theme", Ctrl+K once -> "open-settings".
    assert!(ui.dispatch_key(view, &ctrl_j)?);
    assert!(ui.dispatch_key(view, &ctrl_j)?);
    assert!(ui.dispatch_key(view, &ctrl_k)?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?);
    accept(&mut ui, view, 900.0, 700.0)?;

    assert_eq!(*invoked.borrow(), vec![SharedString::from("open-settings")]);
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(dismissed)?, 0);

    // Reopen and verify Escape closes via Dismiss without invoking.
    ui.context().set(open, true)?;
    accept(&mut ui, view, 900.0, 700.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 900.0, 700.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(dismissed)?, 1);
    assert_eq!(invoked.borrow().len(), 1);
    Ok(())
}

#[test]
fn command_palette_respects_ime_preedit_loading_and_external_filter() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let query_state = ui.context().signal(TextInputState::new(""));
    let loading = ui.context().signal(false);
    let items = ui.context().signal(vec![
        CommandItem::new("first", "Alpha Command"),
        CommandItem::new("second", "Beta Command"),
    ]);
    let invoked: Rc<RefCell<Vec<SharedString>>> = Rc::new(RefCell::new(Vec::new()));
    let invoked_cb = Rc::clone(&invoked);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        let invoked_cb = Rc::clone(&invoked_cb);

        provide_theme(
            runtime,
            div().w(px(900.0)).h(px(700.0)).child(
                CommandPalette::new(open, items)
                    .query_state(query_state)
                    .loading(loading)
                    .loading_label("Fetching commands...")
                    .filter(false)
                    .on_invoke(move |item, _| {
                        invoked_cb.borrow_mut().push(item.id);
                        Ok(())
                    }),
            ),
        )
    }))?;

    accept(&mut ui, view, 900.0, 700.0)?;
    accept(&mut ui, view, 900.0, 700.0)?;

    // External filtering keeps both rows even when query does not match locally.
    for ch in ['z', 'z', 'z'] {
        ui.dispatch_key(view, &key_down(Key::Character(ch)))?;
    }
    accept(&mut ui, view, 900.0, 700.0)?;
    accept(&mut ui, view, 900.0, 700.0)?;
    assert_eq!(find_nodes_by_role(&ui, view, Role::ListBoxOption)?.len(), 2);

    // Active IME preedit blocks Enter from confirming the command.
    ui.context().update_in_place(query_state, |s| {
        let _ = s.set_preedit("ni", None);
    })?;
    accept(&mut ui, view, 900.0, 700.0)?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert!(invoked.borrow().is_empty());
    assert!(*ui.context().read(open)?);

    // Clear preedit and enable loading -> blocks invocation and displays loading state.
    ui.context().update_in_place(query_state, |s| {
        s.cancel_preedit();
    })?;
    ui.context().set(loading, true)?;
    accept(&mut ui, view, 900.0, 700.0)?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert!(invoked.borrow().is_empty());

    // Disable loading -> Enter confirms "first" and closes.
    ui.context().set(loading, false)?;
    accept(&mut ui, view, 900.0, 700.0)?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(*invoked.borrow(), vec![SharedString::from("first")]);
    assert!(!*ui.context().read(open)?);
    Ok(())
}

#[test]
fn inline_palette_renders_without_modal_overlay_and_invokes_via_pointer() -> Result<()> {
    struct PaletteScopedAction;

    let mut ui = Ui::new();
    let invoked: Rc<RefCell<Vec<SharedString>>> = Rc::new(RefCell::new(Vec::new()));
    let scoped_hits = ui.context().signal(0u8);
    let invoked_cb = Rc::clone(&invoked);

    ui.bind_keys([
        KeyBinding::new(Key::F6, PaletteScopedAction).in_context(key_context::COMMAND_PALETTE)
    ]);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        let invoked_cb = Rc::clone(&invoked_cb);

        provide_theme(
            runtime,
            div()
                .w(px(700.0))
                .h(px(500.0))
                .p(px(20.0))
                .on_action(move |_: &PaletteScopedAction, cx| {
                    cx.update_in_place(scoped_hits, |n| *n += 1)
                })
                .child(
                    CommandPalette::inline(sample_commands()).on_invoke(move |item, _| {
                        invoked_cb.borrow_mut().push(item.id);
                        Ok(())
                    }),
                ),
        )
    }))?;

    accept(&mut ui, view, 700.0, 500.0)?;
    accept(&mut ui, view, 700.0, 500.0)?;
    assert!(find_nodes_by_role(&ui, view, Role::Dialog)?.is_empty());

    // Focus the inline search input and confirm key_context::COMMAND_PALETTE routes scoped bindings.
    assert!(ui.focus_next(view)?.is_some());
    assert!(ui.dispatch_key(view, &key_down(Key::F6))?);
    assert_eq!(*ui.context().read(scoped_hits)?, 1);

    let options = find_nodes_by_role(&ui, view, Role::ListBoxOption)?;
    assert_eq!(options.len(), 4);

    // Click the second option ("Open Settings", inside Navigation group).
    let target = options[1];
    let tree = ui.semantic_tree(view)?;
    let rect = tree
        .get(SemanticNodeId::Element(target))
        .and_then(|n| n.bounds)
        .expect("option bounds");
    let cx = rect.origin.x.get() + rect.size.width.get() * 0.5;
    let cy = rect.origin.y.get() + rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, cx, cy), Primary))?;
    accept(&mut ui, view, 700.0, 500.0)?;

    assert_eq!(*invoked.borrow(), vec![SharedString::from("open-settings")]);
    Ok(())
}
