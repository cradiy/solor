//! Integration tests for [`TreeView`] virtualized hierarchical tree navigation, expansion,
//! multi-selection, semantics, and custom key bindings.
use std::collections::BTreeSet;

use anyhow::Result;
use solor::{
    ListScrollHandle, NodeId, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyBinding, KeyEvent, KeyState, Modifier, Modifiers, NamedKey},
    layout::Size,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticNode, SemanticNodeId},
};
use solor_widgets::{
    BuiltinIcon, Button, ControlSize, ResolveContext, ThemeRuntime, ThemeStore, TreeNode,
    TreeSelectionMode, TreeView, TreeViewAction, TreeViewPart, WidgetStyled, default_styles,
    default_theme, key_context, provide_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn mouse_sample_mods(id: u64, x: f32, y: f32, modifiers: Modifiers) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers,
    }
}

fn secondary_modifiers() -> Modifiers {
    Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

fn key_event(key: Key, state: KeyState, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        state,
        repeat: false,
        key,
        modifiers,
    }
}

fn key_down(key: Key) -> KeyEvent {
    key_event(key, KeyState::Down, Modifiers::default())
}

fn key_down_mods(key: Key, modifiers: Modifiers) -> KeyEvent {
    key_event(key, KeyState::Down, modifiers)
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

/// Runs two layout/flush passes so `uniform_list` mounts rows from viewport geometry.
fn accept_list(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    accept(ui, view, width, height)?;
    accept(ui, view, width, height)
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

fn tree_item_labels(ui: &Ui, view: ViewId) -> Result<Vec<String>> {
    let tree = ui.semantic_tree(view)?;
    let nodes = find_nodes_by_role(ui, view, Role::TreeItem)?;
    Ok(nodes
        .into_iter()
        .filter_map(|id| {
            tree.nodes
                .get(&SemanticNodeId::Element(id))
                .and_then(|n| n.label.as_ref().map(|s| s.as_str().to_owned()))
        })
        .collect())
}

fn find_tree_item<'a>(tree: &'a solor::semantics::SemanticTree, label: &str) -> &'a SemanticNode {
    tree.nodes
        .values()
        .find(|n| n.role == Role::TreeItem && n.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("missing TreeItem '{label}'"))
}

fn sample_workspace_tree() -> Vec<TreeNode> {
    vec![
        TreeNode::new("src", "src")
            .badge("3")
            .icon(BuiltinIcon::Plus)
            .children([
                TreeNode::new("main", "main.rs").badge("1.2 KB"),
                TreeNode::new("locked", "locked.rs").disabled(true),
                TreeNode::new("widgets", "widgets").children([
                    TreeNode::new("tree", "tree_view.rs"),
                    TreeNode::new("btn", "button.rs"),
                ]),
            ]),
        TreeNode::new("target", "target")
            .disabled(true)
            .children([TreeNode::new("debug", "debug")]),
        TreeNode::new("cargo", "Cargo.toml"),
    ]
}

