//! Integration tests for [`TagsInput`] and [`TagsInputState`].
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    NodeId, Styled, Ui, ViewId,
    clipboard::{ClipboardRead, PlatformClipboard},
    component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey, with_command_modifier},
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::Role,
    text::{Preedit, TextInputEvent},
};
use solor_widgets::{
    ControlSize, ResolveContext, TagSuggestion, TagsInput, TagsInputError, TagsInputOptions,
    TagsInputPart, TagsInputState, ThemeRuntime, ThemeStore, WidgetStyled, default_styles,
    default_theme, provide_theme,
};

const FONT: &[u8] = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");

#[derive(Default)]
struct FakeClipboard {
    text: RefCell<String>,
    delayed: bool,
}

impl PlatformClipboard for FakeClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        *self.text.borrow_mut() = text;
        Ok(())
    }

    fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
        let mut value = Some(self.text.borrow().clone());
        let mut delayed = self.delayed;
        Ok(Box::pin(std::future::poll_fn(move |cx| {
            if std::mem::take(&mut delayed) {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(Ok(value.take()))
            }
        })))
    }
}

fn setup_runtime(cx: &mut solor::Context<'_>) -> ThemeRuntime {
    let store = ThemeStore::new(default_theme(), "light").expect("default theme");
    ThemeRuntime::new(cx, store, "neutral").expect("theme runtime")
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

fn mouse_sample(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn click_point(ui: &mut Ui, view: ViewId, width: f32, height: f32, x: f32, y: f32) -> Result<()> {
    let sample = mouse_sample(x, y);
    ui.dispatch_pointer(view, Move(sample))?;
    ui.dispatch_pointer(view, Down(sample, Primary))?;
    ui.dispatch_pointer(view, Up(sample, Primary))?;
    accept(ui, view, width, height)
}

fn click_bounds(
    ui: &mut Ui,
    view: ViewId,
    width: f32,
    height: f32,
    bounds: SurfaceRect,
) -> Result<()> {
    let cx = bounds.origin.x.get() + bounds.size.width.get() * 0.5;
    let cy = bounds.origin.y.get() + bounds.size.height.get() * 0.5;
    click_point(ui, view, width, height, cx, cy)
}

fn key_down(key: Key) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

fn shortcut(ch: char) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::Character(ch),
        modifiers: Modifiers::secondary_key(),
    }
}

fn type_str(ui: &mut Ui, view: ViewId, text: &str) -> Result<()> {
    for ch in text.chars() {
        ui.dispatch_key(view, &key_down(Key::Character(ch)))?;
    }
    Ok(())
}

fn tag_strings(state: &TagsInputState, ui: &mut Ui) -> Result<Vec<String>> {
    Ok(state
        .tags(&ui.context())?
        .into_iter()
        .map(|s| s.to_string())
        .collect())
}

type FoundNode = (NodeId, Option<String>, Option<SurfaceRect>);

fn find_nodes(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<FoundNode>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if let Some(sem) = tree.get(node)
            && sem.role == role
        {
            out.push((node, sem.label.as_ref().map(|s| s.to_string()), sem.bounds));
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}

fn find_semantic_nodes(
    ui: &Ui,
    view: ViewId,
    role: Role,
) -> Result<Vec<(Option<String>, Option<SurfaceRect>)>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .filter(|n| n.role == role)
        .map(|n| (n.label.as_ref().map(|s| s.to_string()), n.bounds))
        .collect())
}

fn find_button_bounds(ui: &Ui, view: ViewId, label: &str) -> Result<Option<SurfaceRect>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(label))
        .and_then(|n| n.bounds))
}

