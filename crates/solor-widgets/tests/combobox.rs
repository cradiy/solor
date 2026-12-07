//! Integration tests for [`Combobox`] searchable dropdown selection and custom key bindings.
use anyhow::Result;
use solor::{
    NodeId, SharedString, Styled, Ui, ViewId, component, div,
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
    BuiltinIcon, Button, Combobox, ComboboxAction, ComboboxOption, ComboboxPart, ControlSize,
    ResolveContext, ThemeRuntime, ThemeStore, WidgetStyled, default_styles, default_theme,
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

fn region_options() -> Vec<ComboboxOption> {
    vec![
        ComboboxOption::new("us-west", "US West (Oregon)")
            .description("Low latency Pacific cluster")
            .keywords("america pacific oregon")
            .group("Americas")
            .icon(BuiltinIcon::Search),
        ComboboxOption::new("us-east", "US East (Virginia)")
            .description("Primary North America hub")
            .keywords("america atlantic virginia")
            .group("Americas")
            .icon(BuiltinIcon::Check),
        ComboboxOption::new("eu-central", "EU Central (Frankfurt)")
            .description("European Frankfurt region")
            .keywords("europe germany frankfurt")
            .group("Europe"),
        ComboboxOption::new("ap-south", "AP South (Singapore)")
            .description("Maintenance in progress")
            .group("Asia Pacific")
            .disabled(true),
    ]
}

#[test]
fn combobox_recipe_validates_variants_parts_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;
        for variant in ["outline", "filled", "subtle", "invalid"] {
            let combo = Combobox::new(Some("us-west"), region_options())
                .variant(variant)
                .size(ControlSize::Md)
                .part(ComboboxPart::Popup, |s| s.p(px(6.0)))
                .part(ComboboxPart::Group, |s| s.px(px(12.0)))
                .part(ComboboxPart::Option, |s| s.px(px(12.0)))
                .part(ComboboxPart::OptionDescription, |s| s.text_size(px(12.0)))
                .part(ComboboxPart::Check, |s| s.w(px(14.0)))
                .part(ComboboxPart::Icon, |s| s.w(px(15.0)))
                .part(ComboboxPart::Chevron, |s| s.w(px(14.0)))
                .part(ComboboxPart::Empty, |s| s.py(px(16.0)));
            combo.validate(&ctx, &styles)?;
        }
        assert!(
            Combobox::new(None::<SharedString>, region_options())
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn combobox_strict_mode_focus_filter_keyboard_commit_escape_restore_and_outside_click() -> Result<()>
{
    let mut ui = Ui::new();
    let selected = ui.context().signal(Some(SharedString::from("us-west")));
    let open = ui.context().signal(false);
    let query_state = ui.context().signal(TextInputState::new(""));
    let outside_clicks = ui.context().signal(0u8);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

        provide_theme(
            runtime,
            div()
                .w(px(600.0))
                .h(px(460.0))
                .p(px(20.0))
                .gap(px(80.0))
                .flex()
                .flex_row()
                .items_start()
                .child(
                    Combobox::new(selected, region_options())
                        .open(open)
                        .query_state(query_state)
                        .on_change(move |val, cx| cx.set(selected, Some(val))),
                )
                .child(
                    Button::new("Outside Button")
                        .on_press(move |cx| cx.update_in_place(outside_clicks, |n| *n += 1)),
                ),
        )
    }))?;

    accept(&mut ui, view, 600.0, 460.0)?;
    // Strict mode initializes input text from selected option's label.
    assert_eq!(ui.context().read(query_state)?.text(), "US West (Oregon)");
    assert!(!*ui.context().read(open)?);

    // Focusing input opens popup (showing all 4 options even though display text is populated).
    assert!(ui.focus_next(view)?.is_some());
    accept(&mut ui, view, 600.0, 460.0)?;
    accept(&mut ui, view, 600.0, 460.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(find_nodes_by_role(&ui, view, Role::ListBoxOption)?.len(), 4);

    // Clicking inside input declarer keeps the popup open (`ignore_declarer_on_outside_pointer`).
    let tree = ui.semantic_tree(view)?;
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    let input_rect = tree
        .get(SemanticNodeId::Element(input_node))
        .and_then(|n| n.bounds)
        .expect("input bounds");
    let ix = input_rect.origin.x.get() + 20.0;
    let iy = input_rect.origin.y.get() + input_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, ix, iy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, ix, iy), Primary))?;
    accept(&mut ui, view, 600.0, 460.0)?;
    assert!(*ui.context().read(open)?);

    // Clear and type "frank" -> filters to EU Central (Frankfurt), then Escape restores "US West (Oregon)".
    ui.context().update_in_place(query_state, |s| {
        s.select_all();
    })?;
    for ch in ['f', 'r', 'a', 'n', 'k'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    accept(&mut ui, view, 600.0, 460.0)?;
    accept(&mut ui, view, 600.0, 460.0)?;
    assert_eq!(ui.context().read(query_state)?.text(), "frank");
    assert_eq!(find_nodes_by_role(&ui, view, Role::ListBoxOption)?.len(), 1);

    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 600.0, 460.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(ui.context().read(query_state)?.text(), "US West (Oregon)");
    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("us-west"))
    );

    // Type "east" while closed+focused -> opens and filters; Enter commits "us-east".
    ui.context().update_in_place(query_state, |s| {
        s.select_all();
    })?;
    for ch in ['e', 'a', 's', 't'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?);
    accept(&mut ui, view, 600.0, 460.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("us-east"))
    );
    assert_eq!(ui.context().read(query_state)?.text(), "US East (Virginia)");

    // Open via ArrowDown, then click Outside Button -> dismisses popup AND activates button.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    accept(&mut ui, view, 600.0, 460.0)?;
    assert!(*ui.context().read(open)?);

    let tree = ui.semantic_tree(view)?;
    let btn_rect = tree
        .nodes
        .values()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some("Outside Button"))
        .and_then(|n| n.bounds)
        .expect("outside button bounds");
    let bx = btn_rect.origin.x.get() + btn_rect.size.width.get() * 0.5;
    let by = btn_rect.origin.y.get() + btn_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, bx, by), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, bx, by), Primary))?;
    accept(&mut ui, view, 600.0, 460.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("us-east"))
    );
    assert_eq!(*ui.context().read(outside_clicks)?, 1);

    Ok(())
}

