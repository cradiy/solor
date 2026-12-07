//! Integration tests for [`Alert`], [`EmptyState`], [`Skeleton`], [`Avatar`], and [`AvatarGroup`].
use anyhow::Result;
use solor::{
    NodeId, Styled, Ui, ViewId, component, div,
    layout::Size,
    px,
    semantics::{Role, SemanticNodeId},
};
use solor_widgets::{
    Alert, AlertKind, AlertPart, Avatar, AvatarGroup, AvatarPart, AvatarShape, AvatarStatus,
    BuiltinIcon, Button, ControlSize, EmptyState, EmptyStatePart, ResolveContext, Skeleton,
    SkeletonAnimation, SkeletonPart, SkeletonShape, ThemeRuntime, ThemeStore, WidgetStyled,
    default_styles, default_theme, provide_theme,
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

fn node_size(ui: &Ui, view: ViewId, node: NodeId) -> Size {
    ui.geometry(view, node)
        .map(|g| g.metrics.size)
        .unwrap_or(Size {
            width: px(0.0),
            height: px(0.0),
        })
}

#[test]
fn feedback_essentials_recipes_validate_variants_parts_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;

        for variant in ["neutral", "info", "success", "warning", "error", "solid"] {
            Alert::new("Notice")
                .description("Details")
                .variant(variant)
                .size(ControlSize::Md)
                .part(AlertPart::Icon, |s| s.opacity(0.9))
                .part(AlertPart::Title, |s| s.font_weight(600))
                .part(AlertPart::Description, |s| s.opacity(0.95))
                .part(AlertPart::Actions, |s| s.gap(px(8.0)))
                .part(AlertPart::CloseButton, |s| s.opacity(0.85))
                .validate(&ctx, &styles)?;
        }
        assert!(
            Alert::new("Bad")
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );

        for variant in ["default", "card", "dashed"] {
            EmptyState::new("Nothing here")
                .variant(variant)
                .size(ControlSize::Md)
                .part(EmptyStatePart::Icon, |s| s.opacity(0.95))
                .part(EmptyStatePart::Title, |s| s.font_weight(600))
                .part(EmptyStatePart::Description, |s| s.opacity(0.9))
                .part(EmptyStatePart::Actions, |s| s.gap(px(10.0)))
                .validate(&ctx, &styles)?;
        }
        assert!(
            EmptyState::new("Bad")
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );

        for variant in ["default", "subtle"] {
            Skeleton::text(3)
                .variant(variant)
                .size(ControlSize::Sm)
                .part(SkeletonPart::Block, |s| s.opacity(0.9))
                .part(SkeletonPart::Line, |s| s.h(px(12.0)))
                .validate(&ctx, &styles)?;
        }
        assert!(
            Skeleton::new()
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );

        for variant in ["default", "subtle", "primary", "accent", "bordered"] {
            Avatar::from_name("Ada Lovelace")
                .variant(variant)
                .size(ControlSize::Lg)
                .part(AvatarPart::Fallback, |s| s.font_weight(700))
                .part(AvatarPart::Image, |s| s.opacity(1.0))
                .part(AvatarPart::Status, |s| s.w(px(10.0)))
                .part(AvatarPart::Overflow, |s| s.font_weight(600))
                .validate(&ctx, &styles)?;
        }
        assert!(
            Avatar::new()
                .variant("unknown")
                .validate(&ctx, &styles)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn alert_semantics_action_uncontrolled_dismiss_and_controlled_open() -> Result<()> {
    let mut ui = Ui::new();
    let actions_clicked = ui.context().signal(0usize);
    let closed_count = ui.context().signal(0usize);
    let controlled_open = ui.context().signal(true);

    let view =
        ui.mount(component(move |cx| {
            let store = ThemeStore::new(default_theme(), "light").expect("theme");
            let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

            provide_theme(
                runtime,
                div()
                    .w(px(640.0))
                    .h(px(420.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .child(
                        Alert::warning("Token expiring soon")
                            .description("Rotate API keys within 48 hours.")
                            .action(Button::new("Rotate key").on_press(move |cx| {
                                cx.update_in_place(actions_clicked, |n| *n += 1)
                            }))
                            .on_close(move |cx| cx.update_in_place(closed_count, |n| *n += 1)),
                    )
                    .child(
                        Alert::success("Backup complete")
                            .kind(AlertKind::Success)
                            .open(controlled_open),
                    ),
            )
        }))?;

    accept(&mut ui, view, 640.0, 420.0)?;

    let warning_alert = find_node_by_role_and_label(&ui, view, Role::Alert, "Token expiring soon")?;
    let success_status = find_node_by_role_and_label(&ui, view, Role::Status, "Backup complete")?;
    assert!(has_semantic_label(
        &ui,
        view,
        "Rotate API keys within 48 hours."
    )?);
    assert!(node_size(&ui, view, warning_alert).height > px(40.0));
    assert!(node_size(&ui, view, success_status).height > px(30.0));

    let action_btn = find_node_by_role_and_label(&ui, view, Role::Button, "Rotate key")?;
    assert!(ui.click(view, action_btn)?);
    accept(&mut ui, view, 640.0, 420.0)?;
    assert_eq!(*ui.context().read(actions_clicked)?, 1);

    let dismiss_btn = find_node_by_role_and_label(&ui, view, Role::Button, "Dismiss alert")?;
    assert!(ui.click(view, dismiss_btn)?);
    accept(&mut ui, view, 640.0, 420.0)?;
    assert_eq!(*ui.context().read(closed_count)?, 1);
    // Uncontrolled close collapses layout height to 0.
    assert_eq!(node_size(&ui, view, warning_alert).height, px(0.0));

    // Controlled open toggles alert height cleanly too.
    ui.context().set(controlled_open, false)?;
    accept(&mut ui, view, 640.0, 420.0)?;
    assert_eq!(node_size(&ui, view, success_status).height, px(0.0));

    ui.context().set(controlled_open, true)?;
    accept(&mut ui, view, 640.0, 420.0)?;
    assert!(node_size(&ui, view, success_status).height > px(30.0));

    Ok(())
}

#[test]
fn empty_state_renders_copy_actions_and_variants() -> Result<()> {
    let mut ui = Ui::new();
    let cleared = ui.context().signal(false);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(640.0)).h(px(360.0)).p(px(16.0)).child(
                EmptyState::new("No deployments match filter")
                    .description("Clear active region filters or trigger a new rollout.")
                    .variant("dashed")
                    .icon(BuiltinIcon::Search)
                    .action(Button::new("Reset filters").on_press(move |cx| cx.set(cleared, true))),
            ),
        )
    }))?;

    accept(&mut ui, view, 640.0, 360.0)?;
    assert!(
        find_node_by_role_and_label(&ui, view, Role::Region, "No deployments match filter").is_ok()
    );
    assert!(has_semantic_label(
        &ui,
        view,
        "Clear active region filters or trigger a new rollout."
    )?);

    let reset_btn = find_node_by_role_and_label(&ui, view, Role::Button, "Reset filters")?;
    assert!(ui.click(view, reset_btn)?);
    accept(&mut ui, view, 640.0, 360.0)?;
    assert!(*ui.context().read(cleared)?);
    Ok(())
}