#[test]
fn tags_input_recipe_validates_variants_parts_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    let mut ui = Ui::new();
    let state = TagsInputState::new(&mut ui.context());

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;
        for variant in ["outline", "filled", "subtle", "invalid"] {
            TagsInput::new(state.clone())
                .variant(variant)
                .part(TagsInputPart::Tag, |s| s.px(px(10.0)))
                .part(TagsInputPart::TagLabel, |s| s.text_size(px(13.0)))
                .part(TagsInputPart::TagRemove, |s| s.w(px(16.0)))
                .part(TagsInputPart::Input, |s| s.min_w(px(90.0)))
                .part(TagsInputPart::Placeholder, |s| s.opacity(0.8))
                .part(TagsInputPart::Caret, |s| s.w(px(2.0)))
                .part(TagsInputPart::Selection, |s| s.opacity(0.5))
                .part(TagsInputPart::ClearButton, |s| s.w(px(20.0)))
                .part(TagsInputPart::Popup, |s| s.p(px(6.0)))
                .part(TagsInputPart::Group, |s| s.min_h(px(26.0)))
                .part(TagsInputPart::Option, |s| s.min_h(px(34.0)))
                .part(TagsInputPart::OptionDescription, |s| s.text_size(px(11.5)))
                .part(TagsInputPart::Empty, |s| s.py(px(12.0)))
                .validate(&ctx, &styles)?;
        }
        assert!(
            TagsInput::new(state.clone())
                .variant("nonexistent")
                .validate(&ctx, &styles)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn validation_keeps_rejected_draft_and_set_tags_is_atomic() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state =
        TagsInputState::with_options(&mut ui.context(), TagsInputOptions::default().max_tags(3));
    state.set_validator(|tag| {
        if tag.contains('!') {
            Err("No exclamation marks".into())
        } else {
            Ok(())
        }
    });
    assert!(
        state
            .set_tags(&mut ui.context(), ["Alpha", "Beta"])?
            .is_ok()
    );

    let events: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let errors: Rc<RefCell<Vec<TagsInputError>>> = Rc::new(RefCell::new(Vec::new()));

    let state_view = state.clone();
    let events_cb = Rc::clone(&events);
    let errors_cb = Rc::clone(&errors);
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        let events_cb = Rc::clone(&events_cb);
        let errors_cb = Rc::clone(&errors_cb);
        provide_theme(
            runtime,
            div().p(px(16.0)).child(
                TagsInput::new(state_view.clone())
                    .size(ControlSize::Md)
                    .transition_duration(Duration::ZERO)
                    .on_change(move |tags, _| {
                        events_cb
                            .borrow_mut()
                            .push(tags.iter().map(|t| t.to_string()).collect());
                        Ok(())
                    })
                    .on_error(move |err, _| {
                        errors_cb.borrow_mut().push(err.clone());
                        Ok(())
                    }),
            ),
        )
    }))?;
    accept(&mut ui, view, 480.0, 180.0)?;
    let input_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 480.0, 180.0)?;

    // Empty Enter emits Empty error without changing tags.
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(state.error(&ui.context())?, Some(TagsInputError::Empty));
    assert!(events.borrow().is_empty());

    // Custom validation rejection preserves draft text.
    type_str(&mut ui, view, "bad!")?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(state.draft(&ui.context())?.as_ref(), "bad!");
    assert_eq!(
        state.error(&ui.context())?,
        Some(TagsInputError::Invalid("No exclamation marks".into()))
    );
    assert!(events.borrow().is_empty());

    // Clear draft and test case-insensitive duplicate rejection.
    ui.dispatch_key(view, &shortcut('a'))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Backspace)))?;
    assert_eq!(state.error(&ui.context())?, None);
    type_str(&mut ui, view, " alpha ")?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(state.draft(&ui.context())?.as_ref(), " alpha ");
    assert_eq!(state.error(&ui.context())?, Some(TagsInputError::Duplicate));

    // Replace draft with valid trimmed tag -> adds Gamma and clears draft.
    ui.dispatch_key(view, &shortcut('a'))?;
    type_str(&mut ui, view, " Gamma ")?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");
    assert_eq!(state.error(&ui.context())?, None);
    assert_eq!(tag_strings(&state, &mut ui)?, &["Alpha", "Beta", "Gamma"]);
    assert_eq!(
        events.borrow().as_slice(),
        &[vec![
            "Alpha".to_owned(),
            "Beta".to_owned(),
            "Gamma".to_owned()
        ]]
    );

    // 4th tag hits LimitReached and preserves draft.
    type_str(&mut ui, view, "Delta")?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(
        state.error(&ui.context())?,
        Some(TagsInputError::LimitReached)
    );
    assert_eq!(state.draft(&ui.context())?.as_ref(), "Delta");
    assert_eq!(errors.borrow().len(), 4);

    // Atomic set_tags failure keeps existing 3 tags and draft intact.
    assert_eq!(
        state.set_tags(&mut ui.context(), ["One", " one "])?,
        Err(TagsInputError::Duplicate)
    );
    assert_eq!(state.tags(&ui.context())?.len(), 3);
    assert_eq!(state.draft(&ui.context())?.as_ref(), "Delta");

    // Valid set_tags replaces tags atomically and clears draft & error.
    assert!(state.set_tags(&mut ui.context(), ["Seed"])?.is_ok());
    assert_eq!(tag_strings(&state, &mut ui)?, &["Seed"]);
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");
    assert_eq!(state.error(&ui.context())?, None);

    Ok(())
}

