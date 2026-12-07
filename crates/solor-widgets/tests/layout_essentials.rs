//! Integration tests for [`Divider`], [`Tag`], and [`Breadcrumb`].
use anyhow::Result;
use solor::{
    NodeId, SharedString, Styled, Ui, ViewId, component, div,
    layout::Size,
    px,
    semantics::{Checked, Orientation, Role, SemanticNodeId},
};
use solor_widgets::{
    Breadcrumb, BreadcrumbItem, BreadcrumbPart, BreadcrumbSeparator, BuiltinIcon, ControlSize,
    Divider, DividerLabelAlign, DividerPart, ResolveContext, Tag, TagPart, ThemeRuntime,
    ThemeStore, WidgetStyled, default_styles, default_theme, provide_theme,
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

#[test]
fn layout_essentials_recipes_validate_variants_parts_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;

        for variant in ["default", "subtle", "strong", "dashed", "dotted"] {
            Divider::new()
                .label("Section")
                .variant(variant)
                .part(DividerPart::Line, |s| s.h(px(2.0)))
                .part(DividerPart::Label, |s| s.text_size(px(12.0)))
                .validate(&ctx, &styles)?;
        }
        assert!(
            Divider::new()
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );

        for variant in [
            "neutral", "outline", "primary", "accent", "success", "warning", "error", "info",
        ] {
            Tag::new("Beta")
                .variant(variant)
                .size(ControlSize::Sm)
                .part(TagPart::Label, |s| s.font_weight(600))
                .part(TagPart::Icon, |s| s.w(px(12.0)))
                .part(TagPart::CloseButton, |s| s.opacity(0.9))
                .validate(&ctx, &styles)?;
        }
        assert!(
            Tag::new("Bad")
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );

        for variant in ["default", "subtle"] {
            Breadcrumb::new([BreadcrumbItem::new("root", "Home")])
                .variant(variant)
                .size(ControlSize::Md)
                .part(BreadcrumbPart::Item, |s| s.px(px(6.0)))
                .part(BreadcrumbPart::Current, |s| s.font_weight(700))
                .part(BreadcrumbPart::Separator, |s| s.text_size(px(12.0)))
                .part(BreadcrumbPart::Icon, |s| s.w(px(14.0)))
                .part(BreadcrumbPart::Ellipsis, |s| s.min_w(px(24.0)))
                .validate(&ctx, &styles)?;
        }
        assert!(
            Breadcrumb::new([BreadcrumbItem::new("root", "Home")])
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn divider_horizontal_vertical_labeled_and_variants_render_with_bounds() -> Result<()> {
    let mut ui = Ui::new();

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div()
                .w(px(400.0))
                .h(px(220.0))
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(Divider::horizontal())
                .child(
                    Divider::horizontal()
                        .label("Details")
                        .label_align(DividerLabelAlign::Start)
                        .dashed(true)
                        .thickness(px(2.0)),
                )
                .child(
                    div()
                        .h(px(32.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child("Left")
                        .child(Divider::vertical())
                        .child("Right"),
                ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 220.0)?;
    let groups = find_nodes_by_role(&ui, view, Role::Group)?;
    assert_eq!(groups.len(), 3);

    let tree = ui.semantic_tree(view)?;
    let horiz = tree.get(SemanticNodeId::Element(groups[0])).expect("h1");
    let labeled = tree.get(SemanticNodeId::Element(groups[1])).expect("h2");
    let vert = tree.get(SemanticNodeId::Element(groups[2])).expect("v1");

    assert_eq!(horiz.orientation, Some(Orientation::Horizontal));
    assert_eq!(labeled.label.as_deref(), Some("Details"));
    assert_eq!(vert.orientation, Some(Orientation::Vertical));
    assert!(horiz.bounds.expect("horiz bounds").size.width.get() > 300.0);
    assert!(vert.bounds.expect("vert bounds").size.height.get() >= 30.0);
    Ok(())
}

#[test]
fn tag_static_clickable_selectable_closable_isolation_and_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0u32);
    let closes = ui.context().signal(0u32);
    let controlled_sel = ui.context().signal(false);
    let sel_events = ui.context().signal(Vec::<bool>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div()
                .w(px(480.0))
                .h(px(220.0))
                .p(px(16.0))
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(Tag::new("Readonly").variant("info"))
                .child(
                    Tag::new("Filter")
                        .icon(BuiltinIcon::Check)
                        .selected(controlled_sel)
                        .on_select_change(move |next, cx| {
                            cx.set(controlled_sel, next)?;
                            cx.update_in_place(sel_events, |list| list.push(next))
                        })
                        .on_click(move |cx| cx.update_in_place(clicks, |n| *n += 1))
                        .close_label("Remove Filter")
                        .on_close(move |cx| cx.update_in_place(closes, |n| *n += 1)),
                )
                .child(
                    Tag::new("Locked")
                        .selectable(true)
                        .disabled(true)
                        .close_label("Remove Locked")
                        .on_close(move |cx| cx.update_in_place(closes, |n| *n += 1)),
                ),
        )
    }))?;

    accept(&mut ui, view, 480.0, 220.0)?;

    // Static tag is non-focusable Role::Group with no interactive button descendants.
    let readonly = find_node_by_role_and_label(&ui, view, Role::Group, "Readonly")?;
    let readonly_tree = ui.semantic_tree(view)?;
    let readonly_sem = readonly_tree
        .get(SemanticNodeId::Element(readonly))
        .expect("readonly");
    assert!(!readonly_sem.focusable);
    assert!(readonly_sem.children.iter().all(|child| {
        readonly_tree
            .get(*child)
            .is_some_and(|n| n.role != Role::Button)
    }));

    // Filter tag exposes sibling body button and close button (no nested Role::Button).
    let filter_btn = find_node_by_role_and_label(&ui, view, Role::Button, "Filter")?;
    let remove_filter = find_node_by_role_and_label(&ui, view, Role::Button, "Remove Filter")?;

    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(filter_btn))
            .and_then(|n| n.checked),
        Some(Checked::Unchecked)
    );

    // Clicking Filter toggles selection + fires on_click, without closing.
    assert!(ui.click(view, filter_btn)?);
    accept(&mut ui, view, 480.0, 220.0)?;
    assert!(*ui.context().read(controlled_sel)?);
    assert_eq!(*ui.context().read(sel_events)?, vec![true]);
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert_eq!(*ui.context().read(closes)?, 0);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(filter_btn))
            .and_then(|n| n.checked),
        Some(Checked::Checked)
    );

    // Clicking Remove Filter fires on_close ONLY and must NOT fire on_click or on_select_change.
    assert!(ui.click(view, remove_filter)?);
    accept(&mut ui, view, 480.0, 220.0)?;
    assert_eq!(*ui.context().read(closes)?, 1);
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert_eq!(*ui.context().read(sel_events)?, vec![true]);

    // Disabled tag ignores close button presses.
    let remove_locked = find_node_by_role_and_label(&ui, view, Role::Button, "Remove Locked")?;
    assert!(!ui.click(view, remove_locked)?);
    assert_eq!(*ui.context().read(closes)?, 1);
    Ok(())
}

