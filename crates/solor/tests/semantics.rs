//! Option A semantic tree resolution, incremental updates, and coordinate-free actions.
use anyhow::Result;
use solor::{
    Checked, Element, LiveRegion, Orientation, Role, SemanticAction, SemanticActionKind,
    SemanticContext, SemanticHandle, SemanticNodeId, SharedString, Signal, Styled, SyntheticNode,
    Ui, ViewFrame, component, div, element,
    layout::{self, LayoutContext, LayoutNode, LayoutOutput, MeasureContext, Metrics, Query, Size},
    platform::{Presentation, UiWindow, ViewRenderer, WindowHandler},
    px,
    raster::RasterScale,
    text,
    text::{TextInputState, TextSelection},
    uniform_list, variable_list,
};
use std::{cell::Cell, rc::Rc};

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
    assert_eq!(updated.id, switch_id.into());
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
    assert_eq!(focus_only.focused, Some(primary.into()));
    assert!(focus_only.updated.is_empty());
    assert!(focus_only.removed.is_empty());

    ui.context().set(show_extra, true)?;
    ui.flush()?;
    let extra = ui.children(view, root)?.nth(1).unwrap();
    let mounted = ui.take_semantic_updates(view)?.unwrap();
    assert!(mounted.updated.iter().any(|n| n.id == extra.into()));
    assert!(mounted.removed.is_empty());

    ui.context().set(show_extra, false)?;
    ui.flush()?;
    let unmounted = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(unmounted.removed, vec![extra.into()]);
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

#[test]
fn active_descendant_overrides_semantic_focus_for_focused_container() -> Result<()> {
    let mut ui = Ui::new();
    let active_first = ui.context().signal(true);
    let active_second = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        div()
            .role(Role::ListBox)
            .focusable()
            .child(
                div().child(
                    div()
                        .role(Role::ListBoxOption)
                        .label("Alpha")
                        .active_descendant(active_first),
                ),
            )
            .child(
                div()
                    .role(Role::ListBoxOption)
                    .label("Beta")
                    .active_descendant(active_second),
            )
    }))?;
    ui.flush()?;
    let listbox = ui.root(view)?;
    let mut list_children = ui.children(view, listbox)?;
    let wrapper = list_children.next().unwrap();
    let beta = list_children.next().unwrap();
    drop(list_children);
    let alpha = ui.children(view, wrapper)?.next().unwrap();

    // Unfocused container ignores descendant `active_descendant`.
    let _ = ui.take_semantic_updates(view)?;
    assert_eq!(ui.semantic_tree(view)?.focused, None);

    // Focusing container activates descendant `alpha`.
    ui.focus(view, listbox)?;
    let update = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(update.focused, Some(alpha.into()));

    // Switching active descendant signal emits a focus-only incremental update.
    ui.context().set(active_first, false)?;
    ui.context().set(active_second, true)?;
    ui.flush()?;
    let update = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(update.focused, Some(beta.into()));
    Ok(())
}

