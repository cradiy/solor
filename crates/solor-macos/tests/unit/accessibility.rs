use super::*;
use anyhow::Result;
use solor::{
    Checked, LiveRegion, Orientation, Role, SemanticAction, SemanticActionKind, SharedString,
    Styled, Ui, ViewFrame, component, div,
    layout::{Origin, Size},
    platform::{Presentation, UiWindow, ViewRenderer, WindowEvent, WindowHandler},
    px,
    raster::{DeviceSize, RasterFrame, RasterScale, Rgba8},
    text,
    text::{TextInputState, TextSelection},
};

struct NullRenderer;

impl ViewRenderer for NullRenderer {
    type Target = Rgba8;

    fn render(
        &mut self,
        _frame: ViewFrame,
        _size: Size,
        _scale: RasterScale,
        _reset: bool,
    ) -> Result<<Rgba8 as Presentation>::Frame<'_>> {
        Ok(RasterFrame {
            size: DeviceSize {
                width: 1,
                height: 1,
            },
            rgba: &[0, 0, 0, 0],
            damage: Default::default(),
            request_callback: false,
        })
    }
}

#[test]
fn ns_role_and_subrole_maps_controls_accurately() {
    #[allow(unsafe_code)]
    // SAFETY: Static AppKit role and subrole constants.
    unsafe {
        assert_eq!(
            ns_role_and_subrole(Role::Button),
            (NSAccessibilityButtonRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::CheckBox),
            (NSAccessibilityCheckBoxRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::Switch),
            (
                NSAccessibilityCheckBoxRole,
                Some(NSAccessibilitySwitchSubrole)
            )
        );
        assert_eq!(
            ns_role_and_subrole(Role::Radio),
            (NSAccessibilityRadioButtonRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::TextInput),
            (NSAccessibilityTextFieldRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::TextArea),
            (NSAccessibilityTextAreaRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::PasswordInput),
            (
                NSAccessibilityTextFieldRole,
                Some(NSAccessibilitySecureTextFieldSubrole),
            )
        );
        assert_eq!(
            ns_role_and_subrole(Role::Slider),
            (NSAccessibilitySliderRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::SpinButton),
            (NSAccessibilityIncrementorRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::ProgressBar),
            (NSAccessibilityProgressIndicatorRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::TabList),
            (NSAccessibilityTabGroupRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::Tab),
            (
                NSAccessibilityRadioButtonRole,
                Some(NSAccessibilityTabButtonSubrole),
            )
        );
        assert_eq!(
            ns_role_and_subrole(Role::Tree),
            (NSAccessibilityOutlineRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::TreeItem),
            (
                NSAccessibilityRowRole,
                Some(NSAccessibilityOutlineRowSubrole),
            )
        );
        assert_eq!(
            ns_role_and_subrole(Role::Dialog),
            (NSAccessibilityGroupRole, Some(NSAccessibilityDialogSubrole))
        );
        assert_eq!(
            ns_role_and_subrole(Role::Menu),
            (NSAccessibilityMenuRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::MenuItem),
            (NSAccessibilityMenuItemRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::ComboBox),
            (NSAccessibilityComboBoxRole, None)
        );
        let (heading, subrole) = ns_role_and_subrole(Role::Heading);
        assert_eq!(heading.to_string(), "AXHeading");
        assert!(subrole.is_none());
        assert_eq!(
            ns_role_and_subrole(Role::Label),
            (NSAccessibilityStaticTextRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::Image),
            (NSAccessibilityImageRole, None)
        );
        assert_eq!(
            ns_role_and_subrole(Role::ScrollView),
            (NSAccessibilityScrollAreaRole, None)
        );
    }
}

#[test]
fn utf8_and_utf16_selection_round_trip_handles_multibyte_and_emoji() {
    // "a" (1B, 1u16), "中" (3B, 1u16), "😀" (4B, 2u16), "z" (1B, 1u16)
    let text = "a中😀z";
    let sel_emoji = TextSelection { anchor: 4, head: 8 };
    let ns_range = utf8_selection_to_utf16_range(text, sel_emoji);
    assert_eq!(ns_range, NSRange::new(2, 2));
    assert_eq!(utf16_range_to_utf8_selection(text, ns_range), sel_emoji);

    // Reversed anchor/head normalizes cleanly.
    let reversed = TextSelection { anchor: 8, head: 1 };
    let ns_rev = utf8_selection_to_utf16_range(text, reversed);
    assert_eq!(ns_rev, NSRange::new(1, 3));
    assert_eq!(
        utf16_range_to_utf8_selection(text, ns_rev),
        TextSelection { anchor: 1, head: 8 }
    );

    assert_eq!(
        utf16_range_to_utf8_selection(text, NSRange::new(NSNotFound as usize, 0)),
        TextSelection::caret(text.len())
    );
}

