//! Integration tests for [`Pagination`].
use anyhow::Result;
use solor::{
    NodeId, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::Size,
    px,
    semantics::{Role, SemanticNodeId},
};
use solor_widgets::{
    ControlSize, Pagination, PaginationPart, ResolveContext, ThemeRuntime, ThemeStore,
    WidgetStyled, default_styles, default_theme, provide_theme,
};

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

fn find_node_by_role_and_label(ui: &Ui, view: ViewId, role: Role, label: &str) -> Result<NodeId> {
    let tree = ui.semantic_tree(view)?;
    find_nodes_by_role(ui, view, role)?
        .into_iter()
        .find(|&id| {
            tree.get(SemanticNodeId::Element(id))
                .and_then(|n| n.label.as_deref())
                == Some(label)
        })
        .ok_or_else(|| anyhow::anyhow!("missing node with role {role:?} and label {label:?}"))
}

fn has_semantic_label(ui: &Ui, view: ViewId, label: &str) -> Result<bool> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .any(|node| node.label.as_deref() == Some(label)))
}

fn key_down(key: Key) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

#[test]
fn pagination_recipe_validates_parts_variants_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;
        for variant in ["default", "outlined", "ghost", "pill"] {
            for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
                Pagination::new(12)
                    .variant(variant)
                    .size(size)
                    .part(PaginationPart::Item, |s| s.px(px(6.0)))
                    .part(PaginationPart::ActiveItem, |s| s.font_weight(700))
                    .part(PaginationPart::NavButton, |s| s.opacity(0.95))
                    .part(PaginationPart::Ellipsis, |s| s.min_w(px(24.0)))
                    .part(PaginationPart::Summary, |s| s.text_size(px(12.0)))
                    .validate(&ctx, &styles)?;
            }
        }
        assert!(
            Pagination::new(10)
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn pagination_clicks_pages_nav_edges_and_ellipsis_jump() -> Result<()> {
    let mut ui = Ui::new();
    let page = ui.context().signal(1usize);
    let changes = ui.context().signal(Vec::<usize>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(760.0)).h(px(120.0)).p(px(16.0)).child(
                Pagination::new(20)
                    .page(page)
                    .show_edges(true)
                    .on_page_change(move |next, cx| {
                        cx.update_in_place(changes, |list| list.push(next))
                    }),
            ),
        )
    }))?;

    accept(&mut ui, view, 760.0, 120.0)?;

    // Start on page 1: First/Previous are disabled; Page 1 is selected.
    let first_btn = find_node_by_role_and_label(&ui, view, Role::Button, "First page")?;
    let prev_btn = find_node_by_role_and_label(&ui, view, Role::Button, "Previous page")?;
    let page_1 = find_node_by_role_and_label(&ui, view, Role::Button, "Page 1")?;
    assert!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(page_1))
            .and_then(|n| n.selected)
            == Some(true)
    );
    assert!(!ui.click(view, first_btn)?);
    assert!(!ui.click(view, prev_btn)?);

    // Click Page 3 -> updates signal & enables backward controls.
    let page_3 = find_node_by_role_and_label(&ui, view, Role::Button, "Page 3")?;
    assert!(ui.click(view, page_3)?);
    accept(&mut ui, view, 760.0, 120.0)?;
    assert_eq!(*ui.context().read(page)?, 3);
    assert!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(find_node_by_role_and_label(
                &ui,
                view,
                Role::Button,
                "Page 3"
            )?,))
            .and_then(|n| n.selected)
            == Some(true)
    );

    // Next -> 4, forward ellipsis (+5) -> 9, backward ellipsis (-5) -> 4.
    let next_btn = find_node_by_role_and_label(&ui, view, Role::Button, "Next page")?;
    assert!(ui.click(view, next_btn)?);
    accept(&mut ui, view, 760.0, 120.0)?;
    assert_eq!(*ui.context().read(page)?, 4);

    let jump_fwd = find_node_by_role_and_label(&ui, view, Role::Button, "Jump forward 5 pages")?;
    assert!(ui.click(view, jump_fwd)?);
    accept(&mut ui, view, 760.0, 120.0)?;
    assert_eq!(*ui.context().read(page)?, 9);

    let jump_back = find_node_by_role_and_label(&ui, view, Role::Button, "Jump backward 5 pages")?;
    assert!(ui.click(view, jump_back)?);
    accept(&mut ui, view, 760.0, 120.0)?;
    assert_eq!(*ui.context().read(page)?, 4);

    // Last -> 20 disables Next & Last; First -> 1 restores start.
    let last_btn = find_node_by_role_and_label(&ui, view, Role::Button, "Last page")?;
    assert!(ui.click(view, last_btn)?);
    accept(&mut ui, view, 760.0, 120.0)?;
    assert_eq!(*ui.context().read(page)?, 20);
    assert!(!ui.click(
        view,
        find_node_by_role_and_label(&ui, view, Role::Button, "Next page")?
    )?);
    assert!(!ui.click(
        view,
        find_node_by_role_and_label(&ui, view, Role::Button, "Last page")?
    )?);

    assert!(ui.click(
        view,
        find_node_by_role_and_label(&ui, view, Role::Button, "First page")?
    )?);
    accept(&mut ui, view, 760.0, 120.0)?;
    assert_eq!(*ui.context().read(page)?, 1);
    assert_eq!(*ui.context().read(changes)?, vec![3, 4, 9, 4, 20, 1]);
    Ok(())
}