#[test]
fn allow_duplicates_assigns_unique_chip_keys_and_removes_clicked_instance() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = TagsInputState::with_options(
        &mut ui.context(),
        TagsInputOptions::default().allow_duplicates(true),
    );
    state
        .set_tags(&mut ui.context(), ["Rust", "Solor", "Rust"])?
        .unwrap();

    let state_view = state.clone();
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_theme(
            runtime,
            div()
                .p(px(16.0))
                .child(TagsInput::new(state_view.clone()).transition_duration(Duration::ZERO)),
        )
    }))?;
    accept(&mut ui, view, 480.0, 180.0)?;

    let remove_buttons: Vec<_> = find_nodes(&ui, view, Role::Button)?
        .into_iter()
        .filter(|(_, label, _)| label.as_deref() == Some("Remove Rust"))
        .collect();
    assert_eq!(remove_buttons.len(), 2);

    // Click the first "Remove Rust" button -> removes first "Rust", keeping "Solor" and second "Rust".
    let first_bounds = remove_buttons[0].2.expect("first Remove Rust bounds");
    click_bounds(&mut ui, view, 480.0, 180.0, first_bounds)?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["Solor", "Rust"]);
    Ok(())
}

#[test]
fn delimiters_and_paste_splitting_commit_segments_and_preserve_failed() -> Result<()> {
    for delayed in [false, true] {
        check_paste(delayed)?;
    }
    Ok(())
}

fn check_paste(delayed: bool) -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(FakeClipboard {
        text: RefCell::new("go, , rust,, zig,".into()),
        delayed,
    });
    ui.set_clipboard(clipboard.clone());

    let state = TagsInputState::with_options(
        &mut ui.context(),
        TagsInputOptions::default()
            .delimiters([',', ';'])
            .max_tags(4),
    );
    let added_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    let drafts = Rc::new(RefCell::new(Vec::new()));
    let draft_log = drafts.clone();
    let state_view = state.clone();
    let added_cb = Rc::clone(&added_log);
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        let added_cb = Rc::clone(&added_cb);
        provide_theme(
            runtime,
            div().p(px(16.0)).child(
                TagsInput::new(state_view.clone())
                    .transition_duration(Duration::ZERO)
                    .on_draft_change(move |draft, _| {
                        draft_log.borrow_mut().push(draft.to_owned());
                        Ok(())
                    })
                    .on_add(move |tag, _| {
                        added_cb.borrow_mut().push(tag.to_string());
                        Ok(())
                    }),
            ),
        )
    }))?;
    accept(&mut ui, view, 480.0, 180.0)?;
    let input_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 480.0, 180.0)?;

    type_str(&mut ui, view, "alpha")?;
    ui.dispatch_key(view, &shortcut('z'))?;
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");
    ui.dispatch_key(view, &shortcut('y'))?;
    assert_eq!(state.draft(&ui.context())?.as_ref(), "alpha");
    ui.dispatch_key(view, &key_down(Key::Character(',')))?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["alpha"]);
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");
    assert_eq!(state.error(&ui.context())?, None);
    ui.dispatch_key(view, &key_down(Key::Character(',')))?;
    assert_eq!(state.error(&ui.context())?, None);

    // Pasting delimited string splits segments, ignores empties, adds up to max_tags(4).
    ui.dispatch_key(view, &shortcut('v'))?;
    ui.poll_tasks(std::task::Waker::noop())?;
    assert_eq!(
        tag_strings(&state, &mut ui)?,
        &["alpha", "go", "rust", "zig"]
    );
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");

    // One more paste hits LimitReached and preserves failed segment in draft.
    *clipboard.text.borrow_mut() = "extra; tail".into();
    ui.dispatch_key(view, &shortcut('v'))?;
    ui.poll_tasks(std::task::Waker::noop())?;
    assert_eq!(
        state.error(&ui.context())?,
        Some(TagsInputError::LimitReached)
    );
    assert_eq!(state.draft(&ui.context())?.as_ref(), "extra, tail");
    assert_eq!(
        added_log.borrow().as_slice(),
        &["alpha", "go", "rust", "zig"]
    );

    assert_eq!(
        drafts.borrow().last().map(String::as_str),
        Some("extra, tail")
    );
    *clipboard.text.borrow_mut() = " more".into();
    ui.dispatch_key(view, &shortcut('v'))?;
    ui.poll_tasks(std::task::Waker::noop())?;
    assert_eq!(
        drafts.borrow().last().map(String::as_str),
        Some("extra, tail more")
    );
    if delayed {
        ui.dispatch_key(view, &shortcut('v'))?;
        ui.set_window_keyboard_focus(view, false)?;
        ui.poll_tasks(std::task::Waker::noop())?;
        assert_eq!(state.draft(&ui.context())?.as_ref(), "extra, tail more");
    }
    Ok(())
}