#[test]
fn tree_view_recipe_validates_variants_sizes_parts_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;
        for variant in ["default", "plain", "compact", "comfortable"] {
            for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
                let widget = TreeView::new(sample_workspace_tree())
                    .variant(variant)
                    .size(size)
                    .part(TreeViewPart::Row, |s| s.min_h(px(30.0)))
                    .part(TreeViewPart::Chevron, |s| s.w(px(14.0)))
                    .part(TreeViewPart::Icon, |s| s.w(px(15.0)))
                    .part(TreeViewPart::Label, |s| s.font_weight(500))
                    .part(TreeViewPart::Badge, |s| s.text_size(px(11.0)))
                    .part(TreeViewPart::IndentGuide, |s| s.w(px(1.0)))
                    .part(TreeViewPart::Empty, |s| s.text_size(px(13.0)));
                widget.validate(&ctx, &styles)?;
            }
        }
        assert!(
            TreeView::new(Vec::new())
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn tree_view_keyboard_navigation_expand_collapse_parent_jump_and_disabled_skip() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(None::<SharedString>);
    let expanded = ui.context().signal(BTreeSet::new());
    let activated = ui.context().signal(None::<SharedString>);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        provide_theme(
            runtime,
            div().w(px(400.0)).h(px(360.0)).child(
                TreeView::new(sample_workspace_tree())
                    .accessible_label("Workspace Tree")
                    .selected(selected)
                    .expanded(expanded)
                    .on_select(move |id, cx| cx.set(selected, Some(id)))
                    .on_activate(move |id, cx| cx.set(activated, Some(id))),
            ),
        )
    }))?;

    accept_list(&mut ui, view, 400.0, 360.0)?;

    // Root tree semantic role and initial collapsed top-level rows.
    assert_eq!(find_nodes_by_role(&ui, view, Role::Tree)?.len(), 1);
    assert_eq!(
        tree_item_labels(&ui, view)?,
        vec!["src", "target", "Cargo.toml"]
    );
    {
        let tree = ui.semantic_tree(view)?;
        let src = find_tree_item(&tree, "src");
        assert_eq!(src.level, Some(1));
        assert_eq!(src.expanded, Some(false));
        let target = find_tree_item(&tree, "target");
        assert!(target.disabled);
        let cargo = find_tree_item(&tree, "Cargo.toml");
        assert_eq!(cargo.expanded, None);
    }

    // Focus tree (initial active is "src"). ArrowDown skips disabled "target" -> "Cargo.toml".
    assert!(ui.focus_next(view)?.is_some());
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowDown))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Space))?);
    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("cargo"))
    );

    // Home returns to "src"; ArrowRight expands "src", second ArrowRight moves to "main.rs".
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Home)))?);
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowRight))?);
    accept_list(&mut ui, view, 400.0, 360.0)?;
    assert!(
        ui.context()
            .read(expanded)?
            .contains(&SharedString::from("src"))
    );
    assert_eq!(
        tree_item_labels(&ui, view)?,
        vec![
            "src",
            "main.rs",
            "locked.rs",
            "widgets",
            "target",
            "Cargo.toml"
        ]
    );
    {
        let tree = ui.semantic_tree(view)?;
        assert_eq!(find_tree_item(&tree, "src").expanded, Some(true));
        assert_eq!(find_tree_item(&tree, "main.rs").level, Some(2));
    }

    // ArrowRight on expanded "src" steps into "main.rs"; ArrowDown skips disabled "locked.rs" -> "widgets".
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowRight))?);
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowDown))?);
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowRight))?); // Expand "widgets"
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowRight))?); // Step into "tree_view.rs"
    accept_list(&mut ui, view, 400.0, 360.0)?;
    {
        let tree = ui.semantic_tree(view)?;
        assert_eq!(find_tree_item(&tree, "tree_view.rs").level, Some(3));
    }

    // Enter activates "tree_view.rs" and selects it in Single mode.
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    assert_eq!(
        *ui.context().read(activated)?,
        Some(SharedString::from("tree"))
    );
    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("tree"))
    );

    // ArrowLeft from leaf jumps to parent "widgets"; ArrowLeft again collapses "widgets";
    // ArrowLeft from collapsed "widgets" jumps to "src".
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowLeft))?);
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowLeft))?);
    accept_list(&mut ui, view, 400.0, 360.0)?;
    assert!(
        !ui.context()
            .read(expanded)?
            .contains(&SharedString::from("widgets"))
    );
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowLeft))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Space))?);
    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("src"))
    );

    Ok(())
}

#[test]
fn tree_view_custom_key_bindings_and_key_context_scoping() -> Result<()> {
    struct TreeScopedAction;

    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };

    let mut ui = Ui::new();
    let selected = ui.context().signal(None::<SharedString>);
    let activated = ui.context().signal(None::<SharedString>);
    let scoped_hits = ui.context().signal(0u8);

    ui.bind_keys([KeyBinding::new(Key::F8, TreeScopedAction).in_context(key_context::TREE_VIEW)]);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        provide_theme(
            runtime,
            div()
                .w(px(420.0))
                .h(px(360.0))
                .on_action(move |_: &TreeScopedAction, cx| {
                    cx.update_in_place(scoped_hits, |n| *n += 1)
                })
                .child(Button::new("Other Button"))
                .child(
                    TreeView::new(sample_workspace_tree())
                        .selected(selected)
                        .key_binding(Key::J.with(Modifier::Ctrl), TreeViewAction::Next)
                        .key_binding(Key::K.with(Modifier::Ctrl), TreeViewAction::Previous)
                        .key_binding(Key::L.with(Modifier::Ctrl), TreeViewAction::ExpandOrNext)
                        .key_binding(
                            Key::H.with(Modifier::Ctrl),
                            TreeViewAction::CollapseOrParent,
                        )
                        .key_binding(Key::M.with(Modifier::Ctrl), TreeViewAction::Activate)
                        .on_select(move |id, cx| cx.set(selected, Some(id)))
                        .on_activate(move |id, cx| cx.set(activated, Some(id))),
                ),
        )
    }))?;

    accept_list(&mut ui, view, 420.0, 360.0)?;

    // Focused on Button -> TREE_VIEW scoped key binding must not trigger.
    assert!(ui.focus_next(view)?.is_some());
    let _ = ui.dispatch_key(view, &key_down(Key::F8))?;
    assert_eq!(*ui.context().read(scoped_hits)?, 0);

    // Move focus to TreeView -> TREE_VIEW scoped binding triggers.
    assert!(ui.focus_next(view)?.is_some());
    assert!(ui.dispatch_key(view, &key_down(Key::F8))?);
    assert_eq!(*ui.context().read(scoped_hits)?, 1);

    // Ctrl+L expands "src", Ctrl+J moves into "main.rs", Ctrl+J skips disabled "locked.rs" -> "widgets",
    // Ctrl+K steps back to "main.rs", Ctrl+M activates "main.rs".
    assert!(ui.dispatch_key(view, &key_down_mods(Key::L, ctrl))?);
    assert!(ui.dispatch_key(view, &key_down_mods(Key::J, ctrl))?);
    assert!(ui.dispatch_key(view, &key_down_mods(Key::J, ctrl))?);
    assert!(ui.dispatch_key(view, &key_down_mods(Key::K, ctrl))?);
    assert!(ui.dispatch_key(view, &key_down_mods(Key::M, ctrl))?);
    accept_list(&mut ui, view, 420.0, 360.0)?;

    assert_eq!(
        *ui.context().read(activated)?,
        Some(SharedString::from("main"))
    );
    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("main"))
    );

    // Ctrl+H jumps back to parent "src".
    assert!(ui.dispatch_key(view, &key_down_mods(Key::H, ctrl))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Space))?);
    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("src"))
    );
    Ok(())
}