#[test]
fn breadcrumb_navigation_current_item_and_reactive_updates() -> Result<()> {
    let mut ui = Ui::new();
    let items = ui.context().signal(vec![
        BreadcrumbItem::new("home", "Workspace").icon(BuiltinIcon::Search),
        BreadcrumbItem::new("crates", "Crates"),
        BreadcrumbItem::new("disabled_seg", "Locked").disabled(true),
        BreadcrumbItem::new("widgets", "solor-widgets"),
    ]);
    let navigated = ui.context().signal(Vec::<SharedString>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(520.0)).h(px(160.0)).p(px(16.0)).child(
                Breadcrumb::new(items)
                    .separator(BreadcrumbSeparator::Slash)
                    .on_navigate(move |id, cx| cx.update_in_place(navigated, |list| list.push(id))),
            ),
        )
    }))?;

    accept(&mut ui, view, 520.0, 160.0)?;

    // Terminal item is non-interactive Role::Label; ancestors are Role::Button.
    let home = find_node_by_role_and_label(&ui, view, Role::Button, "Workspace")?;
    let crates = find_node_by_role_and_label(&ui, view, Role::Button, "Crates")?;
    let locked = find_node_by_role_and_label(&ui, view, Role::Button, "Locked")?;
    let current = find_node_by_role_and_label(&ui, view, Role::Label, "solor-widgets")?;
    assert!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(current))
            .is_some()
    );

    assert!(ui.click(view, crates)?);
    assert!(ui.click(view, home)?);
    assert!(!ui.click(view, locked)?);
    accept(&mut ui, view, 520.0, 160.0)?;
    assert_eq!(
        *ui.context().read(navigated)?,
        vec![SharedString::from("crates"), SharedString::from("home")]
    );

    // Updating items reactively exposes the new terminal item as Role::Label and turns previous tail into Button.
    ui.context().update_in_place(items, |list| {
        list.push(BreadcrumbItem::new("number_input", "number_input.rs"));
    })?;
    accept(&mut ui, view, 520.0, 160.0)?;
    let old_tail_btn = find_node_by_role_and_label(&ui, view, Role::Button, "solor-widgets")?;
    let new_tail = find_node_by_role_and_label(&ui, view, Role::Label, "number_input.rs")?;
    assert!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(new_tail))
            .is_some()
    );
    assert!(ui.click(view, old_tail_btn)?);
    assert_eq!(
        ui.context().read(navigated)?.last(),
        Some(&SharedString::from("widgets"))
    );
    Ok(())
}