#[test]
fn empty_draft_keyboard_navigation_two_step_backspace_and_ime_guard() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = TagsInputState::new(&mut ui.context());
    state
        .set_tags(&mut ui.context(), ["Alpha", "Beta"])?
        .unwrap();

    let removed_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let state_view = state.clone();
    let removed_cb = Rc::clone(&removed_log);
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        let removed_cb = Rc::clone(&removed_cb);
        provide_theme(
            runtime,
            div().p(px(16.0)).child(
                TagsInput::new(state_view.clone())
                    .transition_duration(Duration::ZERO)
                    .on_remove(move |tag, _| {
                        removed_cb.borrow_mut().push(tag.to_string());
                        Ok(())
                    }),
            ),
        )
    }))?;
    accept(&mut ui, view, 480.0, 180.0)?;
    let input_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 480.0, 180.0)?;

    // Active IME preedit blocks Enter, Backspace, and Left chip navigation.
    ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "zw".into(),
            selection: None,
        }),
    )?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Backspace)))?;
    ui.dispatch_key(view, &key_down(Key::ArrowLeft))?;
    assert_eq!(state.tags(&ui.context())?.len(), 2);
    assert_eq!(state.selected(&ui.context())?, None);

    // Commit IME text then press Enter -> adds "中文".
    ui.dispatch_text_input(view, TextInputEvent::Commit("中文".into()))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["Alpha", "Beta", "中文"]);

    // First Backspace on empty draft selects last chip without removing it.
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Backspace)))?;
    assert_eq!(state.selected(&ui.context())?.as_deref(), Some("中文"));
    assert_eq!(state.tags(&ui.context())?.len(), 3);

    // Second Backspace removes the selected chip; fallback selects "Beta".
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Backspace)))?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["Alpha", "Beta"]);
    assert_eq!(state.selected(&ui.context())?.as_deref(), Some("Beta"));
    assert_eq!(removed_log.borrow().as_slice(), &["中文"]);

    // ArrowLeft steps to Alpha; Delete removes Alpha; ArrowRight clears selection back to draft.
    ui.dispatch_key(view, &key_down(Key::ArrowLeft))?;
    assert_eq!(state.selected(&ui.context())?.as_deref(), Some("Alpha"));
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Delete)))?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["Beta"]);
    assert_eq!(state.selected(&ui.context())?.as_deref(), Some("Beta"));

    // Escape cancels chip selection cleanly.
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?;
    assert_eq!(state.selected(&ui.context())?, None);

    // ArrowLeft then ArrowRight past last chip returns to draft (None).
    ui.dispatch_key(view, &key_down(Key::ArrowLeft))?;
    assert_eq!(state.selected(&ui.context())?.as_deref(), Some("Beta"));
    ui.dispatch_key(view, &key_down(Key::ArrowRight))?;
    assert_eq!(state.selected(&ui.context())?, None);

    Ok(())
}

