//! Option A semantic tree resolution, incremental updates, and coordinate-free actions.
use anyhow::Result;
use solor::{
    Checked, Role, SemanticAction, SemanticActionKind, SharedString, Styled, Ui, component, div,
    layout::Size, px, text, text::TextInputState,
};

#[test]
fn option_a_collapses_layout_divs_and_respects_merge_and_exclude() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div()
            .size(px(200.0))
            // Pure layout wrappers should not appear in the semantic tree.
            .child(
                div().child(
                    div().child(
                        div()
                            .role(Role::Button)
                            .merge_semantics()
                            .on_click(|_| Ok(()))
                            .child(div().child(text("Save")))
                            .child(div().exclude_semantics().child(text(" decorative")))
                            .child(text("Changes")),
                    ),
                ),
            )
            .child(div().exclude_semantics().child(text("Hidden from a11y")))
            .child(div().overflow_scroll().child(text("Scrollable line")))
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(200.0),
        },
    )?;

    let tree = ui.semantic_tree(view)?;
    let root_node = tree.root_node().expect("root semantic node");
    assert_eq!(root_node.role, Role::Window);
    assert_eq!(root_node.children.len(), 2);

    let button = tree.get(root_node.children[0]).expect("merged button");
    assert_eq!(button.role, Role::Button);
    assert_eq!(button.label.as_deref(), Some("Save Changes"));
    assert!(button.children.is_empty());
    assert!(button.bounds.is_some());
    assert!(button.actions.contains(&SemanticActionKind::Click));

    let scroll_view = tree.get(root_node.children[1]).expect("scroll view");
    assert_eq!(scroll_view.role, Role::ScrollView);
    assert_eq!(scroll_view.children.len(), 1);
    let line = tree.get(scroll_view.children[0]).expect("label child");
    assert_eq!(line.role, Role::Label);
    assert_eq!(line.label.as_deref(), Some("Scrollable line"));
    Ok(())
}

#[test]
fn disabled_stays_in_tree_while_inert_is_pruned() -> Result<()> {
    let mut ui = Ui::new();
    let disabled = ui.context().signal(true);
    let inert = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .child(
                div()
                    .role(Role::Button)
                    .label("Submit")
                    .disabled(disabled)
                    .focusable()
                    .on_click(|_| Ok(())),
            )
            .child(
                div().inert(inert).child(
                    div()
                        .role(Role::Button)
                        .label("Background")
                        .on_click(|_| Ok(())),
                ),
            )
    }))?;
    ui.flush()?;

    let tree = ui.semantic_tree(view)?;
    let root_node = tree.root_node().unwrap();
    assert_eq!(root_node.children.len(), 2);
    let submit = tree.get(root_node.children[0]).unwrap();
    assert!(submit.disabled);
    assert!(!submit.focusable);
    assert!(submit.actions.is_empty());

    // Making the second branch inert removes it from the semantic tree.
    ui.context().set(inert, true)?;
    ui.flush()?;
    let tree = ui.semantic_tree(view)?;
    assert_eq!(tree.root_node().unwrap().children.len(), 1);
    assert_eq!(
        tree.get(tree.root_node().unwrap().children[0])
            .unwrap()
            .label
            .as_deref(),
        Some("Submit")
    );
    Ok(())
}

#[test]
fn signal_updates_produce_incremental_semantic_diffs_without_layout_or_repaint() -> Result<()> {
    let mut ui = Ui::new();
    let label = ui
        .context()
        .signal(SharedString::from_static("Notifications"));
    let checked = ui.context().signal(false);
    let disabled = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .size(px(120.0))
            .child(
                div()
                    .role(Role::Switch)
                    .label(label)
                    .checked(checked)
                    .disabled(disabled)
                    .focusable(),
            )
            .child(text("Static sibling"))
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(120.0),
            height: px(60.0),
        },
    )?;

    // Prime initial snapshot and clear any initial paint requests.
    let initial = ui
        .take_semantic_updates(view)?
        .expect("initial semantic update");
    assert_eq!(initial.updated.len(), 3);
    assert!(initial.removed.is_empty());
    let switch_id = ui.children(view, ui.root(view)?)?.next().unwrap();

    let mut dirty_paint = Vec::new();
    ui.collect_repaints(view, &mut dirty_paint)?;
    for node in dirty_paint {
        let mut cmds = Vec::new();
        ui.paint(view, node, &mut cmds)?;
    }

    // No changes -> None.
    assert_eq!(ui.take_semantic_updates(view)?, None);

    // Mutate only semantic signals: no layout, no repaints, single node updated.
    ui.context().set(checked, true)?;
    ui.context()
        .set(label, SharedString::from_static("Alerts"))?;
    ui.context().set(disabled, true)?;
    ui.flush()?;

    assert_eq!(
        ui.layout(
            view,
            Size {
                width: px(120.0),
                height: px(60.0),
            },
        )?,
        0
    );
    let mut repaints = Vec::new();
    ui.collect_repaints(view, &mut repaints)?;
    assert!(repaints.is_empty());

    let diff = ui
        .take_semantic_updates(view)?
        .expect("incremental semantic diff");
    assert!(diff.removed.is_empty());
    assert_eq!(diff.updated.len(), 1);
    let updated = &diff.updated[0];
    assert_eq!(updated.id, switch_id);
    assert_eq!(updated.label.as_deref(), Some("Alerts"));
    assert_eq!(updated.checked, Some(Checked::Checked));
    assert!(updated.disabled);

    assert_eq!(ui.take_semantic_updates(view)?, None);
    Ok(())
}

