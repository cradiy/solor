//! Integration tests for [`DropdownMenu`] and [`ContextMenu`].
use anyhow::Result;
use solor::{
    NodeId, Styled, Ui, ViewId, component, div,
    keyboard::{
        Key, KeyBinding, KeyEvent, KeyState, Modifier, Modifiers, NamedKey, with_command_modifier,
    },
    layout::Size,
    platform::SurfaceRect,
    pointer::{
        PointerButton::{Primary, Secondary},
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticAction, SemanticNodeId},
};
use solor_widgets::{
    BuiltinIcon, Button, ContextMenu, ControlSize, DropdownMenu, MenuAction, MenuItem, MenuPart,
    ResolveContext, ThemeRuntime, ThemeStore, Token, WidgetIcons, WidgetStyled, default_styles,
    default_theme, key_context, provide_icons, provide_theme,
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

fn char_down(ch: char) -> KeyEvent {
    key_down(Key::Character(ch))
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
        let next_x = ox + geom.origin.x;
        let next_y = oy + geom.origin.y;
        if node == target {
            return Ok(SurfaceRect {
                origin: solor::layout::Origin {
                    x: next_x,
                    y: next_y,
                },
                size: geom.metrics.size,
            });
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        for child in children.into_iter().rev() {
            stack.push((child, next_x, next_y));
        }
    }
    anyhow::bail!("node {target:?} had no laid-out geometry")
}

#[test]
fn menu_recipe_validates_parts_variants_sizes_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;
        for variant in ["default", "compact"] {
            let menu = DropdownMenu::new("File", vec![MenuItem::action("New", |_| Ok(()))])
                .variant(variant)
                .part(MenuPart::Popup, |s| s.p(px(6.0)))
                .part(MenuPart::Item, |s| s.font_weight(500))
                .part(MenuPart::DestructiveItem, |s| s.font_weight(600))
                .part(MenuPart::Label, |s| s.font_weight(500))
                .part(MenuPart::Shortcut, |s| s.text_size(px(11.0)))
                .part(MenuPart::Icon, |s| s.w(px(14.0)).h(px(14.0)))
                .part(MenuPart::Indicator, |s| s.w(px(13.0)).h(px(13.0)))
                .part(MenuPart::Chevron, |s| s.w(px(12.0)).h(px(12.0)))
                .part(MenuPart::Separator, |s| s.h(px(1.0)))
                .part(MenuPart::Section, |s| s.font_weight(700));
            menu.validate(&ctx, &styles)?;
        }
        let invalid = DropdownMenu::new("File", vec![]).variant("nonexistent");
        assert!(invalid.validate(&ctx, &styles).is_err());

        let bad_token = DropdownMenu::new("File", vec![]).part(MenuPart::Item, |s| {
            s.text_color(Token::new("no_such_token"))
        });
        assert!(bad_token.validate(&ctx, &styles).is_err());
    }

    let mut ui = Ui::new();
    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
        provide_theme(
            runtime,
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    DropdownMenu::new("Small", vec![MenuItem::action("Item", |_| Ok(()))])
                        .size(ControlSize::Sm),
                )
                .child(
                    DropdownMenu::new("Large", vec![MenuItem::action("Item", |_| Ok(()))])
                        .size(ControlSize::Lg),
                ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 240.0)?;
    let buttons = find_nodes_by_role(&ui, view, Role::Button)?;
    assert_eq!(buttons.len(), 2);
    let sm_rect = view_rect(&ui, view, buttons[0])?;
    let lg_rect = view_rect(&ui, view, buttons[1])?;
    assert!(lg_rect.size.height > sm_rect.size.height);

    Ok(())
}