#[test]
fn skeleton_geometry_loading_swap_and_reduced_motion() -> Result<()> {
    let mut ui = Ui::new();
    let loading = ui.context().signal(true);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
        runtime
            .set_reduced_motion(cx, true)
            .expect("reduced motion");

        provide_theme(
            runtime,
            div()
                .w(px(520.0))
                .h(px(320.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .p(px(16.0))
                .child(
                    Skeleton::text(3)
                        .last_line_width(0.5)
                        .animation(SkeletonAnimation::Shimmer),
                )
                .child(
                    Skeleton::rect(px(240.0), px(40.0))
                        .shape(SkeletonShape::Rect)
                        .loading(loading)
                        .child(Button::new("Loaded Action")),
                ),
        )
    }))?;

    accept(&mut ui, view, 520.0, 320.0)?;

    let placeholders = find_nodes_by_role(&ui, view, Role::ProgressBar)?;
    assert_eq!(placeholders.len(), 2);

    // Text skeleton container holds 3 child lines with the 3rd narrower than the 1st.
    let text_stack_children: Vec<NodeId> = ui.children(view, placeholders[0])?.collect();
    assert_eq!(text_stack_children.len(), 1);
    let line_nodes: Vec<NodeId> = ui.children(view, text_stack_children[0])?.collect();
    assert_eq!(line_nodes.len(), 3);
    assert!(node_size(&ui, view, line_nodes[2]).width < node_size(&ui, view, line_nodes[0]).width);

    // While loading = true, loaded child is excluded from semantic tree and skeleton is visible.
    assert!(find_node_by_role_and_label(&ui, view, Role::Button, "Loaded Action").is_err());
    assert!(node_size(&ui, view, placeholders[1]).height >= px(40.0));

    // Flipping loading = false reveals the child and drops the wrapped skeleton from layout/semantics.
    ui.context().set(loading, false)?;
    accept(&mut ui, view, 520.0, 320.0)?;
    assert_eq!(find_nodes_by_role(&ui, view, Role::ProgressBar)?.len(), 1);
    let loaded_btn = find_node_by_role_and_label(&ui, view, Role::Button, "Loaded Action")?;
    assert!(node_size(&ui, view, loaded_btn).height > px(20.0));
    Ok(())
}

#[test]
fn avatar_initials_status_and_group_overflow() -> Result<()> {
    let mut ui = Ui::new();

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div()
                .w(px(560.0))
                .h(px(260.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .p(px(16.0))
                .child(
                    Avatar::from_name("Ada Lovelace")
                        .shape(AvatarShape::Rounded)
                        .status(AvatarStatus::Online)
                        .size(ControlSize::Lg),
                )
                .child(
                    AvatarGroup::new([
                        Avatar::from_name("Grace Hopper"),
                        Avatar::from_name("Alan Turing"),
                        Avatar::from_name("Margaret Hamilton"),
                        Avatar::from_name("Ken Thompson"),
                        Avatar::from_name("Dennis Ritchie"),
                    ])
                    .max_visible(3),
                ),
        )
    }))?;

    accept(&mut ui, view, 560.0, 260.0)?;

    let ada = find_node_by_role_and_label(&ui, view, Role::Image, "Ada Lovelace")?;
    assert_eq!(node_size(&ui, view, ada).width, px(44.0));
    assert!(has_semantic_label(&ui, view, "AL")?);

    // AvatarGroup caps rendered avatars at max_visible (3) + Ada (1) = 4 images, plus "+2" badge.
    assert!(find_node_by_role_and_label(&ui, view, Role::Group, "5 members").is_ok());
    let all_avatars = find_nodes_by_role(&ui, view, Role::Image)?;
    assert_eq!(all_avatars.len(), 4);
    assert!(has_semantic_label(&ui, view, "+2")?);
    Ok(())
}