#[test]
fn pagination_from_items_summary_and_page_size_selector_clamping() -> Result<()> {
    let mut ui = Ui::new();
    let total_items = ui.context().signal(95usize);
    let page = ui.context().signal(9usize);
    let page_size = ui.context().signal(10usize);
    let size_events = ui.context().signal(Vec::<(usize, usize)>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(900.0)).h(px(360.0)).p(px(16.0)).child(
                Pagination::from_items(total_items)
                    .page(page)
                    .page_size(page_size)
                    .page_size_options([10, 20, 50])
                    .show_total(true)
                    .on_page_size_change(move |clamped_page, new_size, cx| {
                        cx.update_in_place(size_events, |list| list.push((clamped_page, new_size)))
                    }),
            ),
        )
    }))?;

    accept(&mut ui, view, 900.0, 360.0)?;
    assert!(has_semantic_label(&ui, view, "81-90 of 95 items")?);

    // Open the embedded page-size Select and pick "50 / page" via keyboard (Down, Down, Enter).
    let select_trigger = find_node_by_role_and_label(&ui, view, Role::ComboBox, "Items per page")?;
    ui.focus(view, select_trigger)?;
    accept(&mut ui, view, 900.0, 360.0)?;
    ui.dispatch_key(view, &key_down(Key::Space))?;
    accept(&mut ui, view, 900.0, 360.0)?;
    ui.dispatch_key(view, &key_down(Key::ArrowDown))?;
    ui.dispatch_key(view, &key_down(Key::ArrowDown))?;
    ui.dispatch_key(view, &key_down(Key::Enter))?;
    accept(&mut ui, view, 900.0, 360.0)?;

    assert_eq!(*ui.context().read(page_size)?, 50);
    // 95 items @ 50/page => 2 pages; page 9 clamps cleanly to 2.
    assert_eq!(*ui.context().read(page)?, 2);
    assert_eq!(*ui.context().read(size_events)?, vec![(2, 50)]);
    assert!(has_semantic_label(&ui, view, "51-95 of 95 items")?);

    // Dropping total_items to 0 updates summary cleanly and keeps minimum 1 page.
    let _ = ui.context().set(total_items, 0);
    accept(&mut ui, view, 900.0, 360.0)?;
    assert!(has_semantic_label(&ui, view, "0 items")?);
    assert!(find_node_by_role_and_label(&ui, view, Role::Button, "Page 1").is_ok());

    // Verify custom total_formatter builder compiles and emits custom text.
    let mut fmt_ui = Ui::new();
    let fmt_view = fmt_ui.mount(component(|cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
        provide_theme(
            runtime,
            div().w(px(640.0)).h(px(100.0)).child(
                Pagination::from_items(42)
                    .default_page(2)
                    .default_page_size(15)
                    .total_formatter(|s| {
                        SharedString::from(format!(
                            "Showing {}-{} ({} total)",
                            s.start_item, s.end_item, s.total_items
                        ))
                    }),
            ),
        )
    }))?;
    accept(&mut fmt_ui, fmt_view, 640.0, 100.0)?;
    assert!(has_semantic_label(
        &fmt_ui,
        fmt_view,
        "Showing 16-30 (42 total)"
    )?);
    Ok(())
}