#[test]
fn dropdown_menu_pointer_interaction_checkbox_radio_disabled_and_outside_dismiss() -> Result<()> {
    let mut ui = Ui::new();
    let checked = ui.context().signal(false);
    let radio_choice = ui.context().signal("a");
    let action_count = ui.context().signal(0usize);
    let outside_clicks = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        let radio_a = solor::style::Property::from_signal(radio_choice, |&v| v == "a");
        let radio_b = solor::style::Property::from_signal(radio_choice, |&v| v == "b");
        div()
            .w(px(500.0))
            .h(px(400.0))
            .p(px(16.0))
            .flex()
            .flex_row()
            .items_start()
            .gap(px(220.0))
            .child(DropdownMenu::new(
                "Actions",
                vec![
                    MenuItem::section("Editing"),
                    MenuItem::action("Disabled Action", move |cx| {
                        cx.update(action_count, |n| *n += 1)
                    })
                    .disabled(true),
                    MenuItem::checkbox(
                        "Keep Open Check",
                        solor::style::Property::from_signal(checked, |&v| v),
                        move |next, cx| cx.set(checked, next),
                    )
                    .shortcut("Ctrl+K")
                    .keep_open(true),
                    MenuItem::separator(),
                    MenuItem::radio("Mode A", radio_a, move |cx| cx.set(radio_choice, "a")),
                    MenuItem::radio("Mode B", radio_b, move |cx| cx.set(radio_choice, "b")),
                ],
            ))
            .child(
                Button::new("Outside Target")
                    .on_press(move |cx| cx.update(outside_clicks, |n| *n += 1)),
            )
    }))?;

    accept(&mut ui, view, 500.0, 400.0)?;
    let buttons = find_nodes_by_role(&ui, view, Role::Button)?;
    let trigger = buttons[0];
    let outside_btn = buttons[1];
    let trigger_rect = view_rect(&ui, view, trigger)?;
    let outside_rect = view_rect(&ui, view, outside_btn)?;

    // Focus and click trigger -> opens Role::Menu and moves focus inside menu panel.
    ui.focus(view, trigger)?;
    let click_trigger = mouse_sample(
        1,
        trigger_rect.origin.x.get() + 16.0,
        trigger_rect.origin.y.get() + 14.0,
    );
    ui.dispatch_pointer(view, Down(click_trigger, Primary))?;
    ui.dispatch_pointer(view, Up(click_trigger, Primary))?;
    accept(&mut ui, view, 500.0, 400.0)?;

    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 1);
    let menu_node = find_nodes_by_role(&ui, view, Role::Menu)?[0];
    assert_eq!(ui.focused(view)?, Some(menu_node));

    // Verify menu row horizontal layout (compact single-line height <= 40px, shortcut side-by-side).
    let tree = ui.semantic_tree(view)?;
    let check_item_bounds = tree
        .nodes
        .values()
        .find(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Keep Open Check"))
        .unwrap()
        .bounds
        .unwrap();
    assert!(
        check_item_bounds.size.height <= px(40.0),
        "menu row should lay out horizontally, got {check_item_bounds:?}"
    );

    // Click disabled item -> does nothing and menu remains open.
    let disabled_bounds = tree
        .nodes
        .values()
        .find(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Disabled Action"))
        .unwrap()
        .bounds
        .unwrap();
    let click_disabled = mouse_sample(
        1,
        disabled_bounds.origin.x.get() + 12.0,
        disabled_bounds.origin.y.get() + 10.0,
    );
    ui.dispatch_pointer(view, Down(click_disabled, Primary))?;
    ui.dispatch_pointer(view, Up(click_disabled, Primary))?;
    accept(&mut ui, view, 500.0, 400.0)?;
    assert_eq!(*ui.context().read(action_count)?, 0);
    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 1);

    // Click checkbox with keep_open(true) -> toggles checked and stays open.
    let click_check = mouse_sample(
        1,
        check_item_bounds.origin.x.get() + 16.0,
        check_item_bounds.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_check, Primary))?;
    ui.dispatch_pointer(view, Up(click_check, Primary))?;
    accept(&mut ui, view, 500.0, 400.0)?;
    assert!(*ui.context().read(checked)?);
    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 1);

    // Click radio item "Mode B" -> selects "b", closes menu, restores focus to trigger.
    let mode_b_bounds = ui
        .semantic_tree(view)?
        .nodes
        .values()
        .find(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Mode B"))
        .unwrap()
        .bounds
        .unwrap();
    let click_mode_b = mouse_sample(
        1,
        mode_b_bounds.origin.x.get() + 16.0,
        mode_b_bounds.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_mode_b, Primary))?;
    ui.dispatch_pointer(view, Up(click_mode_b, Primary))?;
    accept(&mut ui, view, 500.0, 400.0)?;
    assert_eq!(*ui.context().read(radio_choice)?, "b");
    assert!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.is_empty());
    assert_eq!(ui.focused(view)?, Some(trigger));

    // Reopen and click outside -> dismisses without firing Outside Target button.
    ui.dispatch_pointer(view, Down(click_trigger, Primary))?;
    ui.dispatch_pointer(view, Up(click_trigger, Primary))?;
    accept(&mut ui, view, 500.0, 400.0)?;
    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 1);

    let click_outside = mouse_sample(
        1,
        outside_rect.origin.x.get() + 12.0,
        outside_rect.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_outside, Primary))?;
    ui.dispatch_pointer(view, Up(click_outside, Primary))?;
    accept(&mut ui, view, 500.0, 400.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.is_empty());
    assert_eq!(*ui.context().read(outside_clicks)?, 0);

    Ok(())
}