#[test]
fn semantic_relations_strip_hidden_and_inert_targets_and_restore_when_live() -> Result<()> {
    let mut ui = Ui::new();
    let show_label = ui.context().signal(true);
    let inert_panel = ui.context().signal(false);
    let label_handle = SemanticHandle::new();
    let desc_handle = SemanticHandle::new();
    let panel_handle = SemanticHandle::new();

    let view = ui.mount(component(move |_| {
        div()
            .child(
                div()
                    .visible_when(show_label)
                    .track_semantics(label_handle)
                    .child(text("Username")),
            )
            .child(
                div()
                    .role(Role::Button)
                    .label("Profile")
                    .labelled_by(label_handle)
                    .described_by(desc_handle)
                    .controls(panel_handle)
                    .focusable(),
            )
            .child(
                div()
                    .track_semantics(desc_handle)
                    .child(text("Opens profile details")),
            )
            .child(
                div()
                    .inert(inert_panel)
                    .role(Role::TabPanel)
                    .track_semantics(panel_handle),
            )
    }))?;
    ui.flush()?;

    let tree = ui.semantic_tree(view)?;
    let children = &tree.root_node().unwrap().children;
    let label_id = children[0];
    let btn_id = children[1];
    let desc_id = children[2];
    let panel_id = children[3];

    let btn = tree.get(btn_id).unwrap();
    assert_eq!(btn.labelled_by, Some(label_id));
    assert_eq!(btn.described_by, Some(desc_id));
    assert_eq!(btn.controls, Some(panel_id));

    // Hiding label and making panel inert strips those relation references cleanly.
    ui.context().set(show_label, false)?;
    ui.context().set(inert_panel, true)?;
    ui.flush()?;
    let tree = ui.semantic_tree(view)?;
    let btn = tree.get(btn_id).unwrap();
    assert_eq!(btn.labelled_by, None);
    assert_eq!(btn.described_by, Some(desc_id));
    assert_eq!(btn.controls, None);

    // Restoring visibility brings back the relation.
    ui.context().set(show_label, true)?;
    ui.flush()?;
    let tree = ui.semantic_tree(view)?;
    assert_eq!(tree.get(btn_id).unwrap().labelled_by, Some(label_id));
    Ok(())
}

#[test]
fn password_input_redacts_value_and_descendant_text_and_exposes_metadata() -> Result<()> {
    let mut ui = Ui::new();
    let secret = ui.context().signal(TextInputState::new("hunter2"));
    let view = ui.mount(component(move |_| {
        div()
            .child(
                div()
                    .role(Role::Heading)
                    .level(2)
                    .automation_id("section-title")
                    .child(text("Credentials")),
            )
            .child(
                div()
                    .role(Role::PasswordInput)
                    .automation_id("password-field")
                    .label("Password")
                    .placeholder("Enter password")
                    .text_input(secret)
                    .child(text(secret)),
            )
            .child(
                div()
                    .role(Role::Status)
                    .live(LiveRegion::Polite)
                    .orientation(Orientation::Horizontal)
                    .position_in_set(1)
                    .size_of_set(3)
                    .row_index(0)
                    .column_index(1)
                    .row_count(2)
                    .column_count(4)
                    .modal(false)
                    .child(text("Ready")),
            )
    }))?;
    ui.flush()?;

    let tree = ui.semantic_tree(view)?;
    let children = &tree.root_node().unwrap().children;
    let heading = tree.get(children[0]).unwrap();
    assert_eq!(heading.role, Role::Heading);
    assert_eq!(heading.level, Some(2));
    assert_eq!(heading.automation_id.as_deref(), Some("section-title"));

    let pw = tree.get(children[1]).unwrap();
    assert_eq!(pw.role, Role::PasswordInput);
    assert_eq!(pw.label.as_deref(), Some("Password"));
    assert_eq!(pw.placeholder.as_deref(), Some("Enter password"));
    assert_eq!(pw.value, None);
    assert!(pw.redacted);
    assert_eq!(pw.text_selection, None);
    assert_eq!(pw.text_selection_bounds, None);
    assert!(!pw.actions.contains(&SemanticActionKind::SetTextSelection));
    let pw_child = tree.get(pw.children[0]).unwrap();
    assert!(pw_child.redacted);
    assert_eq!(pw_child.label, None);
    assert_eq!(pw_child.value, None);
    assert!(pw_child.children.is_empty());

    let status = tree.get(children[2]).unwrap();
    assert_eq!(status.live, LiveRegion::Polite);
    assert_eq!(status.orientation, Some(Orientation::Horizontal));
    assert_eq!(status.position_in_set, Some(1));
    assert_eq!(status.size_of_set, Some(3));
    assert_eq!(status.row_index, Some(0));
    assert_eq!(status.column_index, Some(1));
    assert_eq!(status.row_count, Some(2));
    assert_eq!(status.column_count, Some(4));
    assert!(!status.modal);
    Ok(())
}