#[test]
fn combobox_custom_key_bindings_and_key_context_scoping() -> Result<()> {
    struct ComboboxScopedAction;

    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };

    let mut ui = Ui::new();
    let selected = ui.context().signal(Some(SharedString::from("us-west")));
    let open = ui.context().signal(false);
    let scoped_hits = ui.context().signal(0u8);

    ui.bind_keys(
        [KeyBinding::new(Key::F7, ComboboxScopedAction).in_context(key_context::COMBOBOX)],
    );

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

        provide_theme(
            runtime,
            div()
                .w(px(500.0))
                .h(px(400.0))
                .on_action(move |_: &ComboboxScopedAction, cx| {
                    cx.update_in_place(scoped_hits, |n| *n += 1)
                })
                .child(Button::new("Other Control"))
                .child(
                    Combobox::new(selected, region_options())
                        .open(open)
                        .open_on_focus(false)
                        .key_binding(Key::Space.with(Modifier::Ctrl), ComboboxAction::Open)
                        .key_binding(Key::J.with(Modifier::Ctrl), ComboboxAction::Next)
                        .key_binding(Key::K.with(Modifier::Ctrl), ComboboxAction::Previous)
                        .key_binding(Key::L.with(Modifier::Ctrl), ComboboxAction::Confirm)
                        .on_change(move |val, cx| cx.set(selected, Some(val))),
                ),
        )
    }))?;

    accept(&mut ui, view, 500.0, 400.0)?;

    // Focus "Other Control": Combobox-scoped binding must NOT fire.
    assert!(ui.focus_next(view)?.is_some());
    let _ = ui.dispatch_key(view, &key_down(Key::F7))?;
    assert_eq!(*ui.context().read(scoped_hits)?, 0);

    // Move focus to Combobox input (`open_on_focus(false)` keeps popup closed initially).
    assert!(ui.focus_next(view)?.is_some());
    assert!(!*ui.context().read(open)?);
    assert!(ui.dispatch_key(view, &key_down(Key::F7))?);
    assert_eq!(*ui.context().read(scoped_hits)?, 1);

    let ctrl_key = |key| KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: ctrl,
    };

    // Ctrl+Space opens popup; Ctrl+J twice moves from "us-west" -> "us-east" -> "eu-central",
    // skipping disabled "ap-south"; Ctrl+K steps back to "us-east"; Ctrl+L confirms.
    assert!(ui.dispatch_key(view, &ctrl_key(Key::Space))?);
    assert!(*ui.context().read(open)?);
    assert!(ui.dispatch_key(view, &ctrl_key(Key::J))?);
    assert!(ui.dispatch_key(view, &ctrl_key(Key::J))?);
    assert!(ui.dispatch_key(view, &ctrl_key(Key::K))?);
    assert!(ui.dispatch_key(view, &ctrl_key(Key::L))?);
    accept(&mut ui, view, 500.0, 400.0)?;

    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("us-east"))
    );
    assert!(!*ui.context().read(open)?);
    Ok(())
}