#[test]
fn structural_and_focus_changes_emit_expected_semantic_updates() -> Result<()> {
    let mut ui = Ui::new();
    let show_extra = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .child(div().role(Role::Button).label("Primary").focusable())
            .child_when(show_extra, || {
                div().role(Role::Button).label("Extra").focusable()
            })
    }))?;
    ui.flush()?;
    let root = ui.root(view)?;
    let primary = ui.children(view, root)?.next().unwrap();

    let first = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(first.focused, None);
    assert_eq!(first.updated.len(), 2);

    ui.focus(view, primary)?;
    let focus_only = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(focus_only.focused, Some(primary));
    assert!(focus_only.updated.is_empty());
    assert!(focus_only.removed.is_empty());

    ui.context().set(show_extra, true)?;
    ui.flush()?;
    let extra = ui.children(view, root)?.nth(1).unwrap();
    let mounted = ui.take_semantic_updates(view)?.unwrap();
    assert!(mounted.updated.iter().any(|n| n.id == extra));
    assert!(mounted.removed.is_empty());

    ui.context().set(show_extra, false)?;
    ui.flush()?;
    let unmounted = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(unmounted.removed, vec![extra]);
    Ok(())
}

#[test]
fn dispatch_semantic_action_handles_clicks_sliders_focus_and_text_input() -> Result<()> {
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let volume = ui.context().signal(50.0_f64);
    let disabled = ui.context().signal(false);
    let input = ui.context().signal(TextInputState::new("hello"));

    let view = ui.mount(component(|_| {
        div()
            .child(
                div()
                    .role(Role::Button)
                    .label("Play")
                    .disabled(disabled)
                    .focusable()
                    .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
            )
            .child(
                div()
                    .role(Role::Slider)
                    .label("Volume")
                    .numeric_value(volume)
                    .value_range(0.0, 100.0)
                    .value_step(5.0)
                    .semantic_actions([
                        SemanticActionKind::Increment,
                        SemanticActionKind::Decrement,
                        SemanticActionKind::SetNumericValue,
                    ])
                    .on_semantic_action(move |action, cx| match action {
                        SemanticAction::Increment => {
                            cx.update(volume, |v| *v = (*v + 5.0).min(100.0))?;
                            Ok(true)
                        }
                        SemanticAction::Decrement => {
                            cx.update(volume, |v| *v = (*v - 5.0).max(0.0))?;
                            Ok(true)
                        }
                        SemanticAction::SetNumericValue(val) => {
                            cx.set(volume, val.clamp(0.0, 100.0))?;
                            Ok(true)
                        }
                        _ => Ok(false),
                    }),
            )
            .child(div().text_input(input).child(text(input)))
    }))?;
    ui.flush()?;
    let root = ui.root(view)?;
    let mut children = ui.children(view, root)?;
    let button = children.next().unwrap();
    let slider = children.next().unwrap();
    let field = children.next().unwrap();
    drop(children);

    // Click and Focus/Blur fallback.
    assert!(ui.dispatch_semantic_action(view, button, SemanticAction::Click)?);
    assert_eq!(*ui.context().read(clicks)?, 1);
    assert!(ui.dispatch_semantic_action(view, button, SemanticAction::Focus)?);
    assert_eq!(ui.focused(view)?, Some(button));
    assert!(ui.dispatch_semantic_action(view, button, SemanticAction::Blur)?);
    assert_eq!(ui.focused(view)?, None);

    // Custom slider actions + incremental semantic reflection.
    let _ = ui.take_semantic_updates(view)?;
    assert!(ui.dispatch_semantic_action(view, slider, SemanticAction::Increment)?);
    assert!(ui.dispatch_semantic_action(view, slider, SemanticAction::SetNumericValue(80.0))?);
    assert!(!ui.dispatch_semantic_action(view, slider, SemanticAction::Expand)?);
    ui.flush()?;
    let diff = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].numeric_value, Some(80.0));

    // TextInput SetValue action.
    assert!(ui.dispatch_semantic_action(
        view,
        field,
        SemanticAction::SetValue(SharedString::from_static("world")),
    )?);
    ui.flush()?;
    assert_eq!(ui.context().read(input)?.text(), "world");
    let tree = ui.semantic_tree(view)?;
    assert_eq!(tree.get(field).unwrap().role, Role::TextInput);
    assert_eq!(tree.get(field).unwrap().value.as_deref(), Some("world"));

    // Disabled button rejects semantic actions.
    ui.context().set(disabled, true)?;
    ui.flush()?;
    assert!(!ui.dispatch_semantic_action(view, button, SemanticAction::Click)?);
    assert!(!ui.dispatch_semantic_action(view, button, SemanticAction::Focus)?);
    assert_eq!(*ui.context().read(clicks)?, 1);
    Ok(())
}