#[test]
fn accessibility_state_tracks_real_ui_tree_updates_redaction_and_hit_testing() -> Result<()> {
    let mut ui = Ui::new();
    let count = ui.context().signal(0_i32);
    let count_text = ui.context().signal(SharedString::from("Count: 0"));
    let volume = ui.context().signal(25.0_f64);
    let secret = ui.context().signal(TextInputState::new("top-secret"));
    let live_status = ui.context().signal(SharedString::from("Idle"));

    let mut window = UiWindow::with_renderer(
        ui,
        component(move |_| {
            div()
                .size(px(400.0))
                .flex_col()
                .child(
                    div()
                        .w(px(200.0))
                        .h(px(44.0))
                        .role(Role::Button)
                        .automation_id("inc.btn")
                        .focusable()
                        .child(text(count_text))
                        .on_click(move |cx| {
                            let next = *cx.read(count)? + 1;
                            cx.set(count, next)?;
                            cx.set(count_text, SharedString::from(format!("Count: {next}")))?;
                            cx.set(live_status, SharedString::from(format!("Updated {next}")))?;
                            Ok(())
                        }),
                )
                .child(
                    div()
                        .w(px(200.0))
                        .h(px(32.0))
                        .role(Role::Slider)
                        .automation_id("vol.slider")
                        .numeric_value(volume)
                        .value_range(0.0, 100.0)
                        .orientation(Orientation::Horizontal)
                        .semantic_actions([
                            SemanticActionKind::Increment,
                            SemanticActionKind::Decrement,
                            SemanticActionKind::SetNumericValue,
                        ])
                        .on_semantic_action(move |action, cx| match action {
                            SemanticAction::Increment => {
                                let next = (*cx.read(volume)? + 5.0).min(100.0);
                                cx.set(volume, next)?;
                                Ok(true)
                            }
                            SemanticAction::SetNumericValue(v) => {
                                cx.set(volume, *v)?;
                                Ok(true)
                            }
                            _ => Ok(false),
                        }),
                )
                .child(
                    div()
                        .w(px(200.0))
                        .h(px(36.0))
                        .password_text_input(secret)
                        .automation_id("pw.input"),
                )
                .child(
                    div()
                        .w(px(200.0))
                        .h(px(28.0))
                        .role(Role::Status)
                        .live(LiveRegion::Polite)
                        .label(live_status)
                        .automation_id("status.live"),
                )
        }),
        NullRenderer,
    )?;

    window.set_semantics_enabled(true)?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    let _ = window.frame(
        Size {
            width: px(400.0),
            height: px(400.0),
        },
        RasterScale::ONE,
    )?;
    window.frame_submitted()?;

    let tree = window.semantic_tree()?.expect("initial semantic tree");
    let mut state = MacAccessibilityState::default();
    let initial_diff = state.apply_initial(tree);
    assert!(!initial_diff.added.is_empty());
    assert!(
        initial_diff
            .announcements
            .contains(&("Idle".to_owned(), LiveRegion::Polite))
    );

    let root_children = state.root_children();
    assert_eq!(root_children.len(), 4);
    for child in &root_children {
        assert_eq!(state.parent_of(*child), None);
    }

    let btn_id = root_children[0];
    let slider_id = root_children[1];
    let pw_id = root_children[2];

    let btn = state.node(btn_id).unwrap();
    assert_eq!(btn.automation_id.as_deref(), Some("inc.btn"));
    assert_eq!(state.effective_label(btn_id), Some("Count: 0"));
    assert!(state.visible_children(btn_id).is_empty());
    assert_eq!(press_action_for_node(btn), Some(SemanticAction::Click));
    assert!(selector_allowed_for_node(btn, "accessibilityPerformPress"));
    assert!(selector_allowed_for_node(btn, "setAccessibilityFocused:"));
    assert!(!selector_allowed_for_node(
        btn,
        "accessibilityPerformIncrement"
    ));

    let slider = state.node(slider_id).unwrap();
    assert!(selector_allowed_for_node(
        slider,
        "accessibilityPerformIncrement"
    ));
    assert!(selector_allowed_for_node(slider, "accessibilityMinValue"));
    assert!(selector_allowed_for_node(slider, "setAccessibilityValue:"));

    let pw = state.node(pw_id).unwrap();
    assert_eq!(pw.role, Role::PasswordInput);
    assert!(is_redacted(pw));
    assert_eq!(pw.value, None);
    assert_eq!(live_region_text(pw), None);
    assert!(!selector_allowed_for_node(
        pw,
        "accessibilityNumberOfCharacters"
    ));
    assert!(!selector_allowed_for_node(
        pw,
        "accessibilitySelectedTextRange"
    ));
    assert!(!selector_allowed_for_node(
        pw,
        "setAccessibilitySelectedTextRange:"
    ));

    // Hit-testing finds the button at (50, 20) and returns None outside child bounds.
    assert_eq!(
        state.hit_test(Origin {
            x: px(50.0),
            y: px(20.0),
        }),
        Some(btn_id)
    );
    assert_eq!(
        state.hit_test(Origin {
            x: px(350.0),
            y: px(350.0),
        }),
        None
    );

    // Triggering click and focus generates targeted diff notifications.
    assert!(window.dispatch_semantic_action(btn_id, SemanticAction::Click)?);
    assert!(window.dispatch_semantic_action(btn_id, SemanticAction::Focus)?);
    assert!(window.dispatch_semantic_action(slider_id, SemanticAction::Increment)?);

    let _ = window.frame(
        Size {
            width: px(400.0),
            height: px(400.0),
        },
        RasterScale::ONE,
    )?;
    window.frame_submitted()?;

    let update = window.take_semantic_updates()?.expect("semantic diff");
    let diff = state.apply_update(update);
    assert_eq!(state.effective_label(btn_id), Some("Count: 1"));
    assert!(diff.title_changed.contains(&btn_id));
    assert!(diff.value_changed.contains(&slider_id));
    assert_eq!(diff.focus_changed, Some(Some(btn_id)));
    assert!(
        diff.announcements
            .contains(&("Updated 1".to_owned(), LiveRegion::Polite))
    );
    assert_eq!(state.node(slider_id).unwrap().numeric_value, Some(30.0));

    let cleared = state.clear();
    assert!(!cleared.is_empty());
    assert!(state.root_children().is_empty());
    Ok(())
}