#[test]
fn breadcrumb_max_items_collapse_opens_menu_and_navigates_collapsed_item() -> Result<()> {
    let mut ui = Ui::new();
    let navigated = ui.context().signal(Vec::<SharedString>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(560.0)).h(px(360.0)).p(px(20.0)).child(
                Breadcrumb::new([
                    BreadcrumbItem::new("root", "Root"),
                    BreadcrumbItem::new("apps", "Apps"),
                    BreadcrumbItem::new("studio", "Studio"),
                    BreadcrumbItem::new("src", "src"),
                    BreadcrumbItem::new("file", "mod.rs"),
                ])
                .max_items(3)
                .items_before_collapse(1)
                .on_navigate(move |id, cx| cx.update_in_place(navigated, |list| list.push(id))),
            ),
        )
    }))?;

    accept(&mut ui, view, 560.0, 360.0)?;

    // Visible buttons should be Root and "...", while "Apps" and "Studio" are collapsed into the overflow menu.
    let more_btn = find_node_by_role_and_label(&ui, view, Role::Button, "More breadcrumbs")?;
    assert!(find_node_by_role_and_label(&ui, view, Role::Button, "Apps").is_err());

    assert!(ui.click(view, more_btn)?);
    accept(&mut ui, view, 560.0, 360.0)?;
    accept(&mut ui, view, 560.0, 360.0)?;

    let apps_item = find_node_by_role_and_label(&ui, view, Role::MenuItem, "Apps")?;
    let _studio_item = find_node_by_role_and_label(&ui, view, Role::MenuItem, "Studio")?;
    assert!(ui.click(view, apps_item)?);
    accept(&mut ui, view, 560.0, 360.0)?;
    assert_eq!(
        *ui.context().read(navigated)?,
        vec![SharedString::from("apps")]
    );
    Ok(())
}

#[test]
fn breadcrumb_disabled_suppresses_navigation_and_overflow_menu() -> Result<()> {
    let mut ui = Ui::new();
    let navigated = ui.context().signal(0u32);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(480.0)).h(px(220.0)).p(px(16.0)).child(
                Breadcrumb::new([
                    BreadcrumbItem::new("a", "One"),
                    BreadcrumbItem::new("b", "Two"),
                    BreadcrumbItem::new("c", "Three"),
                    BreadcrumbItem::new("d", "Four"),
                ])
                .max_items(3)
                .disabled(true)
                .on_navigate(move |_, cx| cx.update_in_place(navigated, |n| *n += 1)),
            ),
        )
    }))?;

    accept(&mut ui, view, 480.0, 220.0)?;
    let one = find_node_by_role_and_label(&ui, view, Role::Button, "One")?;
    let more = find_node_by_role_and_label(&ui, view, Role::Button, "More breadcrumbs")?;
    assert!(!ui.click(view, one)?);
    assert!(!ui.click(view, more)?);
    assert_eq!(*ui.context().read(navigated)?, 0);
    assert!(find_nodes_by_role(&ui, view, Role::MenuItem)?.is_empty());
    Ok(())
}
