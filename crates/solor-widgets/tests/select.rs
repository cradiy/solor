//! Integration tests for [`Select`] dropdown widget.
use anyhow::Result;
use solor::{
    NodeId, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyBinding, KeyEvent, KeyState, Modifier, Modifiers},
    layout::Size,
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticAction, SemanticNodeId},
};
use solor_widgets::{
    BuiltinIcon, Button, ControlSize, Select, SelectAction, SelectOption, WidgetIcons, key_context,
    provide_icons,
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
    KeyEvent::new(key, state)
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
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if let Some(sem) = tree.get(node)
            && sem.role == role
        {
            out.push(node);
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}

fn find_semantic_ids_by_role(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<SemanticNodeId>> {
    let tree = ui.semantic_tree(view)?;
    let mut out: Vec<SemanticNodeId> = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role == role)
        .map(|(&id, _)| id)
        .collect();
    out.sort_by_key(|id| match id {
        SemanticNodeId::Element(node) => (0, format!("{node:?}")),
        SemanticNodeId::Synthetic { owner, key } => (1, format!("{owner:?}:{key}")),
    });
    Ok(out)
}

fn view_rect(ui: &Ui, view: ViewId, target: NodeId) -> Result<SurfaceRect> {
    let mut stack = vec![(ui.root(view)?, px(0.0), px(0.0))];
    while let Some((node, ox, oy)) = stack.pop() {
        let Some(geom) = ui.geometry(view, node) else {
            continue;
        };
        let abs_x = ox + geom.origin.x;
        let abs_y = oy + geom.origin.y;
        if node == target {
            return Ok(SurfaceRect {
                origin: solor::layout::Origin { x: abs_x, y: abs_y },
                size: geom.metrics.size,
            });
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        for child in children.into_iter().rev() {
            stack.push((child, abs_x, abs_y));
        }
    }
    anyhow::bail!("node {target:?} not found in view geometry")
}

#[test]
fn select_sizes_and_custom_style_callbacks() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_cx| {
        div()
            .w(px(400.0))
            .h(px(240.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                Select::new(Some("a"), vec![SelectOption::new("a", "Sm")])
                    .size(ControlSize::Sm)
                    .style_with(|s, _| {
                        s.font_weight = 600;
                    })
                    .popup_style_with(|s| {
                        s.padding = solor::Edges::all(px(6.0));
                    })
                    .option_style_with(|s, _| {
                        s.min_height = px(36.0);
                    }),
            )
            .child(Select::new(Some("a"), vec![SelectOption::new("a", "Lg")]).size(ControlSize::Lg))
    }))?;

    accept(&mut ui, view, 400.0, 240.0)?;
    let combos = find_nodes_by_role(&ui, view, Role::ComboBox)?;
    assert_eq!(combos.len(), 2);
    let sm_rect = view_rect(&ui, view, combos[0])?;
    let lg_rect = view_rect(&ui, view, combos[1])?;
    assert!(lg_rect.size.height > sm_rect.size.height);

    Ok(())
}