#[test]
fn pagination_simple_quick_jumper_hide_single_page_and_disabled() -> Result<()> {
    // 1. Simple mode + disabled gating
    let mut simple_ui = Ui::new();
    let simple_page = simple_ui.context().signal(1usize);
    let simple_disabled = simple_ui.context().signal(false);
    let simple_view = simple_ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
        provide_theme(
            runtime,
            div().w(px(480.0)).h(px(120.0)).p(px(16.0)).child(
                Pagination::new(8)
                    .page(simple_page)
                    .simple(true)
                    .disabled(simple_disabled),
            ),
        )
    }))?;
    accept(&mut simple_ui, simple_view, 480.0, 120.0)?;
    assert!(has_semantic_label(&simple_ui, simple_view, "/ 8")?);
    assert!(find_node_by_role_and_label(&simple_ui, simple_view, Role::Button, "Page 1").is_err());
    let next_btn = find_node_by_role_and_label(&simple_ui, simple_view, Role::Button, "Next page")?;
    assert!(simple_ui.click(simple_view, next_btn)?);
    accept(&mut simple_ui, simple_view, 480.0, 120.0)?;
    assert_eq!(*simple_ui.context().read(simple_page)?, 2);

    let _ = simple_ui.context().set(simple_disabled, true);
    accept(&mut simple_ui, simple_view, 480.0, 120.0)?;
    assert!(!simple_ui.click(
        simple_view,
        find_node_by_role_and_label(&simple_ui, simple_view, Role::Button, "Next page")?
    )?);
    assert_eq!(*simple_ui.context().read(simple_page)?, 2);

    // 2. Quick jumper input clamping and direct page jump
    let mut jump_ui = Ui::new();
    let jump_page = jump_ui.context().signal(1usize);
    let jump_view = jump_ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
        provide_theme(
            runtime,
            div()
                .w(px(760.0))
                .h(px(120.0))
                .p(px(16.0))
                .child(Pagination::new(12).page(jump_page).show_quick_jumper(true)),
        )
    }))?;
    accept(&mut jump_ui, jump_view, 760.0, 120.0)?;
    let input_node = find_nodes_by_role(&jump_ui, jump_view, Role::TextInput)?[0];
    jump_ui.focus(jump_view, input_node)?;
    accept(&mut jump_ui, jump_view, 760.0, 120.0)?;

    let select_all = KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::Character('a'),
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
    };
    assert!(jump_ui.dispatch_key(jump_view, &select_all)?);
    for ch in ['9', '9'] {
        assert!(jump_ui.dispatch_key(jump_view, &key_down(Key::Character(ch)))?);
    }
    assert!(jump_ui.dispatch_key(jump_view, &key_down(Key::Enter))?);
    accept(&mut jump_ui, jump_view, 760.0, 120.0)?;
    assert_eq!(*jump_ui.context().read(jump_page)?, 12);

    assert!(jump_ui.dispatch_key(jump_view, &select_all)?);
    assert!(jump_ui.dispatch_key(jump_view, &key_down(Key::Character('7')))?);
    assert!(jump_ui.dispatch_key(jump_view, &key_down(Key::Enter))?);
    accept(&mut jump_ui, jump_view, 760.0, 120.0)?;
    assert_eq!(*jump_ui.context().read(jump_page)?, 7);

    // 3. hide_on_single_page dynamically unmounts/mounts content
    let mut hide_ui = Ui::new();
    let items_sig = hide_ui.context().signal(8usize);
    let hide_view = hide_ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
        provide_theme(
            runtime,
            div().w(px(640.0)).h(px(120.0)).p(px(16.0)).child(
                Pagination::from_items(items_sig)
                    .default_page_size(10)
                    .hide_on_single_page(true),
            ),
        )
    }))?;
    accept(&mut hide_ui, hide_view, 640.0, 120.0)?;
    assert!(find_nodes_by_role(&hide_ui, hide_view, Role::Button)?.is_empty());

    let _ = hide_ui.context().set(items_sig, 25);
    accept(&mut hide_ui, hide_view, 640.0, 120.0)?;
    assert!(find_node_by_role_and_label(&hide_ui, hide_view, Role::Button, "Page 3").is_ok());

    Ok(())
}