#[test]
fn pointer_chip_selection_remove_clear_and_focus_within_blur() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = TagsInputState::with_options(
        &mut ui.context(),
        TagsInputOptions::default().add_on_blur(false),
    );
    state.set_tags(&mut ui.context(), ["One", "Two"])?.unwrap();

    let state_view = state.clone();
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_theme(
            runtime,
            div().w(px(500.0)).h(px(300.0)).p(px(16.0)).child(
                TagsInput::new(state_view.clone())
                    .clearable(true)
                    .pill_tags(true)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 500.0, 300.0)?;

    // Clicking "One" chip label selects "One" and focuses draft editor.
    let one_group = find_nodes(&ui, view, Role::Group)?
        .into_iter()
        .find(|(_, label, _)| label.as_deref() == Some("One"))
        .and_then(|(_, _, b)| b)
        .expect("chip One bounds");
    // Click near the left side of the chip (its label body, away from the right-side remove button).
    click_point(
        &mut ui,
        view,
        500.0,
        300.0,
        one_group.origin.x.get() + 8.0,
        one_group.origin.y.get() + one_group.size.height.get() * 0.5,
    )?;
    assert_eq!(state.selected(&ui.context())?.as_deref(), Some("One"));
    assert!(ui.focused(view)?.is_some());

    // Clicking "Remove Two" button removes "Two".
    let remove_two = find_button_bounds(&ui, view, "Remove Two")?.expect("Remove Two bounds");
    click_bounds(&mut ui, view, 500.0, 300.0, remove_two)?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["One"]);

    // Typing a pending draft then clicking outside preserves draft when add_on_blur == false
    // and clears chip selection on focus_within(false).
    state.select_tag(&mut ui.context(), Some("One"))?;
    type_str(&mut ui, view, "pending")?;
    click_point(&mut ui, view, 500.0, 300.0, 480.0, 280.0)?;
    assert!(ui.focused(view)?.is_none());
    assert_eq!(state.selected(&ui.context())?, None);
    assert_eq!(state.draft(&ui.context())?.as_ref(), "pending");

    // Clicking Clear tags clears both tags and draft.
    let clear_btn = find_button_bounds(&ui, view, "Clear tags")?.expect("Clear tags bounds");
    click_bounds(&mut ui, view, 500.0, 300.0, clear_btn)?;
    assert!(state.tags(&ui.context())?.is_empty());
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");

    // With add_on_blur == true, clicking outside commits non-empty draft automatically.
    state.set_options(
        &mut ui.context(),
        TagsInputOptions::default().add_on_blur(true),
    )?;
    type_str(&mut ui, view, "auto_tag")?;
    click_point(&mut ui, view, 500.0, 300.0, 480.0, 280.0)?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["auto_tag"]);
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");

    Ok(())
}

#[test]
fn disabled_and_read_only_block_mutations() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = TagsInputState::new(&mut ui.context());
    state.set_tags(&mut ui.context(), ["Fixed"])?.unwrap();
    let disabled = ui.context().signal(false);
    let read_only = ui.context().signal(true);

    let state_view = state.clone();
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_theme(
            runtime,
            div().p(px(16.0)).child(
                TagsInput::new(state_view.clone())
                    .disabled(disabled)
                    .read_only(read_only)
                    .clearable(true)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 480.0, 180.0)?;
    let input_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 480.0, 180.0)?;

    // Read-only allows focus but blocks adding, typing, and backspace removal.
    type_str(&mut ui, view, "extra")?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Backspace)))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Backspace)))?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["Fixed"]);
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");

    // Disabled blocks edits too.
    ui.context().set(read_only, false)?;
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 480.0, 180.0)?;
    type_str(&mut ui, view, "blocked")?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["Fixed"]);
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");

    Ok(())
}