#[test]
fn semantics_toggle_generation_validation_and_scroll_into_view() -> Result<()> {
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let view = ui.mount(component(move |_| {
        div().size(px(100.0)).overflow_y_scroll().child(
            div().h(px(300.0)).justify_end().child(
                div()
                    .role(Role::Button)
                    .label("Bottom action")
                    .h(px(30.0))
                    .focusable()
                    .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
            ),
        )
    }))?;

    // Disabling semantics skips diff work and releases snapshot; re-enabling rebuilds cleanly.
    ui.set_semantics_enabled(view, false)?;
    assert!(!ui.is_semantics_enabled(view)?);
    ui.flush()?;
    assert_eq!(ui.take_semantic_updates(view)?, None);

    ui.set_semantics_enabled(view, true)?;
    assert!(ui.is_semantics_enabled(view)?);
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(100.0),
            height: px(100.0),
        },
    )?;

    let first = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(first.generation, 1);
    let scroll_box = ui.root(view)?;
    let inner = ui.children(view, scroll_box)?.next().unwrap();
    let target = ui.children(view, inner)?.next().unwrap();

    let node = first
        .updated
        .iter()
        .find(|n| n.id == target.into())
        .expect("bottom button in tree");
    assert!(node.actions.contains(&SemanticActionKind::ScrollIntoView));
    // Initially off-screen at y = 270..300 inside 0..100 viewport.
    assert_eq!(node.bounds.unwrap().origin.y, px(270.0));

    // Stale generation is rejected.
    assert!(
        ui.dispatch_semantic_action_for_generation(view, 0, target, SemanticAction::Click)
            .is_err()
    );
    // Unsupported action is rejected.
    assert!(
        ui.dispatch_semantic_action_for_generation(
            view,
            first.generation,
            target,
            SemanticAction::Expand,
        )
        .is_err()
    );

    // ScrollIntoView reveals the target inside the viewport and updates semantic bounds.
    assert!(ui.dispatch_semantic_action_for_generation(
        view,
        first.generation,
        target,
        SemanticAction::ScrollIntoView,
    )?);
    let second = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(second.generation, 2);
    let tree = ui.semantic_tree(view)?;
    assert_eq!(tree.generation, 2);
    let revealed = tree.get(target).unwrap().bounds.unwrap();
    assert_eq!(revealed.origin.y, px(70.0));

    // Valid generation click succeeds.
    assert!(ui.dispatch_semantic_action_for_generation(
        view,
        second.generation,
        target,
        SemanticAction::Click,
    )?);
    assert_eq!(*ui.context().read(clicks)?, 1);
    Ok(())
}