#[test]
fn tree_view_multiple_selection_ctrl_shift_click_space_toggle_and_select_all() -> Result<()> {
    let mut ui = Ui::new();
    let selected_ids = ui.context().signal(BTreeSet::new());
    let selection_log = ui.context().signal(Vec::<Vec<SharedString>>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        provide_theme(
            runtime,
            div().w(px(360.0)).h(px(360.0)).child(
                TreeView::new(sample_workspace_tree())
                    .selection_mode(TreeSelectionMode::Multiple)
                    .default_expanded(["src", "widgets"])
                    .selected_ids(selected_ids)
                    .on_selection_change(move |ids, cx| {
                        cx.update_in_place(selection_log, |log| log.push(ids))
                    }),
            ),
        )
    }))?;

    accept_list(&mut ui, view, 360.0, 360.0)?;
    // Enabled visible rows: src, main.rs, widgets, tree_view.rs, button.rs, Cargo.toml.
    assert!(ui.focus_next(view)?.is_some());

    // Space toggles "src"; ArrowDown + Space adds "main.rs"; Space again removes "main.rs".
    assert!(ui.dispatch_key(view, &key_down(Key::Space))?);
    assert!(ui.dispatch_key(view, &key_down(Key::ArrowDown))?);
    assert!(ui.dispatch_key(view, &key_down(Key::Space))?);
    assert_eq!(
        *ui.context().read(selected_ids)?,
        BTreeSet::from([SharedString::from("src"), SharedString::from("main")])
    );

    // Ctrl+Click "Cargo.toml" keeps existing selection and adds "cargo".
    let cargo_rect = {
        let tree = ui.semantic_tree(view)?;
        find_tree_item(&tree, "Cargo.toml")
            .bounds
            .expect("cargo bounds")
    };
    let cx = cargo_rect.origin.x.get() + 48.0;
    let cy = cargo_rect.origin.y.get() + cargo_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(
        view,
        Down(mouse_sample_mods(1, cx, cy, secondary_modifiers()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample_mods(1, cx, cy, secondary_modifiers()), Primary),
    )?;
    assert_eq!(
        *ui.context().read(selected_ids)?,
        BTreeSet::from([
            SharedString::from("src"),
            SharedString::from("main"),
            SharedString::from("cargo")
        ])
    );

    // Normal click "main.rs" sets single selection + anchor, then Shift+ArrowDown twice extends to "widgets" and "tree".
    let main_rect = {
        let tree = ui.semantic_tree(view)?;
        find_tree_item(&tree, "main.rs")
            .bounds
            .expect("main bounds")
    };
    let mx = main_rect.origin.x.get() + 48.0;
    let my = main_rect.origin.y.get() + main_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, mx, my), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, mx, my), Primary))?;
    assert_eq!(
        *ui.context().read(selected_ids)?,
        BTreeSet::from([SharedString::from("main")])
    );

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    assert!(ui.dispatch_key(view, &key_down_mods(Key::ArrowDown, shift))?);
    assert!(ui.dispatch_key(view, &key_down_mods(Key::ArrowDown, shift))?);
    assert_eq!(
        *ui.context().read(selected_ids)?,
        BTreeSet::from([
            SharedString::from("main"),
            SharedString::from("widgets"),
            SharedString::from("tree"),
        ])
    );

    // Secondary+A selects all enabled visible items (6 items, excluding disabled "locked" and "target").
    assert!(ui.dispatch_key(view, &key_down_mods(Key::A, secondary_modifiers()))?);
    assert_eq!(ui.context().read(selected_ids)?.len(), 6);
    assert!(
        !ui.context()
            .read(selected_ids)?
            .contains(&SharedString::from("locked"))
    );
    assert!(
        !ui.context()
            .read(selected_ids)?
            .contains(&SharedString::from("target"))
    );
    assert!(!ui.context().read(selection_log)?.is_empty());

    Ok(())
}