#[test]
fn selector_gating_respects_disabled_read_only_and_expand_actions() -> Result<()> {
    let mut window = UiWindow::with_renderer(ui_empty(), component(|_| div()), NullRenderer)?;
    window.set_semantics_enabled(true)?;
    let _ = window.frame(
        Size {
            width: px(10.0),
            height: px(10.0),
        },
        RasterScale::ONE,
    )?;
    let tree = window.semantic_tree()?.expect("semantic tree");
    let mut node = tree.get(tree.root).expect("root node").clone();
    node.role = Role::Button;
    node.expanded = Some(false);
    node.disabled = false;
    node.read_only = true;
    node.focusable = true;
    node.actions = vec![
        SemanticActionKind::Expand,
        SemanticActionKind::Collapse,
        SemanticActionKind::SetValue,
    ];

    assert_eq!(press_action_for_node(&node), Some(SemanticAction::Expand));
    assert!(selector_allowed_for_node(
        &node,
        "accessibilityPerformPress"
    ));
    assert!(selector_allowed_for_node(&node, "isAccessibilityExpanded"));
    assert!(!selector_allowed_for_node(&node, "setAccessibilityValue:"));

    node.expanded = Some(true);
    assert_eq!(press_action_for_node(&node), Some(SemanticAction::Collapse));

    node.disabled = true;
    assert_eq!(press_action_for_node(&node), None);
    assert!(!selector_allowed_for_node(
        &node,
        "accessibilityPerformPress"
    ));
    assert!(!selector_allowed_for_node(
        &node,
        "setAccessibilityFocused:"
    ));
    assert_eq!(checked_to_number(Checked::Mixed), 2);
    Ok(())
}

fn ui_empty() -> Ui {
    Ui::new()
}