#[test]
fn suggestions_popup_filters_hides_selected_and_supports_keyboard_and_strict_mode() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = TagsInputState::new(&mut ui.context());
    state.set_tags(&mut ui.context(), ["Rust"])?.unwrap();
    let allow_custom = ui.context().signal(false);

    let state_view = state.clone();
    let suggestions = vec![
        TagSuggestion::label_only("Rust").group("Languages"),
        TagSuggestion::label_only("TypeScript").group("Languages"),
        TagSuggestion::label_only("Tailwind").group("UI"),
        TagSuggestion::label_only("Solor")
            .group("UI")
            .disabled(true),
    ];

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        let strict_view = !*cx.read(allow_custom).unwrap_or(&true);
        provide_theme(
            runtime,
            div().w(px(500.0)).h(px(360.0)).p(px(16.0)).child(
                TagsInput::new(state_view.clone())
                    .suggestions(suggestions.clone())
                    .allow_custom(!strict_view)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 500.0, 360.0)?;

    // Focus opens suggestions popup; "Rust" is already selected so it is hidden from options.
    let input_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 500.0, 360.0)?;
    let options: Vec<_> = find_semantic_nodes(&ui, view, Role::ListBoxOption)?
        .into_iter()
        .filter_map(|(l, _)| l)
        .collect();
    assert!(!options.iter().any(|l| l == "Rust"));
    assert!(options.iter().any(|l| l == "TypeScript"));

    // Type 't' to filter -> ArrowDown highlights TypeScript -> Enter adds TypeScript.
    type_str(&mut ui, view, "t")?;
    accept(&mut ui, view, 500.0, 360.0)?;
    ui.dispatch_key(view, &key_down(Key::ArrowDown))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    accept(&mut ui, view, 500.0, 360.0)?;
    assert_eq!(tag_strings(&state, &mut ui)?, &["Rust", "TypeScript"]);
    assert_eq!(state.draft(&ui.context())?.as_ref(), "");

    // Strict mode (allow_custom = false) rejects unknown draft on Enter.
    type_str(&mut ui, view, "UnknownTag")?;
    accept(&mut ui, view, 500.0, 360.0)?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(
        state.error(&ui.context())?,
        Some(TagsInputError::Invalid("Select a suggested tag".into()))
    );
    assert_eq!(state.tags(&ui.context())?.len(), 2);

    // Clear unknown draft, click "Tailwind" suggestion row directly -> adds "Tailwind" and keeps focus.
    ui.dispatch_key(view, &shortcut('a'))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Backspace)))?;
    accept(&mut ui, view, 500.0, 360.0)?;
    let tailwind_bounds = find_semantic_nodes(&ui, view, Role::ListBoxOption)?
        .into_iter()
        .find(|(l, _)| l.as_deref() == Some("Tailwind"))
        .and_then(|(_, b)| b)
        .expect("Tailwind option bounds");
    click_bounds(&mut ui, view, 500.0, 360.0, tailwind_bounds)?;
    assert_eq!(
        tag_strings(&state, &mut ui)?,
        &["Rust", "TypeScript", "Tailwind"]
    );
    assert!(ui.focused(view)?.is_some());

    // Escape closes the popup.
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?;
    accept(&mut ui, view, 500.0, 360.0)?;
    assert!(find_semantic_nodes(&ui, view, Role::ListBox)?.is_empty());

    with_command_modifier(false, || {});
    Ok(())
}

#[test]
fn wrapping_layout_moves_overflowing_chips_and_editor_to_next_row() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = TagsInputState::new(&mut ui.context());
    state
        .set_tags(
            &mut ui.context(),
            [
                "LongTagAlpha",
                "LongTagBeta",
                "LongTagGamma",
                "LongTagDelta",
            ],
        )?
        .unwrap();

    let state_view = state.clone();
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_theme(
            runtime,
            div().p(px(12.0)).child(
                TagsInput::new(state_view.clone())
                    .w(px(220.0))
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 320.0, 260.0)?;

    let first_chip = find_nodes(&ui, view, Role::Group)?
        .into_iter()
        .find(|(_, label, _)| label.as_deref() == Some("LongTagAlpha"))
        .and_then(|(_, _, b)| b)
        .expect("LongTagAlpha bounds");
    let last_chip = find_nodes(&ui, view, Role::Group)?
        .into_iter()
        .find(|(_, label, _)| label.as_deref() == Some("LongTagDelta"))
        .and_then(|(_, _, b)| b)
        .expect("LongTagDelta bounds");
    let editor_bounds = find_nodes(&ui, view, Role::TextInput)?[0]
        .2
        .expect("editor bounds");

    assert!(
        last_chip.origin.y > first_chip.origin.y,
        "expected overflowing chips to wrap vertically: first={first_chip:?}, last={last_chip:?}"
    );
    assert!(
        editor_bounds.origin.y >= last_chip.origin.y,
        "expected inline editor to stay at or below last chip row: last={last_chip:?}, editor={editor_bounds:?}"
    );
    Ok(())
}