#[test]
fn tree_view_pointer_chevron_vs_row_double_click_lazy_branch_and_virtualization() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(Some(SharedString::from("cargo")));
    let activated = ui.context().signal(None::<SharedString>);
    let expanded = ui.context().signal(BTreeSet::new());
    let nodes = ui.context().signal(vec![
        TreeNode::new("lazy", "Lazy Remote").has_children(true),
        TreeNode::new("cargo", "Cargo.toml"),
    ]);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        provide_theme(
            runtime,
            div().w(px(360.0)).h(px(360.0)).child(
                TreeView::new(nodes)
                    .selected(selected)
                    .expanded(expanded)
                    .on_select(move |id, cx| cx.set(selected, Some(id)))
                    .on_activate(move |id, cx| cx.set(activated, Some(id)))
                    .on_toggle(move |id, is_exp, cx| {
                        if id.as_str() == "lazy" && is_exp {
                            cx.update_in_place(nodes, |list| {
                                if list[0].children.is_empty() {
                                    list[0].children = vec![TreeNode::new("fetched", "fetched.rs")];
                                }
                            })?;
                        }
                        Ok(())
                    }),
            ),
        )
    }))?;

    accept_list(&mut ui, view, 360.0, 360.0)?;

    // Clicking the chevron of "lazy" expands it and triggers lazy child loading WITHOUT changing selection.
    let lazy_rect = {
        let tree = ui.semantic_tree(view)?;
        find_tree_item(&tree, "Lazy Remote")
            .bounds
            .expect("lazy bounds")
    };
    let chevron_x = lazy_rect.origin.x.get() + 14.0;
    let chevron_y = lazy_rect.origin.y.get() + lazy_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, chevron_x, chevron_y), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, chevron_x, chevron_y), Primary))?;
    accept_list(&mut ui, view, 360.0, 360.0)?;

    assert_eq!(
        *ui.context().read(selected)?,
        Some(SharedString::from("cargo"))
    );
    assert_eq!(
        tree_item_labels(&ui, view)?,
        vec!["Lazy Remote", "fetched.rs", "Cargo.toml"]
    );

    // Double-clicking the "Lazy Remote" branch row toggles collapse.
    let row_x = lazy_rect.origin.x.get() + 72.0;
    ui.dispatch_pointer(view, Down(mouse_sample(1, row_x, chevron_y), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, row_x, chevron_y), Primary))?;
    ui.dispatch_pointer(view, Down(mouse_sample(1, row_x, chevron_y), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, row_x, chevron_y), Primary))?;
    accept_list(&mut ui, view, 360.0, 360.0)?;
    assert_eq!(
        tree_item_labels(&ui, view)?,
        vec!["Lazy Remote", "Cargo.toml"]
    );

    // Double-clicking leaf "Cargo.toml" fires on_activate.
    let cargo_rect = {
        let tree = ui.semantic_tree(view)?;
        find_tree_item(&tree, "Cargo.toml")
            .bounds
            .expect("cargo bounds")
    };
    let cx = cargo_rect.origin.x.get() + 48.0;
    let cy = cargo_rect.origin.y.get() + cargo_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Down(mouse_sample(1, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, cx, cy), Primary))?;
    assert_eq!(
        *ui.context().read(activated)?,
        Some(SharedString::from("cargo"))
    );

    // Virtualization check: 200 nodes inside 280px height mounts only a small visible window.
    let mut ui_big = Ui::new();
    let scroll_handle = ListScrollHandle::new();
    let big_nodes: Vec<TreeNode> = (0..200)
        .map(|i| TreeNode::new(format!("node-{i}"), format!("Item {i}")))
        .collect();
    let big_scroll = scroll_handle.clone();
    let big_view = ui_big.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
        provide_theme(
            runtime,
            div().w(px(300.0)).h(px(300.0)).child(
                TreeView::new(big_nodes.clone())
                    .row_height(px(28.0))
                    .scroll_handle(big_scroll.clone()),
            ),
        )
    }))?;
    accept_list(&mut ui_big, big_view, 300.0, 300.0)?;

    let mounted = find_nodes_by_role(&ui_big, big_view, Role::TreeItem)?;
    assert!(!mounted.is_empty() && mounted.len() < 30);

    Ok(())
}