#[test]
fn text_input_exposes_selection_caret_bounds_text_runs_and_handles_set_text_selection() -> Result<()>
{
    let mut ui = Ui::new();
    let input = ui.context().signal(TextInputState::new("café world"));
    let ro_input = ui.context().signal(TextInputState::new("readonly text"));
    let secret = ui.context().signal(TextInputState::new("secret123"));

    let view = ui.mount(component(move |_| {
        div()
            .w(px(300.0))
            .child(
                div()
                    .w(px(240.0))
                    .p(px(6.0))
                    .text_input(input)
                    .child(text(input)),
            )
            .child(
                div()
                    .w(px(240.0))
                    .read_only(true)
                    .text_input(ro_input)
                    .child(text(ro_input)),
            )
            .child(
                div()
                    .w(px(240.0))
                    .role(Role::PasswordInput)
                    .text_input(secret)
                    .child(text(secret)),
            )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(300.0),
            height: px(200.0),
        },
    )?;

    let root = ui.root(view)?;
    let mut children = ui.children(view, root)?;
    let field = children.next().unwrap();
    let ro_field = children.next().unwrap();
    let pw_field = children.next().unwrap();
    drop(children);

    let initial = ui.take_semantic_updates(view)?.unwrap();
    let tree = ui.semantic_tree(view)?;

    let field_node = tree.get(field).unwrap();
    assert_eq!(field_node.role, Role::TextInput);
    assert_eq!(
        field_node.text_selection,
        Some(TextSelection::caret("café world".len()))
    );
    let sel_bounds = field_node
        .text_selection_bounds
        .expect("resolved selection bounds");
    assert!(sel_bounds.anchor.is_some());
    assert_eq!(sel_bounds.anchor, sel_bounds.head);
    assert!(
        field_node
            .actions
            .contains(&SemanticActionKind::SetTextSelection)
    );

    // Verify TextRun synthetic children on the bound `text(input)` leaf.
    assert_eq!(field_node.children.len(), 1);
    let label_id = field_node.children[0];
    let label_node = tree.get(label_id).unwrap();
    assert!(!label_node.children.is_empty());
    let run_node = tree.get(label_node.children[0]).unwrap();
    assert_eq!(run_node.role, Role::TextRun);
    let run_value = run_node.value.as_deref().expect("TextRun line text");
    assert_eq!(run_value, "café world");
    let run = run_node.text_run.as_ref().expect("TextRun metrics");
    assert_eq!(run.character_lengths.len(), run.character_positions.len());
    assert_eq!(run.character_lengths.len(), run.character_widths.len());
    assert_eq!(
        run.character_lengths.iter().sum::<u32>() as usize,
        run_value.len()
    );
    assert_eq!(
        run.word_lengths.iter().sum::<u32>() as usize,
        run.character_lengths.len()
    );
    assert!(run_node.bounds.is_some());

    // Dispatch SetTextSelection across multi-byte character ('é' ends at byte 5).
    let target_sel = TextSelection { anchor: 0, head: 5 };
    assert!(ui.dispatch_semantic_action_for_generation(
        view,
        initial.generation,
        field,
        SemanticAction::SetTextSelection(target_sel),
    )?);
    ui.flush()?;
    assert_eq!(ui.context().read(input)?.selection(), target_sel);

    let updated = ui.take_semantic_updates(view)?.unwrap();
    let updated_field = updated
        .updated
        .iter()
        .find(|n| n.id == field.into())
        .expect("field updated with new selection");
    assert_eq!(updated_field.text_selection, Some(target_sel));
    let updated_bounds = updated_field.text_selection_bounds.unwrap();
    assert!(updated_bounds.anchor.is_some());
    assert!(updated_bounds.head.is_some());
    assert_ne!(updated_bounds.anchor, updated_bounds.head);

    // Invalid non-UTF-8 boundary selection returns Err (byte 4 is inside 'é').
    assert!(
        ui.dispatch_semantic_action_for_generation(
            view,
            updated.generation,
            field,
            SemanticAction::SetTextSelection(TextSelection::caret(4)),
        )
        .is_err()
    );

    // Read-only input allows SetTextSelection but rejects SetValue.
    let ro_node = tree.get(ro_field).unwrap();
    assert!(ro_node.read_only);
    assert!(!ro_node.actions.contains(&SemanticActionKind::SetValue));
    assert!(
        ro_node
            .actions
            .contains(&SemanticActionKind::SetTextSelection)
    );
    assert!(
        ui.dispatch_semantic_action_for_generation(
            view,
            updated.generation,
            ro_field,
            SemanticAction::SetValue(SharedString::from_static("blocked")),
        )
        .is_err()
    );
    assert!(ui.dispatch_semantic_action_for_generation(
        view,
        updated.generation,
        ro_field,
        SemanticAction::SetTextSelection(TextSelection { anchor: 0, head: 8 }),
    )?);
    ui.flush()?;

    // PasswordInput redacts selection, caret bounds, and TextRun synthetic children.
    let pw_node = tree.get(pw_field).unwrap();
    assert!(pw_node.redacted);
    assert_eq!(pw_node.text_selection, None);
    assert_eq!(pw_node.text_selection_bounds, None);
    let pw_label = tree.get(pw_node.children[0]).unwrap();
    assert!(pw_label.children.is_empty());
    Ok(())
}

#[test]
fn virtual_lists_expose_set_metadata_and_support_scroll_into_view() -> Result<()> {
    let mut ui = Ui::new();
    let uniform_scroll = solor::ListScrollHandle::new();
    let uniform_handle = uniform_scroll.clone();
    let view = ui.mount(component(move |_| {
        div()
            .size(px(200.0))
            .child(
                uniform_list(10_usize, px(25.0), |index| {
                    div().h(px(25.0)).child(text(format!("Row {index}")))
                })
                .role(Role::ListBox)
                .label("Uniform items")
                .scroll_handle(&uniform_handle)
                .h(px(50.0))
                .w(px(200.0)),
            )
            .child(
                variable_list(8_usize, px(20.0), |index| {
                    let h = if index % 2 == 0 { px(20.0) } else { px(30.0) };
                    div().h(h).child(text(format!("Variable {index}")))
                })
                .label("Variable items")
                .h(px(50.0))
                .w(px(200.0)),
            )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(120.0),
        },
    )?;
    ui.flush()?;

    let first = ui.take_semantic_updates(view)?.unwrap();
    let tree = ui.semantic_tree(view)?;
    let root_children = &tree.root_node().unwrap().children;
    assert_eq!(root_children.len(), 2);

    // Uniform list defaults + ListBoxOption rows.
    let uniform_node = tree.get(root_children[0]).unwrap();
    assert_eq!(uniform_node.role, Role::ListBox);
    assert_eq!(uniform_node.label.as_deref(), Some("Uniform items"));
    assert_eq!(uniform_node.orientation, Some(Orientation::Vertical));
    assert_eq!(uniform_node.size_of_set, Some(10));
    assert_eq!(uniform_node.children.len(), 3); // rows 0, 1 visible + row 2 buffer
    for (i, &child_id) in uniform_node.children.iter().enumerate() {
        let row = tree.get(child_id).unwrap();
        assert_eq!(row.role, Role::ListBoxOption);
        assert_eq!(row.position_in_set, Some(i + 1));
        assert_eq!(row.size_of_set, Some(10));
    }

    // Variable list defaults to Role::List and Role::ListItem rows.
    let var_node = tree.get(root_children[1]).unwrap();
    assert_eq!(var_node.role, Role::List);
    assert_eq!(var_node.label.as_deref(), Some("Variable items"));
    assert_eq!(var_node.orientation, Some(Orientation::Vertical));
    assert_eq!(var_node.size_of_set, Some(8));
    let var_row_0 = tree.get(var_node.children[0]).unwrap();
    assert_eq!(var_row_0.role, Role::ListItem);
    assert_eq!(var_row_0.position_in_set, Some(1));
    assert_eq!(var_row_0.size_of_set, Some(8));

    // Off-screen buffered row 2 advertises ScrollIntoView and scrolls into the viewport.
    let buffered_row_2_id = uniform_node.children[2];
    let buffered_row_2 = tree.get(buffered_row_2_id).unwrap();
    assert!(
        buffered_row_2
            .actions
            .contains(&SemanticActionKind::ScrollIntoView)
    );
    assert_eq!(buffered_row_2.bounds.unwrap().origin.y, px(50.0));

    assert!(ui.dispatch_semantic_action_for_generation(
        view,
        first.generation,
        buffered_row_2_id,
        SemanticAction::ScrollIntoView,
    )?);
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(120.0),
        },
    )?;

    let scrolled_update = ui
        .take_semantic_updates(view)?
        .expect("scrolling uniform list updates semantics");
    assert!(scrolled_update.generation > first.generation);
    let tree = ui.semantic_tree(view)?;
    let revealed_row_2 = tree.get(buffered_row_2_id).unwrap();
    assert_eq!(revealed_row_2.position_in_set, Some(3));
    assert_eq!(revealed_row_2.bounds.unwrap().origin.y, px(25.0));

    // Programmatic scroll further down updates mounted positions.
    uniform_scroll.scroll_to(7, solor::ScrollAlignment::Top);
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(120.0),
        },
    )?;
    let jump_update = ui.take_semantic_updates(view)?.expect("scroll jump diff");
    assert!(!jump_update.removed.is_empty());
    let tree = ui.semantic_tree(view)?;
    let list_children = &tree.get(root_children[0]).unwrap().children;
    let positions: Vec<_> = list_children
        .iter()
        .map(|&id| tree.get(id).unwrap().position_in_set.unwrap())
        .collect();
    assert!(positions.contains(&8));
    Ok(())
}

