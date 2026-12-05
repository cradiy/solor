//! Pure Rust tests for the Android virtual accessibility tree model.

#[path = "../src/accessibility_model.rs"]
mod accessibility_model;

use accessibility_model::{
    ACTION_CLEAR_FOCUS, ACTION_CLICK, ACTION_FOCUS, ACTION_SCROLL_BACKWARD, ACTION_SCROLL_FORWARD,
    ACTION_SET_PROGRESS, ACTION_SET_SELECTION, ACTION_SET_TEXT, AndroidAccessibilityState,
    EVENT_VIEW_FOCUSED, EVENT_WINDOW_CONTENT_CHANGED, FLAG_CHECKABLE, FLAG_CHECKED, FLAG_CLICKABLE,
    FLAG_EDITABLE, FLAG_HEADING, FLAG_PASSWORD,
};
use anyhow::Result;
use solor::{
    Checked, Role, SemanticAction, SemanticActionKind, SemanticHandle, SharedString, Styled, Ui,
    ViewFrame, component, div,
    layout::Size,
    platform::{Presentation, UiWindow, ViewRenderer, WindowEvent, WindowHandler},
    px,
    raster::{DeviceSize, RasterFrame, RasterScale, Rgba8},
    text,
    text::{TextInputState, TextSelection},
    uniform_list,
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
fn android_projection_folds_button_labels_redacts_passwords_and_scales_bounds() -> Result<()> {
    let mut ui = Ui::new();
    let heading_handle = SemanticHandle::new();
    let checked = ui.context().signal(Checked::Mixed);
    let volume = ui.context().signal(35.0_f64);
    let secret = ui.context().signal(TextInputState::new("hunter2"));
    let mut emoji_input = TextInputState::new("a😀b");
    emoji_input.select(TextSelection { anchor: 1, head: 5 })?; // UTF-8 byte range around "😀"
    let note = ui.context().signal(emoji_input);
    let open = ui.context().signal(false);

    let mut window = UiWindow::with_renderer(
        ui,
        component(move |_| {
            div()
                .size(px(300.0))
                .child(
                    div()
                        .role(Role::Heading)
                        .track_semantics(heading_handle)
                        .child(text("Audio heading")),
                )
                .child(
                    div()
                        .w(px(200.0))
                        .h(px(40.0))
                        .child(text("Audio settings"))
                        .labelled_by(heading_handle)
                        .focusable()
                        .on_click(move |cx| {
                            cx.set(checked, Checked::Checked)?;
                            cx.set(open, true)
                        }),
                )
                .child_when(open, move || {
                    div()
                        .w(px(200.0))
                        .h(px(40.0))
                        .child(text("Close settings"))
                        .on_click(move |cx| cx.set(open, false))
                })
                .child(div().role(Role::CheckBox).checked(checked).focusable())
                .child(
                    div()
                        .role(Role::Slider)
                        .label("Volume")
                        .numeric_value(volume)
                        .value_range(0.0, 100.0)
                        .semantic_actions([
                            SemanticActionKind::Increment,
                            SemanticActionKind::Decrement,
                            SemanticActionKind::SetNumericValue,
                        ])
                        .on_semantic_action(move |action, cx| match action {
                            SemanticAction::SetNumericValue(v) => {
                                cx.set(volume, *v)?;
                                Ok(true)
                            }
                            _ => Ok(false),
                        }),
                )
                .child(
                    div()
                        .role(Role::PasswordInput)
                        .label("Password")
                        .placeholder("Secret")
                        .text_input(secret)
                        .child(text(secret)),
                )
                .child(
                    div()
                        .role(Role::TextInput)
                        .label("Note")
                        .text_input(note)
                        .child(text(note)),
                )
                .child(
                    uniform_list(3_usize, px(20.0), |idx| {
                        div().h(px(20.0)).child(text(format!("Row {idx}")))
                    })
                    .w(px(150.0))
                    .h(px(40.0)),
                )
                .child(div().role(Role::Button).label("Locked").disabled(true))
        }),
        NullRenderer,
    )?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    let _ = window.frame(
        Size {
            width: px(300.0),
            height: px(300.0),
        },
        RasterScale(2.0),
    )?;
    window.frame_submitted()?;

    window.set_semantics_enabled(true)?;
    let tree = window.semantic_tree()?.expect("semantic tree");

    let mut state = AndroidAccessibilityState::new(Some("Audio App".into()));
    let init_events = state.apply_initial(tree, 2.0);
    assert!(init_events.contains(&(EVENT_WINDOW_CONTENT_CHANGED, state.root_id())));

    let root = state.node(state.root_id()).expect("root node").clone();
    assert_eq!(root.content_description.as_deref(), Some("Audio App"));
    assert_eq!(root.bounds_px, [0, 0, 600, 600]);

    let find_by_text = |needle: &str| {
        root.children
            .iter()
            .filter_map(|&cid| state.node(cid))
            .find(|n| n.text.as_deref() == Some(needle))
            .cloned()
    };

    let heading = find_by_text("Audio heading").expect("folded heading");
    assert_eq!(heading.class_name, "android.widget.TextView");
    assert_ne!(heading.flags & FLAG_HEADING, 0);
    assert!(heading.children.is_empty());

    let audio_btn = find_by_text("Audio settings").expect("folded button");
    assert_eq!(audio_btn.class_name, "android.widget.Button");
    assert_ne!(audio_btn.flags & FLAG_CLICKABLE, 0);
    assert!(audio_btn.children.is_empty()); // Pure Label child folded cleanly.
    assert_eq!(audio_btn.extras[0], heading.virtual_id);
    assert!(audio_btn.bounds_px[2] > audio_btn.bounds_px[0]);
    assert!(audio_btn.bounds_px[3] > audio_btn.bounds_px[1]);

    let checkbox = root
        .children
        .iter()
        .filter_map(|&cid| state.node(cid))
        .find(|n| n.class_name == "android.widget.CheckBox")
        .cloned()
        .expect("checkbox");
    assert_ne!(checkbox.flags & FLAG_CHECKABLE, 0);
    assert_eq!(checkbox.flags & FLAG_CHECKED, 0);
    assert_eq!(
        checkbox.state_description.as_deref(),
        Some("Partially checked")
    );

    let slider = root
        .children
        .iter()
        .filter_map(|&cid| state.node(cid))
        .find(|n| n.class_name == "android.widget.SeekBar")
        .cloned()
        .expect("slider");
    assert_eq!(slider.range, Some([0.0, 100.0, 35.0]));

    let pw = root
        .children
        .iter()
        .filter_map(|&cid| state.node(cid))
        .find(|n| n.class_name == "android.widget.EditText" && (n.flags & FLAG_PASSWORD) != 0)
        .cloned()
        .expect("password input");
    assert_eq!(pw.text, None);
    assert_eq!(pw.hint_text.as_deref(), Some("Secret"));
    assert_eq!(pw.content_description.as_deref(), Some("Password"));
    assert_eq!(pw.extras[5], -1);
    assert_eq!(pw.extras[6], -1);

    let note_node = root
        .children
        .iter()
        .filter_map(|&cid| state.node(cid))
        .find(|n| n.class_name == "android.widget.EditText" && (n.flags & FLAG_PASSWORD) == 0)
        .cloned()
        .expect("note input");
    assert_ne!(note_node.flags & FLAG_EDITABLE, 0);
    assert_eq!(note_node.text.as_deref(), Some("a😀b"));
    // "a" is 1 UTF-16 unit; "😀" is 2 UTF-16 units => [1, 3].
    assert_eq!(note_node.extras[5], 1);
    assert_eq!(note_node.extras[6], 3);

    let list_node = root
        .children
        .iter()
        .filter_map(|&cid| state.node(cid))
        .find(|n| n.class_name == "android.widget.ListView")
        .cloned()
        .expect("list view");
    assert_eq!(list_node.extras[1], 3);

    let locked = find_by_text("Locked").expect("locked button");
    assert!(
        state
            .decode_action(locked.virtual_id, ACTION_CLICK, None, 0.0, 0, 0)
            .is_none()
    );

    // Hit test resolves deepest child bounds in physical pixels.
    let cx = ((audio_btn.bounds_px[0] + audio_btn.bounds_px[2]) / 2) as f32;
    let cy = ((audio_btn.bounds_px[1] + audio_btn.bounds_px[3]) / 2) as f32;
    assert_eq!(state.hit_test(cx, cy), audio_btn.virtual_id);
    assert_eq!(state.hit_test(-10.0, -10.0), -1);

    // Action decode & incremental update round-trip.
    let (target, click) = state
        .decode_action(audio_btn.virtual_id, ACTION_CLICK, None, 0.0, 0, 0)
        .expect("click");
    assert!(window.dispatch_semantic_action(target, click)?);
    let _ = window.frame(
        Size {
            width: px(300.0),
            height: px(300.0),
        },
        RasterScale(2.0),
    )?;
    window.frame_submitted()?;

    let update = window.take_semantic_updates()?.expect("diff");
    let diff_events = state.apply_update(update, 2.0);
    assert!(
        diff_events
            .iter()
            .any(|&(kind, _)| kind == EVENT_WINDOW_CONTENT_CHANGED)
    );
    let close_btn = state
        .node(state.root_id())
        .unwrap()
        .children
        .iter()
        .filter_map(|&cid| state.node(cid))
        .find(|n| n.text.as_deref() == Some("Close settings"))
        .expect("Close settings added dynamically");
    assert_eq!(close_btn.class_name, "android.widget.Button");

    // UTF-16 selection action converts back to UTF-8 byte offsets ("a😀" => UTF-16 offset 3 = UTF-8 byte 5).
    let (note_target, sel_action) = state
        .decode_action(note_node.virtual_id, ACTION_SET_SELECTION, None, 0.0, 0, 3)
        .expect("selection action");
    assert_eq!(
        sel_action,
        SemanticAction::SetTextSelection(TextSelection { anchor: 0, head: 5 })
    );
    assert!(window.dispatch_semantic_action(note_target, sel_action)?);

    // Slider & text action decode checks.
    assert_eq!(
        state
            .decode_action(slider.virtual_id, ACTION_SET_PROGRESS, None, 60.0, 0, 0)
            .map(|(_, a)| a),
        Some(SemanticAction::SetNumericValue(60.0))
    );
    assert_eq!(
        state
            .decode_action(slider.virtual_id, ACTION_SCROLL_FORWARD, None, 0.0, 0, 0)
            .map(|(_, a)| a),
        Some(SemanticAction::Increment)
    );
    assert_eq!(
        state
            .decode_action(slider.virtual_id, ACTION_SCROLL_BACKWARD, None, 0.0, 0, 0)
            .map(|(_, a)| a),
        Some(SemanticAction::Decrement)
    );
    assert_eq!(
        state
            .decode_action(
                note_node.virtual_id,
                ACTION_SET_TEXT,
                Some("updated"),
                0.0,
                0,
                0
            )
            .map(|(_, a)| a),
        Some(SemanticAction::SetValue(SharedString::from("updated")))
    );
    assert!(
        state
            .decode_action(pw.virtual_id, ACTION_SET_SELECTION, None, 0.0, 0, 1)
            .is_none()
    );

    // Focus/blur decode + focus event tracking.
    let (btn_target, focus_act) = state
        .decode_action(audio_btn.virtual_id, ACTION_FOCUS, None, 0.0, 0, 0)
        .expect("focus action");
    assert!(window.dispatch_semantic_action(btn_target, focus_act)?);
    let _ = window.frame(
        Size {
            width: px(300.0),
            height: px(300.0),
        },
        RasterScale(2.0),
    )?;
    window.frame_submitted()?;
    let focus_events =
        state.apply_update(window.take_semantic_updates()?.expect("focus diff"), 2.0);
    assert!(focus_events.contains(&(EVENT_VIEW_FOCUSED, audio_btn.virtual_id)));
    assert_eq!(state.focused_id(), audio_btn.virtual_id);
    assert_eq!(
        state
            .decode_action(audio_btn.virtual_id, ACTION_CLEAR_FOCUS, None, 0.0, 0, 0)
            .map(|(_, a)| a),
        Some(SemanticAction::Blur)
    );

    Ok(())
}