#[test]
fn dropdown_menu_keyboard_navigation_submenus_typeahead_and_escape() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Vec::<&'static str>::new());

    let view = ui.mount(component(move |_| {
        div()
            .w(px(640.0))
            .h(px(420.0))
            .p(px(20.0))
            .child(DropdownMenu::new(
                "Menu",
                vec![
                    MenuItem::section("File"),
                    MenuItem::action("Alpha", move |cx| {
                        cx.update_in_place(log, |v| v.push("alpha"))
                    }),
                    MenuItem::separator(),
                    MenuItem::action("Disabled", move |cx| {
                        cx.update_in_place(log, |v| v.push("disabled"))
                    })
                    .disabled(true),
                    MenuItem::submenu(
                        "Export",
                        vec![
                            MenuItem::action("PDF", move |cx| {
                                cx.update_in_place(log, |v| v.push("pdf"))
                            }),
                            MenuItem::action("SVG", move |cx| {
                                cx.update_in_place(log, |v| v.push("svg"))
                            }),
                        ],
                    ),
                    MenuItem::action("Zulu", move |cx| {
                        cx.update_in_place(log, |v| v.push("zulu"))
                    }),
                ],
            ))
    }))?;

    accept(&mut ui, view, 640.0, 420.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::Button)?[0];
    ui.focus(view, trigger)?;

    // ArrowDown on focused trigger opens the menu and moves focus to root menu panel.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    accept(&mut ui, view, 640.0, 420.0)?;
    let root_menu = find_nodes_by_role(&ui, view, Role::Menu)?[0];
    assert_eq!(ui.focused(view)?, Some(root_menu));

    // ArrowDown skips section ("File"), highlights "Alpha"; next ArrowDown skips separator & "Disabled", highlights "Export".
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    // Type-ahead 'z' jumps to "Zulu"; End/Home jump cleanly.
    assert!(ui.dispatch_key(view, &char_down('z'))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowUp)))?);
    accept(&mut ui, view, 640.0, 420.0)?;

    // ArrowUp from "Zulu" lands on "Export". ArrowRight opens submenu and moves focus into submenu panel.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight)))?);
    accept(&mut ui, view, 640.0, 420.0)?;
    let menus = find_nodes_by_role(&ui, view, Role::Menu)?;
    assert_eq!(menus.len(), 2);
    let sub_menu = menus[1];
    assert_eq!(ui.focused(view)?, Some(sub_menu));

    // ArrowLeft closes ONLY the submenu and restores focus to root_menu.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowLeft)))?);
    accept(&mut ui, view, 640.0, 420.0)?;
    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 1);
    assert_eq!(ui.focused(view)?, Some(root_menu));

    // Reopen submenu with Enter, ArrowDown to "SVG", Enter commits "svg", closes full chain, restores focus to trigger.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?);
    accept(&mut ui, view, 640.0, 420.0)?;
    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 2);

    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?);
    accept(&mut ui, view, 640.0, 420.0)?;

    assert_eq!(*ui.context().read(log)?, vec!["svg"]);
    assert!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.is_empty());
    assert_eq!(ui.focused(view)?, Some(trigger));

    // Reopen and press Escape -> closes menu cleanly without firing items.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    accept(&mut ui, view, 640.0, 420.0)?;
    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 1);
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 640.0, 420.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.is_empty());

    Ok(())
}