struct VirtualChipDeck {
    items: Signal<Vec<(u64, &'static str, bool)>>,
}

impl LayoutNode for VirtualChipDeck {
    fn measure(
        &mut self,
        _cx: &mut MeasureContext<'_, '_>,
        query: Query,
    ) -> layout::Result<Metrics> {
        Ok(Metrics {
            size: Size {
                width: query.resolve(px(160.0)),
                height: px(40.0),
            },
            baseline: None,
        })
    }

    fn layout(
        &mut self,
        _cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> layout::Result<LayoutOutput> {
        Ok(LayoutOutput {
            content: assigned,
            baseline: None,
        })
    }
}

impl Element for VirtualChipDeck {
    fn has_semantics(&self) -> bool {
        true
    }

    fn semantic_sources(&self, sources: &mut Vec<solor::state::SignalId>) {
        sources.push(self.items.id());
    }

    fn semantics(&self, cx: &mut SemanticContext<'_>) -> Result<()> {
        let items = cx.read(self.items)?.clone();
        let count = items.len();
        let origin = cx.content_origin();
        for (idx, (key, label, active)) in items.into_iter().enumerate() {
            cx.push_child(
                SyntheticNode::new(key, Role::Tab)
                    .label(label)
                    .position_in_set(idx + 1)
                    .size_of_set(count)
                    .selected(active)
                    .active_descendant(active)
                    .bounds(solor::platform::SurfaceRect::new(
                        origin.x + px((idx * 50) as f32),
                        origin.y,
                        px(45.0),
                        px(24.0),
                    ))
                    .actions([SemanticActionKind::Click]),
            );
        }
        Ok(())
    }
}

#[test]
fn custom_element_synthetic_children_support_reactive_updates_focus_and_actions() -> Result<()> {
    let mut ui = Ui::new();
    let chips = ui
        .context()
        .signal(vec![(10_u64, "Overview", true), (20_u64, "Details", false)]);
    let clicked = ui.context().signal(Vec::<u64>::new());

    let view = ui.mount(component(move |_| {
        element(VirtualChipDeck { items: chips })
            .role(Role::TabList)
            .label("Sections")
            .focusable()
            .on_synthetic_semantic_action(move |key, action, cx| match action {
                SemanticAction::Click => {
                    cx.update(clicked, |log| log.push(key))?;
                    cx.update(chips, |list| {
                        for item in list {
                            item.2 = item.0 == key;
                        }
                    })?;
                    Ok(true)
                }
                _ => Ok(false),
            })
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(80.0),
        },
    )?;

    let deck_id = ui.root(view)?;
    let chip_10 = SemanticNodeId::synthetic(deck_id, 10);
    let chip_20 = SemanticNodeId::synthetic(deck_id, 20);

    let first = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(first.focused, None);

    let tree = ui.semantic_tree(view)?;
    let deck_node = tree.get(deck_id).unwrap();
    assert_eq!(deck_node.children, vec![chip_10, chip_20]);
    assert_eq!(
        tree.get(chip_10).unwrap().label.as_deref(),
        Some("Overview")
    );
    assert_eq!(tree.get(chip_20).unwrap().position_in_set, Some(2));

    // Focusing the owner promotes the active synthetic child to `tree.focused`.
    ui.focus(view, deck_id)?;
    let focus_update = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(focus_update.focused, Some(chip_10));

    // Generation-checked dispatch routes to the owner's synthetic action handler with key 20.
    assert!(ui.dispatch_semantic_action_for_generation(
        view,
        focus_update.generation,
        chip_20,
        SemanticAction::Click,
    )?);
    ui.flush()?;
    assert_eq!(*ui.context().read(clicked)?, vec![20]);

    let after_click = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(after_click.focused, Some(chip_20));

    // Removing a synthetic item emits `removed` for `SemanticNodeId::synthetic(deck_id, 10)`.
    ui.context().update(chips, |list| {
        list.retain(|item| item.0 != 10);
    })?;
    ui.flush()?;
    let after_remove = ui.take_semantic_updates(view)?.unwrap();
    assert_eq!(after_remove.removed, vec![chip_10]);
    assert_eq!(after_remove.focused, Some(chip_20));
    Ok(())
}

struct NullTarget;

impl Presentation for NullTarget {
    type Frame<'a> = ();
}

struct NullRenderer;

impl ViewRenderer for NullRenderer {
    type Target = NullTarget;

    fn render(
        &mut self,
        _frame: ViewFrame,
        _size: Size,
        _scale: RasterScale,
        _reset: bool,
    ) -> Result<()> {
        Ok(())
    }
}

#[test]
fn ui_window_starts_with_semantics_disabled_and_activates_lazily() -> Result<()> {
    let mut ui = Ui::new();
    let label = ui.context().signal(SharedString::from_static("Idle"));
    let clicks = Rc::new(Cell::new(0_usize));
    let click_counter = Rc::clone(&clicks);
    let mut window =
        UiWindow::with_renderer(
            ui,
            component(move |_| {
                div().size(px(120.0)).child(
                    div()
                        .role(Role::Button)
                        .label(label)
                        .focusable()
                        .on_click(move |cx| {
                            click_counter.set(click_counter.get() + 1);
                            cx.set(label, SharedString::from_static("Clicked"))
                        }),
                )
            }),
            NullRenderer,
        )?;

    let size = Size {
        width: px(120.0),
        height: px(80.0),
    };
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;

    // Semantics start disabled on `UiWindow` until requested by an accessibility host.
    assert_eq!(window.take_semantic_updates()?, None);

    // Lazily activating via `semantic_tree()` builds a generation 1 baseline snapshot.
    let tree = window
        .semantic_tree()?
        .expect("baseline semantic tree once activated");
    assert_eq!(tree.generation, 1);
    let root_node = tree.root_node().expect("root node");
    assert_eq!(root_node.children.len(), 1);
    let button_id = root_node.children[0];
    let button = tree.get(button_id).expect("button node");
    assert_eq!(button.role, Role::Button);
    assert_eq!(button.label.as_deref(), Some("Idle"));
    assert!(button.bounds.is_some());

    // Immediately requesting updates emits no redundant full-tree resend.
    assert_eq!(window.take_semantic_updates()?, None);

    // Dispatching an action via `WindowHandler` mutates state and yields an incremental diff.
    assert!(window.dispatch_semantic_action(button_id, SemanticAction::Click)?);
    assert_eq!(clicks.get(), 1);
    let diff = window
        .take_semantic_updates()?
        .expect("incremental update after click");
    assert_eq!(diff.generation, 2);
    assert!(diff.removed.is_empty());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].id, button_id);
    assert_eq!(diff.updated[0].label.as_deref(), Some("Clicked"));

    // Disabling semantics stops diff tracking cleanly.
    window.set_semantics_enabled(false)?;
    assert!(window.dispatch_semantic_action(button_id, SemanticAction::Click)?);
    assert_eq!(clicks.get(), 2);
    assert_eq!(window.take_semantic_updates()?, None);
    Ok(())
}