#[test]
fn combobox_allow_custom_value_submits_free_text_and_preserves_on_dismiss() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(None::<SharedString>);
    let submitted = ui.context().signal(None::<SharedString>);
    let query_state = ui.context().signal(TextInputState::new(""));
    let open = ui.context().signal(false);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

        provide_theme(
            runtime,
            div().w(px(500.0)).h(px(400.0)).child(
                Combobox::new(value, region_options())
                    .open(open)
                    .query_state(query_state)
                    .allow_custom_value(true)
                    .on_change(move |v, cx| cx.set(value, Some(v)))
                    .on_submit(move |v, cx| cx.set(submitted, Some(v))),
            ),
        )
    }))?;

    accept(&mut ui, view, 500.0, 400.0)?;
    assert!(ui.focus_next(view)?.is_some());

    for ch in ['s', 'o', 'l', 'o', 'r'] {
        assert!(ui.dispatch_key(view, &key_down(Key::Character(ch)))?);
    }
    assert!(*ui.context().read(open)?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?);
    accept(&mut ui, view, 500.0, 400.0)?;

    assert_eq!(
        *ui.context().read(value)?,
        Some(SharedString::from("solor"))
    );
    assert_eq!(
        *ui.context().read(submitted)?,
        Some(SharedString::from("solor"))
    );
    assert!(!*ui.context().read(open)?);

    // Type extra characters and press Escape -> closes popup without reverting custom text.
    assert!(ui.dispatch_key(view, &key_down(Key::Character('!')))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 500.0, 400.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(ui.context().read(query_state)?.text(), "solor!");
    Ok(())
}

#[test]
fn combobox_respects_ime_preedit_loading_external_filter_and_pointer_click() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(None::<SharedString>);
    let query_state = ui.context().signal(TextInputState::new(""));
    let loading = ui.context().signal(false);
    let open = ui.context().signal(true);
    let options = ui.context().signal(vec![
        ComboboxOption::new("alpha", "Alpha Option"),
        ComboboxOption::new("beta", "Beta Option"),
    ]);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

        provide_theme(
            runtime,
            div().w(px(500.0)).h(px(400.0)).p(px(20.0)).child(
                Combobox::new(selected, options)
                    .open(open)
                    .query_state(query_state)
                    .loading(loading)
                    .filter(false)
                    .on_change(move |val, cx| cx.set(selected, Some(val))),
            ),
        )
    }))?;

    accept(&mut ui, view, 500.0, 400.0)?;
    accept(&mut ui, view, 500.0, 400.0)?;
    assert!(ui.focus_next(view)?.is_some());

    // External filtering keeps both rows even when query contains non-matching text.
    for ch in ['z', 'z'] {
        ui.dispatch_key(view, &key_down(Key::Character(ch)))?;
    }
    accept(&mut ui, view, 500.0, 400.0)?;
    accept(&mut ui, view, 500.0, 400.0)?;
    assert_eq!(find_nodes_by_role(&ui, view, Role::ListBoxOption)?.len(), 2);

    // Active IME preedit blocks Enter confirmation.
    ui.context().update_in_place(query_state, |s| {
        let _ = s.set_preedit("a", None);
    })?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(*ui.context().read(selected)?, None);

    // Clear preedit and enable loading -> Enter does not select.
    ui.context()
        .update_in_place(query_state, |s| s.cancel_preedit())?;
    ui.context().set(loading, true)?;
    accept(&mut ui, view, 500.0, 400.0)?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(*ui.context().read(selected)?, None);

    // Disable loading and click the second option ("Beta Option") directly.
    ui.context().set(loading, false)?;
    accept(&mut ui, view, 500.0, 400.0)?;
    accept(&mut ui, view, 500.0, 400.0)?;

    let option_nodes = find_nodes_by_role(&ui, view, Role::ListBoxOption)?;
    assert_eq!(option_nodes.len(), 2);
    let tree = ui.semantic_tree(view)?;
    let beta_rect = tree
        .get(SemanticNodeId::Element(option_nodes[1]))
        .and_then(|n| n.bounds)
        .expect("beta option bounds");
    let px_x = beta_rect.origin.x.get() + beta_rect.size.width.get() * 0.5;
    let px_y = beta_rect.origin.y.get() + beta_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, px_x, px_y), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, px_x, px_y), Primary))?;
    accept(&mut ui, view, 500.0, 400.0)?;

    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("beta"))
    );
    assert!(!*ui.context().read(open)?);
    assert_eq!(ui.context().read(query_state)?.text(), "Beta Option");
    Ok(())
}