#[test]
fn select_pointer_open_pick_disabled_option_and_outside_or_trigger_dismiss() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(None::<SharedString>);
    let changes = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        div().w(px(420.0)).h(px(360.0)).p(px(20.0)).child(
            Select::new(
                selected,
                vec![
                    SelectOption::new("one", "First Choice"),
                    SelectOption::new("two", "Disabled Choice").disabled(true),
                    SelectOption::new("three", "Third Choice")
                        .description("With details")
                        .icon(BuiltinIcon::Check),
                ],
            )
            .placeholder("Pick one")
            .on_change(move |val, cx| {
                cx.set(selected, Some(val))?;
                cx.update(changes, |n| *n += 1)
            }),
        )
    }))?;

    accept(&mut ui, view, 420.0, 360.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::ComboBox)?[0];
    let trigger_rect = view_rect(&ui, view, trigger)?;
    let trigger_children: Vec<NodeId> = ui.children(view, trigger)?.collect();
    assert_eq!(trigger_children.len(), 3);
    let label_rect = view_rect(&ui, view, trigger_children[1])?;
    let chevron_rect = view_rect(&ui, view, trigger_children[2])?;
    assert!(chevron_rect.size.width > px(0.0) && chevron_rect.size.height > px(0.0));
    assert!(
        chevron_rect.origin.x > label_rect.origin.x,
        "chevron should sit to the right of the trigger label: label={label_rect:?}, chevron={chevron_rect:?}"
    );
    assert!(
        chevron_rect.origin.y >= trigger_rect.origin.y
            && chevron_rect.origin.y + chevron_rect.size.height
                <= trigger_rect.origin.y + trigger_rect.size.height,
        "chevron should remain vertically contained inside the trigger: trigger={trigger_rect:?}, chevron={chevron_rect:?}"
    );
    assert!(
        label_rect.origin.y >= trigger_rect.origin.y
            && label_rect.origin.y + label_rect.size.height
                <= trigger_rect.origin.y + trigger_rect.size.height,
        "label should remain vertically contained inside the trigger: trigger={trigger_rect:?}, label={label_rect:?}"
    );
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());

    // Click trigger -> popup opens.
    let trigger_center = mouse_sample(
        1,
        trigger_rect.origin.x.get() + 20.0,
        trigger_rect.origin.y.get() + 16.0,
    );
    ui.dispatch_pointer(view, Down(trigger_center, Primary))?;
    ui.dispatch_pointer(view, Up(trigger_center, Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;

    let listboxes = find_semantic_ids_by_role(&ui, view, Role::ListBox)?;
    assert_eq!(listboxes.len(), 1);
    let tree = ui.semantic_tree(view)?;
    assert_eq!(tree.get(trigger).unwrap().expanded, Some(true));

    let option_nodes: Vec<_> = tree
        .nodes
        .values()
        .filter(|node| node.role == Role::ListBoxOption)
        .collect();
    assert_eq!(option_nodes.len(), 3);

    let first_bounds = option_nodes
        .iter()
        .find(|n| n.label.as_deref() == Some("First Choice"))
        .unwrap()
        .bounds
        .unwrap();
    assert!(
        first_bounds.size.height <= px(40.0),
        "plain single-line option should stay compact horizontally, got {first_bounds:?}"
    );
    let third_opt_bounds = option_nodes
        .iter()
        .find(|n| n.label.as_deref() == Some("Third Choice"))
        .unwrap()
        .bounds
        .unwrap();
    assert!(
        third_opt_bounds.size.height <= px(64.0),
        "rich option row should lay out horizontally without stacking check/icon/text, got {third_opt_bounds:?}"
    );

    // Click disabled option ("Disabled Choice") -> selection unchanged, popup remains open.
    let disabled_bounds = tree
        .nodes
        .values()
        .find(|n| n.role == Role::ListBoxOption && n.label.as_deref() == Some("Disabled Choice"))
        .unwrap()
        .bounds
        .unwrap();
    let click_disabled = mouse_sample(
        1,
        disabled_bounds.origin.x.get() + 16.0,
        disabled_bounds.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_disabled, Primary))?;
    ui.dispatch_pointer(view, Up(click_disabled, Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    assert_eq!(*ui.context().read(selected)?, None);
    assert_eq!(
        find_semantic_ids_by_role(&ui, view, Role::ListBox)?.len(),
        1
    );

    // Click enabled option ("Third Choice") -> selects it, fires on_change, and closes popup.
    let third_bounds = ui
        .semantic_tree(view)?
        .nodes
        .values()
        .find(|n| n.role == Role::ListBoxOption && n.label.as_deref() == Some("Third Choice"))
        .unwrap()
        .bounds
        .unwrap();
    let click_third = mouse_sample(
        1,
        third_bounds.origin.x.get() + 16.0,
        third_bounds.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_third, Primary))?;
    ui.dispatch_pointer(view, Up(click_third, Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;

    assert_eq!(
        ui.context().read(selected)?.as_ref().map(|s| s.as_str()),
        Some("three")
    );
    assert_eq!(*ui.context().read(changes)?, 1);
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());
    assert_eq!(
        ui.semantic_tree(view)?
            .get(trigger)
            .unwrap()
            .value
            .as_deref(),
        Some("Third Choice")
    );

    // Re-open, then click outside -> dismisses cleanly.
    ui.dispatch_pointer(view, Down(trigger_center, Primary))?;
    ui.dispatch_pointer(view, Up(trigger_center, Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    assert_eq!(
        find_semantic_ids_by_role(&ui, view, Role::ListBox)?.len(),
        1
    );

    let outside = mouse_sample(1, 380.0, 320.0);
    ui.dispatch_pointer(view, Down(outside, Primary))?;
    ui.dispatch_pointer(view, Up(outside, Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());

    // Re-open, then click the trigger itself -> dismisses and does NOT immediately reopen.
    ui.dispatch_pointer(view, Down(trigger_center, Primary))?;
    ui.dispatch_pointer(view, Up(trigger_center, Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    assert_eq!(
        find_semantic_ids_by_role(&ui, view, Role::ListBox)?.len(),
        1
    );

    ui.dispatch_pointer(view, Down(trigger_center, Primary))?;
    ui.dispatch_pointer(view, Up(trigger_center, Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());

    Ok(())
}

#[test]
fn select_keyboard_navigation_type_ahead_escape_tab_and_commit() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(Some(SharedString::from("alpha")));

    let view = ui.mount(component(move |_| {
        div()
            .w(px(400.0))
            .h(px(360.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                Select::new(
                    selected,
                    vec![
                        SelectOption::new("alpha", "Alpha"),
                        SelectOption::new("bravo", "Bravo").disabled(true),
                        SelectOption::new("charlie", "Charlie"),
                        SelectOption::new("delta", "Delta"),
                    ],
                )
                .on_change(move |val, cx| cx.set(selected, Some(val))),
            )
            .child(Button::new("Next Control"))
    }))?;

    accept(&mut ui, view, 400.0, 360.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::ComboBox)?[0];
    let next_btn = find_nodes_by_role(&ui, view, Role::Button)?[0];
    ui.focus(view, trigger)?;

    // ArrowDown opens popup with "alpha" highlighted.
    ui.dispatch_key(view, &key_event(Key::ArrowDown, KeyState::Down))?;
    accept(&mut ui, view, 400.0, 360.0)?;
    assert_eq!(
        find_semantic_ids_by_role(&ui, view, Role::ListBox)?.len(),
        1
    );

    // ArrowDown skips disabled "bravo" and lands on "charlie"; Enter commits and closes.
    ui.dispatch_key(view, &key_event(Key::ArrowDown, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    accept(&mut ui, view, 400.0, 360.0)?;
    assert_eq!(
        ui.context().read(selected)?.as_ref().map(|s| s.as_str()),
        Some("charlie")
    );
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());

    // Space opens, End jumps to "delta", Home jumps to "alpha", 'c' type-ahead jumps to "charlie", Escape closes without changing selection.
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down))?;
    accept(&mut ui, view, 400.0, 360.0)?;
    assert_eq!(
        find_semantic_ids_by_role(&ui, view, Role::ListBox)?.len(),
        1
    );

    ui.dispatch_key(view, &key_event(Key::End, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Home, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Character('d'), KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Escape, KeyState::Down))?;
    accept(&mut ui, view, 400.0, 360.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());
    assert_eq!(
        ui.context().read(selected)?.as_ref().map(|s| s.as_str()),
        Some("charlie")
    );

    // Open, type 'd' to highlight "delta", commit with Space.
    ui.dispatch_key(view, &key_event(Key::ArrowUp, KeyState::Down))?;
    accept(&mut ui, view, 400.0, 360.0)?;
    ui.dispatch_key(view, &key_event(Key::Character('d'), KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down))?;
    accept(&mut ui, view, 400.0, 360.0)?;
    assert_eq!(
        ui.context().read(selected)?.as_ref().map(|s| s.as_str()),
        Some("delta")
    );

    // Tab while open closes popup and moves focus to the next control.
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    accept(&mut ui, view, 400.0, 360.0)?;
    assert_eq!(
        find_semantic_ids_by_role(&ui, view, Role::ListBox)?.len(),
        1
    );
    ui.dispatch_key(view, &key_event(Key::Tab, KeyState::Down))?;
    accept(&mut ui, view, 400.0, 360.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());
    assert_eq!(ui.focused(view)?, Some(next_btn));

    Ok(())
}

#[test]
fn select_semantics_controlled_open_disable_while_open_and_custom_icons() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(Some(SharedString::from("a")));
    let open = ui.context().signal(false);
    let disabled = ui.context().signal(false);
    let open_events = ui.context().signal(Vec::<bool>::new());

    let view = ui.mount(component(move |_| {
        let custom_pack = WidgetIcons::default()
            .chevron_down(BuiltinIcon::Minus)
            .check(BuiltinIcon::Eye);
        provide_icons(
            custom_pack,
            div().w(px(400.0)).h(px(320.0)).child(
                Select::new(
                    selected,
                    vec![
                        SelectOption::new("a", "Item A"),
                        SelectOption::new("b", "Item B"),
                    ],
                )
                .aria_label("Flavor")
                .open(open)
                .disabled(disabled)
                .on_open_change(move |is_open, cx| {
                    cx.update_in_place(open_events, |log| log.push(is_open))
                })
                .on_change(move |val, cx| cx.set(selected, Some(val))),
            ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 320.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::ComboBox)?[0];
    {
        let tree = ui.semantic_tree(view)?;
        let node = tree.get(trigger).unwrap();
        assert_eq!(node.label.as_deref(), Some("Flavor"));
        assert_eq!(node.expanded, Some(false));
        assert!(node.controls.is_none());
    }

    // Semantic click opens popup and connects ComboBox.controls -> ListBox.
    ui.dispatch_semantic_action(view, trigger, SemanticAction::Click)?;
    accept(&mut ui, view, 400.0, 320.0)?;
    assert!(*ui.context().read(open)?);
    let listboxes = find_semantic_ids_by_role(&ui, view, Role::ListBox)?;
    assert_eq!(listboxes.len(), 1);
    {
        let tree = ui.semantic_tree(view)?;
        assert_eq!(tree.get(trigger).unwrap().controls, Some(listboxes[0]));
        assert_eq!(tree.get(trigger).unwrap().expanded, Some(true));
    }

    // Disabling while open immediately unmounts popup and updates expanded=false.
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 400.0, 320.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());
    assert_eq!(
        ui.semantic_tree(view)?.get(trigger).unwrap().expanded,
        Some(false)
    );

    // Re-enable and pick Item B via semantic Click.
    ui.context().set(disabled, false)?;
    ui.context().set(open, true)?;
    accept(&mut ui, view, 400.0, 320.0)?;
    let opt_b = find_semantic_ids_by_role(&ui, view, Role::ListBoxOption)?
        .into_iter()
        .find(|id| {
            ui.semantic_tree(view)
                .ok()
                .and_then(|t| t.nodes.get(id).and_then(|n| n.label.clone()))
                .as_deref()
                == Some("Item B")
        })
        .unwrap();
    ui.dispatch_semantic_action(view, opt_b, SemanticAction::Click)?;
    accept(&mut ui, view, 400.0, 320.0)?;
    assert_eq!(
        ui.context().read(selected)?.as_ref().map(|s| s.as_str()),
        Some("b")
    );
    assert!(!*ui.context().read(open)?);
    assert_eq!(ui.context().read(open_events)?.as_slice(), &[true, false]);

    Ok(())
}

#[test]
fn select_custom_key_bindings_and_key_context_scoping() -> Result<()> {
    struct SelectScopedAction;

    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };

    let mut ui = Ui::new();
    let selected = ui.context().signal(Some(SharedString::from("one")));
    let scoped_hits = ui.context().signal(0u8);
    ui.bind_keys([KeyBinding::new(Key::F4, SelectScopedAction).in_context(key_context::SELECT)]);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(400.0))
            .h(px(320.0))
            .on_action(move |_: &SelectScopedAction, cx| cx.update(scoped_hits, |n| *n += 1))
            .child(
                Select::new(
                    selected,
                    vec![
                        SelectOption::new("one", "One"),
                        SelectOption::new("two", "Two"),
                        SelectOption::new("three", "Three"),
                    ],
                )
                .key_binding(Key::N.with(Modifier::Ctrl), SelectAction::Next)
                .key_binding(Key::P.with(Modifier::Ctrl), SelectAction::Previous)
                .key_binding(Key::O.with(Modifier::Ctrl), SelectAction::Confirm)
                .on_change(move |val, cx| cx.set(selected, Some(val))),
            )
            .child(Button::new("Other"))
    }))?;

    accept(&mut ui, view, 400.0, 320.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::ComboBox)?[0];
    let other_btn = find_nodes_by_role(&ui, view, Role::Button)?[0];

    // Scoped binding does NOT trigger on unrelated focus target.
    ui.focus(view, other_btn)?;
    ui.dispatch_key(view, &key_event(Key::F4, KeyState::Down))?;
    assert_eq!(*ui.context().read(scoped_hits)?, 0);

    // Focus Select trigger: Select-scoped binding fires.
    ui.focus(view, trigger)?;
    assert!(ui.dispatch_key(view, &key_event(Key::F4, KeyState::Down))?);
    assert_eq!(*ui.context().read(scoped_hits)?, 1);

    // Custom key bindings open (Ctrl+N), advance highlight (Ctrl+N -> Two -> Three, Ctrl+P -> Two), and commit (Ctrl+O).
    ui.dispatch_key(
        view,
        &KeyEvent {
            modifiers: ctrl,
            ..KeyEvent::new(Key::N, KeyState::Down)
        },
    )?;
    accept(&mut ui, view, 400.0, 320.0)?;
    assert_eq!(
        find_semantic_ids_by_role(&ui, view, Role::ListBox)?.len(),
        1
    );

    for (key, mods) in [
        (Key::N, ctrl),
        (Key::N, ctrl),
        (Key::P, ctrl),
        (Key::O, ctrl),
    ] {
        ui.dispatch_key(
            view,
            &KeyEvent {
                modifiers: mods,
                ..KeyEvent::new(key, KeyState::Down)
            },
        )?;
    }
    accept(&mut ui, view, 400.0, 320.0)?;
    assert_eq!(
        ui.context().read(selected)?.as_ref().map(|s| s.as_str()),
        Some("two")
    );
    assert!(find_semantic_ids_by_role(&ui, view, Role::ListBox)?.is_empty());

    Ok(())
}

#[test]
fn select_popup_adapts_to_long_options_and_clamps_to_viewport() -> Result<()> {
    let mut ui = Ui::new();
    let long_open = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        div().w(px(360.0)).h(px(300.0)).p(px(16.0)).child(
            div().w(px(130.0)).child(
                Select::new(
                    Some("design"),
                    vec![
                        SelectOption::new("home", "Home"),
                        SelectOption::new("design", "Design systems and tokens"),
                    ],
                )
                .full_width()
                .open(long_open),
            ),
        )
    }))?;

    accept(&mut ui, view, 360.0, 300.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::ComboBox)?[0];
    let trigger_rect = view_rect(&ui, view, trigger)?;
    let popup_rect = ui
        .semantic_tree(view)?
        .nodes
        .values()
        .find(|n| n.role == Role::ListBox)
        .and_then(|n| n.bounds)
        .expect("adaptive listbox bounds");
    assert!(
        popup_rect.size.width > trigger_rect.size.width + px(20.0),
        "adaptive popup should expand beyond narrow trigger ({:?}) to fit longer options: popup={popup_rect:?}",
        trigger_rect.size.width
    );
    assert!(
        popup_rect.origin.x + popup_rect.size.width <= px(360.0),
        "adaptive popup should clamp within viewport width: popup={popup_rect:?}"
    );

    // Short options still keep the popup at least as wide as the trigger.
    let mut ui_short = Ui::new();
    let short_open = ui_short.context().signal(true);
    let short_view = ui_short.mount(component(move |_| {
        div().w(px(360.0)).h(px(300.0)).p(px(16.0)).child(
            div().w(px(190.0)).child(
                Select::new(
                    Some("a"),
                    vec![SelectOption::new("a", "A"), SelectOption::new("b", "B")],
                )
                .full_width()
                .open(short_open),
            ),
        )
    }))?;
    accept(&mut ui_short, short_view, 360.0, 300.0)?;
    let short_trigger = find_nodes_by_role(&ui_short, short_view, Role::ComboBox)?[0];
    let short_trigger_rect = view_rect(&ui_short, short_view, short_trigger)?;
    let short_tree = ui_short.semantic_tree(short_view)?;
    let short_popup_rect = short_tree
        .nodes
        .values()
        .find(|n| n.role == Role::ListBox)
        .and_then(|n| n.bounds)
        .expect("short adaptive listbox bounds");
    let short_option_rect = short_tree
        .nodes
        .values()
        .find(|n| n.role == Role::ListBoxOption && n.label.as_deref() == Some("A"))
        .and_then(|n| n.bounds)
        .expect("short adaptive option bounds");
    // ListBox sits inside the 1px popup border on each side.
    assert!(
        short_popup_rect.size.width + px(4.0) >= short_trigger_rect.size.width,
        "adaptive popup should be at least as wide as trigger: trigger={short_trigger_rect:?}, popup={short_popup_rect:?}"
    );
    assert!(
        short_option_rect.size.width + px(16.0) >= short_popup_rect.size.width,
        "option row should stretch across the popup width: popup={short_popup_rect:?}, option={short_option_rect:?}"
    );

    // Explicit match_trigger_width(true) locks popup width to the trigger.
    let mut ui_fixed = Ui::new();
    let fixed_open = ui_fixed.context().signal(true);
    let fixed_view = ui_fixed.mount(component(move |_| {
        div().w(px(360.0)).h(px(300.0)).p(px(16.0)).child(
            div().w(px(130.0)).child(
                Select::new(
                    Some("design"),
                    vec![SelectOption::new("design", "Design systems and tokens")],
                )
                .full_width()
                .match_trigger_width(true)
                .open(fixed_open),
            ),
        )
    }))?;
    accept(&mut ui_fixed, fixed_view, 360.0, 300.0)?;
    let fixed_trigger = find_nodes_by_role(&ui_fixed, fixed_view, Role::ComboBox)?[0];
    let fixed_trigger_rect = view_rect(&ui_fixed, fixed_view, fixed_trigger)?;
    let fixed_popup_rect = ui_fixed
        .semantic_tree(fixed_view)?
        .nodes
        .values()
        .find(|n| n.role == Role::ListBox)
        .and_then(|n| n.bounds)
        .expect("fixed listbox bounds");
    assert!(
        fixed_popup_rect.size.width <= fixed_trigger_rect.size.width + px(1.0),
        "match_trigger_width(true) should lock popup width to trigger: trigger={fixed_trigger_rect:?}, popup={fixed_popup_rect:?}"
    );

    Ok(())
}

#[test]
fn select_option_labels_and_descriptions_update_reactively_in_place() -> Result<()> {
    let mut ui = Ui::new();
    let lang = ui.context().signal("en");
    let value = ui.context().signal(Some(SharedString::from("light")));
    let open = ui.context().signal(true);

    let view = ui.mount(component(move |_| {
        let light_label = solor::style::Property::from_signal(lang, |&l| {
            SharedString::from(if l == "zh" { "浅色" } else { "Light" })
        });
        let light_desc = solor::style::Property::from_signal(lang, |&l| {
            SharedString::from(if l == "zh" {
                "明亮界面"
            } else {
                "Bright UI"
            })
        });
        let dark_label = solor::style::Property::from_signal(lang, |&l| {
            SharedString::from(if l == "zh" { "深色" } else { "Dark" })
        });
        let zen_label = solor::style::Property::from_signal(lang, |&l| {
            SharedString::from(if l == "zh" { "Z-禅意" } else { "Auto" })
        });
        div().w(px(360.0)).h(px(320.0)).p(px(16.0)).child(
            Select::new(
                value,
                [
                    SelectOption::new("light", light_label).description(light_desc),
                    SelectOption::new("dark", dark_label),
                    SelectOption::new("zen", zen_label),
                ],
            )
            .open(open),
        )
    }))?;

    fn collect_text(draws: &[solor::Draw], out: &mut Vec<String>) {
        for draw in draws {
            match draw {
                solor::Draw::Text { paragraph, .. } => out.push(paragraph.text.to_string()),
                solor::Draw::Group { draws, .. } => collect_text(draws, out),
                solor::Draw::LayerPair { inputs, .. } => {
                    collect_text(&inputs[0], out);
                    collect_text(&inputs[1], out);
                }
                _ => {}
            }
        }
    }

    accept(&mut ui, view, 360.0, 320.0)?;
    let trigger_id_before = find_nodes_by_role(&ui, view, Role::ComboBox)?[0];
    let sem_en = ui.semantic_tree(view)?;
    assert_eq!(
        sem_en
            .get(trigger_id_before)
            .and_then(|n| n.value.as_deref()),
        Some("Light")
    );
    let option_labels_en: Vec<&str> = sem_en
        .nodes
        .values()
        .filter(|n| n.role == Role::ListBoxOption)
        .filter_map(|n| n.label.as_deref())
        .collect();
    assert!(option_labels_en.contains(&"Light"));
    assert!(option_labels_en.contains(&"Dark"));
    assert!(option_labels_en.contains(&"Auto"));

    let frame_en = ui.record_frame(view)?;
    let mut texts_en = Vec::new();
    collect_text(frame_en.draws(), &mut texts_en);
    assert!(texts_en.iter().any(|t| t == "Bright UI"));

    // Switch language signal in place — Select node identity must stay unchanged while
    // trigger text, popup option labels/descriptions, semantics, and typeahead update live.
    {
        let mut cx = ui.context();
        cx.set(lang, "zh")?;
    }
    accept(&mut ui, view, 360.0, 320.0)?;
    let trigger_id_after = find_nodes_by_role(&ui, view, Role::ComboBox)?[0];
    assert_eq!(trigger_id_before, trigger_id_after);

    let sem_zh = ui.semantic_tree(view)?;
    assert_eq!(
        sem_zh
            .get(trigger_id_after)
            .and_then(|n| n.value.as_deref()),
        Some("浅色")
    );
    let option_labels_zh: Vec<&str> = sem_zh
        .nodes
        .values()
        .filter(|n| n.role == Role::ListBoxOption)
        .filter_map(|n| n.label.as_deref())
        .collect();
    assert!(option_labels_zh.contains(&"浅色"));
    assert!(option_labels_zh.contains(&"深色"));
    assert!(option_labels_zh.contains(&"Z-禅意"));

    let frame_zh = ui.record_frame(view)?;
    let mut texts_zh = Vec::new();
    collect_text(frame_zh.draws(), &mut texts_zh);
    assert!(texts_zh.iter().any(|t| t == "明亮界面"));

    // Typeahead matches the updated label ("Z-禅意") and Enter commits "zen".
    ui.dispatch_semantic_action(view, trigger_id_after, SemanticAction::Focus)?;
    ui.dispatch_key(view, &KeyEvent::new(Key::Character('z'), KeyState::Down))?;
    ui.dispatch_key(view, &KeyEvent::new(Key::Enter, KeyState::Down))?;
    ui.flush()?;
    assert_eq!(*ui.context().read(value)?, Some(SharedString::from("zen")));

    Ok(())
}