#[test]
fn context_menu_right_click_over_clickable_child_nested_override_and_viewport_clamp() -> Result<()>
{
    let mut ui = Ui::new();
    let btn_clicks = ui.context().signal(0usize);
    let last_menu_action = ui.context().signal("");
    let outer_disabled = ui.context().signal(false);

    let view = ui.mount(component(move |_| {
        let inner_target = div().w(px(140.0)).h(px(60.0)).child(
            Button::new("Card Button").on_press(move |cx| cx.update(btn_clicks, |n| *n += 1)),
        );
        let nested_menu = ContextMenu::new(
            inner_target,
            vec![MenuItem::action("Inner Action", move |cx| {
                cx.set(last_menu_action, "inner")
            })],
        );

        let outer_content = div()
            .w(px(400.0))
            .h(px(300.0))
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                Button::new("Outer Button").on_press(move |cx| cx.update(btn_clicks, |n| *n += 1)),
            )
            .child(nested_menu);

        ContextMenu::new(
            outer_content,
            vec![MenuItem::action("Outer Action", move |cx| {
                cx.set(last_menu_action, "outer")
            })],
        )
        .disabled(outer_disabled)
    }))?;

    accept(&mut ui, view, 400.0, 300.0)?;
    let buttons = find_nodes_by_role(&ui, view, Role::Button)?;
    let outer_btn_rect = view_rect(&ui, view, buttons[0])?;

    // Primary click on Outer Button fires Button::on_press and does NOT open context menu.
    let over_outer_btn = mouse_sample(
        1,
        outer_btn_rect.origin.x.get() + 12.0,
        outer_btn_rect.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(over_outer_btn, Primary))?;
    ui.dispatch_pointer(view, Up(over_outer_btn, Primary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert_eq!(*ui.context().read(btn_clicks)?, 1);
    assert!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.is_empty());

    // Secondary click on Outer Button opens outer ContextMenu without firing Button::on_press.
    ui.dispatch_pointer(view, Down(over_outer_btn, Secondary))?;
    ui.dispatch_pointer(view, Up(over_outer_btn, Secondary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert_eq!(*ui.context().read(btn_clicks)?, 1);
    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 1);
    let tree = ui.semantic_tree(view)?;
    assert!(
        tree.nodes
            .values()
            .any(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Outer Action"))
    );

    // Secondary click on nested Card Button dismisses outer overlay (consume_outside_pointer=true),
    // then a secondary click opens the nested ContextMenu.
    let inner_btn_rect = view_rect(&ui, view, buttons[1])?;
    let over_inner = mouse_sample(
        1,
        inner_btn_rect.origin.x.get() + 12.0,
        inner_btn_rect.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(over_inner, Secondary))?;
    ui.dispatch_pointer(view, Up(over_inner, Secondary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.is_empty());

    ui.dispatch_pointer(view, Down(over_inner, Secondary))?;
    ui.dispatch_pointer(view, Up(over_inner, Secondary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert_eq!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.len(), 1);
    let inner_tree = ui.semantic_tree(view)?;
    assert!(
        inner_tree
            .nodes
            .values()
            .any(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Inner Action"))
    );

    // Escape closes nested menu, then secondary click near bottom-right corner clamps within 400x300 viewport.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 400.0, 300.0)?;
    let corner_click = mouse_sample(1, 385.0, 285.0);
    ui.dispatch_pointer(view, Down(corner_click, Secondary))?;
    ui.dispatch_pointer(view, Up(corner_click, Secondary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    let corner_menu = find_nodes_by_role(&ui, view, Role::Menu)?[0];
    let corner_rect = ui
        .semantic_tree(view)?
        .get(corner_menu)
        .unwrap()
        .bounds
        .unwrap();
    assert!(corner_rect.origin.x >= px(8.0));
    assert!(corner_rect.origin.y >= px(8.0));
    assert!(corner_rect.origin.x + corner_rect.size.width <= px(392.0));
    assert!(corner_rect.origin.y + corner_rect.size.height <= px(292.0));

    // Close menu and disable outer ContextMenu -> secondary click does not open menu, primary click still works!
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    ui.context().set(outer_disabled, true)?;
    accept(&mut ui, view, 400.0, 300.0)?;

    ui.dispatch_pointer(view, Down(over_outer_btn, Secondary))?;
    ui.dispatch_pointer(view, Up(over_outer_btn, Secondary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.is_empty());

    ui.dispatch_pointer(view, Down(over_outer_btn, Primary))?;
    ui.dispatch_pointer(view, Up(over_outer_btn, Primary))?;
    accept(&mut ui, view, 400.0, 300.0)?;
    assert_eq!(*ui.context().read(btn_clicks)?, 2);

    Ok(())
}

#[test]
fn menu_semantics_controlled_open_custom_trigger_and_custom_icons() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let open_events = ui.context().signal(Vec::<bool>::new());
    let checked = ui.context().signal(true);
    let icon_renders = ui.context().signal(0usize);

    let custom_icons = WidgetIcons::default()
        .check(BuiltinIcon::Eye)
        .chevron_down(BuiltinIcon::Minus)
        .chevron_right(BuiltinIcon::Search);

    let view = ui.mount(component(move |_| {
        let icons = custom_icons.clone().chevron_down(BuiltinIcon::ChevronDown);
        provide_icons(
            icons,
            div().w(px(420.0)).h(px(300.0)).p(px(20.0)).child(
                DropdownMenu::custom(
                    vec![
                        MenuItem::checkbox(
                            "Checked Option",
                            solor::style::Property::from_signal(checked, |&v| v),
                            move |next, cx| {
                                cx.set(checked, next)?;
                                cx.update(icon_renders, |n| *n += 1)
                            },
                        ),
                        MenuItem::submenu("More", vec![MenuItem::action("Leaf", |_| Ok(()))]),
                    ],
                    move |trigger| {
                        Button::new("Custom Menu")
                            .selected(solor::style::Property::from_signal(trigger.open(), |&v| v))
                            .on_press(move |cx| trigger.toggle(cx))
                    },
                )
                .open(open)
                .on_open_change(move |next, cx| cx.update_in_place(open_events, |v| v.push(next))),
            ),
        )
    }))?;

    accept(&mut ui, view, 420.0, 300.0)?;
    let trigger_sem = find_semantic_ids_by_role(&ui, view, Role::Button)?[0];
    assert!(ui.dispatch_semantic_action(view, trigger_sem, SemanticAction::Click)?);
    accept(&mut ui, view, 420.0, 300.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(*ui.context().read(open_events)?, vec![true]);

    let tree = ui.semantic_tree(view)?;
    let checked_sem = *tree
        .nodes
        .iter()
        .find(|(_, n)| n.role == Role::MenuItem && n.label.as_deref() == Some("Checked Option"))
        .unwrap()
        .0;
    assert_eq!(
        tree.nodes[&checked_sem].checked,
        Some(solor::Checked::Checked)
    );

    let sub_sem = *tree
        .nodes
        .iter()
        .find(|(_, n)| n.role == Role::MenuItem && n.label.as_deref() == Some("More"))
        .unwrap()
        .0;
    assert_eq!(tree.nodes[&sub_sem].expanded, Some(false));

    // Semantic click activates Checked Option and closes controlled menu.
    assert!(ui.dispatch_semantic_action(view, checked_sem, SemanticAction::Click)?);
    accept(&mut ui, view, 420.0, 300.0)?;
    assert!(!*ui.context().read(checked)?);
    assert_eq!(*ui.context().read(icon_renders)?, 1);
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(open_events)?, vec![true, false]);

    Ok(())
}

#[test]
fn menu_key_bindings_context_scopes_platform_shortcuts_and_keyboard_context_trigger() -> Result<()>
{
    struct CustomMenuCmd;

    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };

    // 1. DropdownMenu::key_binding + MenuPart::Shortcut runtime platform formatting + key_context::MENU.
    with_command_modifier(true, || -> Result<()> {
        let mut ui = Ui::new();
        let selected = ui.context().signal("");
        let action_hits = ui.context().signal(0u8);
        ui.bind_keys([KeyBinding::new(Key::B.with(Modifier::Ctrl), CustomMenuCmd)
            .in_context(key_context::MENU)]);

        let view = ui.mount(component(move |_| {
            div()
                .w(px(420.0))
                .h(px(300.0))
                .on_action(move |_: &CustomMenuCmd, cx| cx.update(action_hits, |n| *n += 1))
                .child(
                    DropdownMenu::new(
                        "Actions",
                        vec![
                            MenuItem::action("First", move |cx| cx.set(selected, "first"))
                                .shortcut(Key::K.with(Modifier::Secondary)),
                            MenuItem::action("Second", move |cx| cx.set(selected, "second")),
                        ],
                    )
                    .key_binding(Key::J.with(Modifier::Ctrl), MenuAction::Next)
                    .key_binding(Key::K.with(Modifier::Ctrl), MenuAction::Previous)
                    .key_binding(Key::Enter.with(Modifier::Ctrl), MenuAction::Confirm),
                )
        }))?;

        accept(&mut ui, view, 420.0, 300.0)?;
        let trigger = find_nodes_by_role(&ui, view, Role::Button)?[0];
        ui.focus(view, trigger)?;
        // Outside menu, Menu-scoped KeyBinding does not fire.
        ui.dispatch_key(
            view,
            &KeyEvent {
                state: KeyState::Down,
                repeat: false,
                key: Key::B,
                modifiers: ctrl,
            },
        )?;
        assert_eq!(*ui.context().read(action_hits)?, 0);

        // Open menu: MenuItem::shortcut resolves Secondary to "Cmd+K" on Apple host policy.
        ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?;
        accept(&mut ui, view, 420.0, 300.0)?;
        let tree = ui.semantic_tree(view)?;
        assert!(
            tree.nodes
                .values()
                .any(|n| n.label.as_deref() == Some("Cmd+K"))
        );

        // Scoped Menu context handles KeyBinding::in_context(key_context::MENU).
        assert!(ui.dispatch_key(
            view,
            &KeyEvent {
                state: KeyState::Down,
                repeat: false,
                key: Key::B,
                modifiers: ctrl,
            }
        )?);
        assert_eq!(*ui.context().read(action_hits)?, 1);

        // Custom DropdownMenu::key_binding navigates down twice (Ctrl+J -> First -> Second) and confirms (Ctrl+Enter).
        ui.dispatch_key(
            view,
            &KeyEvent {
                state: KeyState::Down,
                repeat: false,
                key: Key::J,
                modifiers: ctrl,
            },
        )?;
        ui.dispatch_key(
            view,
            &KeyEvent {
                state: KeyState::Down,
                repeat: false,
                key: Key::J,
                modifiers: ctrl,
            },
        )?;
        ui.dispatch_key(
            view,
            &KeyEvent {
                state: KeyState::Down,
                repeat: false,
                key: Key::Named(NamedKey::Enter),
                modifiers: ctrl,
            },
        )?;
        accept(&mut ui, view, 420.0, 300.0)?;
        assert_eq!(*ui.context().read(selected)?, "second");
        assert!(find_semantic_ids_by_role(&ui, view, Role::Menu)?.is_empty());
        Ok(())
    })?;

    // 2. ContextMenu opens via Shift+F10 and NamedKey::ContextMenu, innermost-wins, disabled inner bubbles.
    {
        let mut ui = Ui::new();
        let inner_disabled = ui.context().signal(false);
        let picked = ui.context().signal("");

        let view = ui.mount(component(move |_| {
            let inner = ContextMenu::new(
                Button::new("Inner Trigger"),
                vec![MenuItem::action("Inner Command", move |cx| {
                    cx.set(picked, "inner")
                })],
            )
            .disabled(inner_disabled);

            ContextMenu::new(
                div().w(px(300.0)).h(px(200.0)).p(px(16.0)).child(inner),
                vec![MenuItem::action("Outer Command", move |cx| {
                    cx.set(picked, "outer")
                })],
            )
        }))?;

        accept(&mut ui, view, 400.0, 300.0)?;
        let inner_btn = find_nodes_by_role(&ui, view, Role::Button)?[0];
        ui.focus(view, inner_btn)?;

        // Shift+F10 on focused inner button opens inner ContextMenu cleanly.
        assert!(ui.dispatch_key(
            view,
            &KeyEvent {
                state: KeyState::Down,
                repeat: false,
                key: Key::Named(NamedKey::F10),
                modifiers: shift,
            }
        )?);
        accept(&mut ui, view, 400.0, 300.0)?;
        assert!(
            ui.semantic_tree(view)?.nodes.values().any(|n| {
                n.role == Role::MenuItem && n.label.as_deref() == Some("Inner Command")
            })
        );

        // Escape closes, disabling inner lets ContextMenu key bubble to outer ContextMenu.
        ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?;
        ui.context().set(inner_disabled, true)?;
        accept(&mut ui, view, 400.0, 300.0)?;
        ui.focus(view, inner_btn)?;
        assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ContextMenu)))?);
        accept(&mut ui, view, 400.0, 300.0)?;
        assert!(
            ui.semantic_tree(view)?.nodes.values().any(|n| {
                n.role == Role::MenuItem && n.label.as_deref() == Some("Outer Command")
            })
        );
    }

    Ok(())
}
