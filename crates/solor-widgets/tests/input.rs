//! Integration tests for [`TextInput`] and [`TextArea`], password masking, undo/redo, clipboard, and drag resizing.
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    Draw, Fill, IntoElement, NodeId, Styled, Ui, ViewId,
    clipboard::{ClipboardRead, PlatformClipboard},
    component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey, with_command_modifier},
    layout::{Origin, Size},
    pointer::{PointerButton::Primary, PointerId, PointerInput, PointerKind, PointerSample},
    px, rgb, rgba,
    semantics::{Role, SemanticAction},
    text::{Preedit, TextInputEvent, TextInputMode, TextInputState, TextSelection},
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    ControlSize, IconSource, TextArea, TextAreaResize, TextInput, WidgetIcons, WidgetTheme,
    WidgetThemeRuntime, provide_icons, provide_widget_theme,
};

const FONT: &[u8] = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");

#[derive(Default)]
struct FakeClipboard {
    text: RefCell<String>,
    delayed: bool,
    rich: RefCell<Option<String>>,
}

impl PlatformClipboard for FakeClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        self.rich.take();
        *self.text.borrow_mut() = text;
        Ok(())
    }

    fn write_styled(
        &self,
        fragment: solor::text::StyledText,
        _: Option<usize>,
    ) -> Result<solor::clipboard::ClipboardWrite> {
        self.write_text(fragment.text().to_owned())?;
        self.rich.replace(Some(fragment.encode_clipboard()?));
        Ok(Box::pin(std::future::ready(Ok(()))))
    }

    fn read_styled(&self, limit: Option<usize>) -> Result<solor::clipboard::StyledClipboardRead> {
        if let Some(data) = self.rich.borrow().as_ref() {
            let fragment = solor::text::StyledText::decode_clipboard(data)?;
            return Ok(Box::pin(std::future::ready(Ok(Some(
                solor::clipboard::ClipboardText::Styled(fragment),
            )))));
        }
        let read = self.read_text(limit)?;
        Ok(Box::pin(async move {
            Ok(read.await?.map(solor::clipboard::ClipboardText::Plain))
        }))
    }

    fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
        let value = self.text.borrow().clone();
        let mut delayed = self.delayed;
        Ok(Box::pin(std::future::poll_fn(move |cx| {
            if std::mem::take(&mut delayed) {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(Ok(Some(value.clone())))
            }
        })))
    }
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

fn key_down(key: Key) -> KeyEvent {
    KeyEvent::new(key, KeyState::Down)
}

fn shortcut(ch: char, shift: bool) -> KeyEvent {
    let mut modifiers = Modifiers::secondary_key();
    modifiers.shift = shift;
    KeyEvent {
        modifiers,
        ..KeyEvent::new(Key::Character(ch), KeyState::Down)
    }
}

fn pointer_sample(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn setup_runtime(cx: &mut solor::Context<'_>) -> WidgetThemeRuntime {
    WidgetThemeRuntime::new(cx, NeutralTheme::light())
}

fn find_nodes(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<(NodeId, String)>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if let Some(sem) = tree.get(node)
            && sem.role == role
        {
            out.push((node, sem.label.as_deref().unwrap_or("").to_owned()));
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}

#[test]
fn text_input_typing_max_length_submit_and_clear_button() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = ui.context().signal(TextInputState::new(""));
    let changes = ui.context().signal(Vec::<String>::new());
    let submitted = ui.context().signal(Vec::<String>::new());

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().p(px(16.0)).child(
                TextInput::new(state)
                    .w(px(260.0))
                    .max_length(5)
                    .clearable(true)
                    .placeholder("Type here")
                    .transition_duration(Duration::ZERO)
                    .on_change(move |val, cx| {
                        let next = val.to_owned();
                        cx.update_in_place(changes, |log| log.push(next))
                    })
                    .on_submit(move |val, cx| {
                        let next = val.to_owned();
                        cx.update_in_place(submitted, |log| log.push(next))
                    }),
            ),
        )
    }))?;
    accept(&mut ui, view, 400.0, 120.0)?;
    let input_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 400.0, 120.0)?;

    for ch in "hello world".chars() {
        ui.dispatch_key(view, &key_down(Key::Character(ch)))?;
    }
    assert_eq!(ui.context().read(state)?.text(), "hello");
    assert_eq!(
        ui.context().read(changes)?.last().map(String::as_str),
        Some("hello")
    );

    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    assert_eq!(ui.context().read(submitted)?.as_slice(), ["hello"]);

    ui.dispatch_key(view, &shortcut('a', false))?;
    let before = ui.context().read(changes)?.len();
    ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "zhongwen".into(),
            selection: None,
        }),
    )?;
    ui.dispatch_text_input(view, TextInputEvent::Commit("中文1234".into()))?;
    assert_eq!(&ui.context().read(changes)?[before..], ["中文123"]);
    ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "ni".into(),
            selection: None,
        }),
    )?;
    ui.dispatch_text_input(view, TextInputEvent::Commit("你".into()))?;
    assert!(ui.context().read(state)?.preedit().is_none());
    assert_eq!(ui.context().read(changes)?.len(), before + 1);

    accept(&mut ui, view, 400.0, 120.0)?;
    let buttons = find_nodes(&ui, view, Role::Button)?;
    let (clear_node, _) = buttons
        .into_iter()
        .find(|(_, label)| label == "Clear input")
        .expect("clear button should mount when non-empty");
    assert!(ui.dispatch_semantic_action(view, clear_node, SemanticAction::Click)?);
    assert_eq!(ui.context().read(state)?.text(), "");
    assert_eq!(
        ui.context().read(changes)?.last().map(String::as_str),
        Some("")
    );
    Ok(())
}

#[test]
fn text_input_undo_redo_and_clipboard_strip_newlines_on_paste() -> Result<()> {
    for delayed in [false, true] {
        check_editing_and_paste(delayed)?;
    }
    Ok(())
}

fn check_editing_and_paste(delayed: bool) -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(FakeClipboard {
        delayed,
        ..Default::default()
    });
    ui.set_clipboard(clipboard.clone());
    let state = ui.context().signal(TextInputState::new(""));

    let changes = ui.context().signal(Vec::<String>::new());
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().p(px(16.0)).child(
                TextInput::new(state)
                    .transition_duration(Duration::ZERO)
                    .on_change(move |text, cx| {
                        cx.update_in_place(changes, |changes| changes.push(text.to_owned()))
                    }),
            ),
        )
    }))?;
    accept(&mut ui, view, 400.0, 120.0)?;
    let input_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 400.0, 120.0)?;

    for ch in "abc".chars() {
        ui.dispatch_key(view, &key_down(Key::Character(ch)))?;
    }
    assert_eq!(ui.context().read(state)?.text(), "abc");

    // Coalesced insert undoes back to "" in one step, then redoes to "abc".
    ui.dispatch_key(view, &shortcut('z', false))?;
    assert_eq!(ui.context().read(state)?.text(), "");
    ui.dispatch_key(view, &shortcut('z', true))?;
    assert_eq!(ui.context().read(state)?.text(), "abc");

    // Typing on either side of a caret move forms two undo groups.
    ui.dispatch_key(view, &key_down(Key::Character('d')))?;
    ui.dispatch_key(view, &key_down(Key::ArrowLeft))?;
    for ch in "xy".chars() {
        ui.dispatch_key(view, &key_down(Key::Character(ch)))?;
    }
    ui.dispatch_key(view, &shortcut('z', false))?;
    assert_eq!(ui.context().read(state)?.text(), "abcd");
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection::caret(3)
    );
    ui.dispatch_key(view, &shortcut('z', false))?;
    assert_eq!(ui.context().read(state)?.text(), "abc");

    // Select all and copy.
    ui.dispatch_key(view, &shortcut('a', false))?;
    ui.dispatch_key(view, &shortcut('c', false))?;
    assert_eq!(clipboard.text.borrow().as_str(), "abc");

    // Cut moves selection to clipboard and empties input; undo restores it.
    ui.dispatch_key(view, &shortcut('x', false))?;
    assert_eq!(ui.context().read(state)?.text(), "");
    assert_eq!(clipboard.text.borrow().as_str(), "abc");
    ui.dispatch_key(view, &shortcut('z', false))?;
    assert_eq!(ui.context().read(state)?.text(), "abc");

    // Paste multiline clipboard content strips '\n'/'\r' in single-line TextInput.
    *clipboard.text.borrow_mut() = "line1\r\nline2".into();
    ui.dispatch_key(view, &shortcut('a', false))?;
    let before = ui.context().read(changes)?.len();
    ui.dispatch_key(view, &shortcut('v', false))?;
    if delayed {
        assert_eq!(ui.context().read(state)?.text(), "abc");
        ui.poll_tasks(std::task::Waker::noop())?;
    }
    assert_eq!(&ui.context().read(changes)?[before..], ["line1line2"]);
    assert_eq!(ui.context().read(state)?.text(), "line1line2");
    Ok(())
}

#[test]
fn password_input_masks_text_blocks_copy_while_masked_and_keeps_toggle_accessible() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(FakeClipboard {
        text: RefCell::new("initial".into()),
        ..Default::default()
    });
    ui.set_clipboard(clipboard.clone());
    let state = ui.context().signal(TextInputState::new("secret"));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().p(px(16.0)).child(
                TextInput::password(state)
                    .w(px(260.0))
                    .accessible_label("Account password")
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 400.0, 120.0)?;
    let input_node = find_nodes(&ui, view, Role::PasswordInput)?[0].0;
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 400.0, 120.0)?;

    let frame = ui.record_frame(view)?;
    let visible_text = frame.draws().iter().find_map(|draw| match draw {
        Draw::Text { paragraph, .. } => Some(paragraph.text.clone()),
        _ => None,
    });
    assert_eq!(visible_text.as_deref(), Some("••••••"));

    // Select all and attempt copy/cut while masked -> clipboard must stay untouched!
    ui.dispatch_key(view, &shortcut('a', false))?;
    ui.dispatch_key(view, &shortcut('c', false))?;
    ui.dispatch_key(view, &shortcut('x', false))?;
    assert_eq!(clipboard.text.borrow().as_str(), "initial");
    assert_eq!(ui.context().read(state)?.text(), "secret");

    // Toggle button must be a sibling of PasswordInput with an unredacted semantic label.
    let buttons = find_nodes(&ui, view, Role::Button)?;
    let (toggle_node, _) = buttons
        .into_iter()
        .find(|(_, label)| label == "Show password")
        .expect("password toggle button label must not be redacted");

    assert!(ui.dispatch_semantic_action(view, toggle_node, SemanticAction::Click)?);
    accept(&mut ui, view, 400.0, 120.0)?;

    let frame = ui.record_frame(view)?;
    let revealed_text = frame.draws().iter().find_map(|draw| match draw {
        Draw::Text { paragraph, .. } => Some(paragraph.text.clone()),
        _ => None,
    });
    assert_eq!(revealed_text.as_deref(), Some("secret"));
    assert!(
        find_nodes(&ui, view, Role::Button)?
            .iter()
            .any(|(_, label)| label == "Hide password")
    );

    // Once unmasked, copy works cleanly.
    ui.dispatch_key(view, &shortcut('a', false))?;
    ui.dispatch_key(view, &shortcut('c', false))?;
    assert_eq!(clipboard.text.borrow().as_str(), "secret");
    Ok(())
}

#[test]
fn disabled_and_read_only_block_edits_while_read_only_allows_copy() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(FakeClipboard {
        text: RefCell::new("clip".into()),
        ..Default::default()
    });
    ui.set_clipboard(clipboard.clone());
    let ro_state = ui.context().signal(TextInputState::new("fixed"));
    let dis_state = ui.context().signal(TextInputState::new("locked"));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div()
                .p(px(16.0))
                .gap(px(12.0))
                .child(
                    TextInput::new(ro_state)
                        .read_only(true)
                        .clearable(true)
                        .transition_duration(Duration::ZERO),
                )
                .child(
                    TextInput::new(dis_state)
                        .disabled(true)
                        .clearable(true)
                        .transition_duration(Duration::ZERO),
                ),
        )
    }))?;
    accept(&mut ui, view, 400.0, 180.0)?;

    // Read-only does not show clear button, blocks edits/paste/cut, but allows copy.
    assert!(
        !find_nodes(&ui, view, Role::Button)?
            .iter()
            .any(|(_, label)| label == "Clear input")
    );
    let inputs = find_nodes(&ui, view, Role::TextInput)?;
    let ro_node = inputs[0].0;
    let dis_node = inputs[1].0;
    ui.focus(view, ro_node)?;
    accept(&mut ui, view, 400.0, 180.0)?;
    ui.dispatch_key(view, &key_down(Key::Character('z')))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Backspace)))?;
    ui.dispatch_key(view, &shortcut('v', false))?;
    assert_eq!(ui.context().read(ro_state)?.text(), "fixed");

    ui.dispatch_key(view, &shortcut('a', false))?;
    ui.dispatch_key(view, &shortcut('c', false))?;
    assert_eq!(clipboard.text.borrow().as_str(), "fixed");
    ui.dispatch_key(view, &shortcut('x', false))?;
    assert_eq!(ui.context().read(ro_state)?.text(), "fixed");

    // Disabled ignores focus/typing.
    let _ = ui.focus(view, dis_node);
    accept(&mut ui, view, 400.0, 180.0)?;
    ui.dispatch_key(view, &key_down(Key::Character('q')))?;
    assert_eq!(ui.context().read(dis_state)?.text(), "locked");
    Ok(())
}

#[test]
fn textarea_multiline_enter_ctrl_enter_submit_and_vertical_navigation() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = ui.context().signal(TextInputState::new("123456\nab"));
    let submitted = ui.context().signal(Vec::<String>::new());

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().p(px(16.0)).child(
                TextArea::new(state)
                    .w(px(280.0))
                    .rows(4)
                    .transition_duration(Duration::ZERO)
                    .on_submit(move |val, cx| {
                        let next = val.to_owned();
                        cx.update_in_place(submitted, |log| log.push(next))
                    }),
            ),
        )
    }))?;
    accept(&mut ui, view, 400.0, 220.0)?;
    let textarea_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, textarea_node)?;
    accept(&mut ui, view, 400.0, 220.0)?;

    // Caret starts at end of "ab"; pressing Enter inserts ONE newline and typing "123456".
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    for ch in "123456".chars() {
        ui.dispatch_key(view, &key_down(Key::Character(ch)))?;
    }
    assert_eq!(ui.context().read(state)?.text(), "123456\nab\n123456");
    accept(&mut ui, view, 400.0, 220.0)?;

    // ArrowUp moves from end of bottom line ("123456") -> end of middle "ab" -> end of top "123456".
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowUp)))?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection::caret(9)
    );
    accept(&mut ui, view, 400.0, 220.0)?;

    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowUp)))?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection::caret(6)
    );

    // Secondary+Enter submits instead of inserting a newline.
    let mut submit_enter = key_down(Key::Named(NamedKey::Enter));
    submit_enter.modifiers = solor::keyboard::Modifiers::secondary_key();
    ui.dispatch_key(view, &submit_enter)?;
    assert_eq!(
        ui.context().read(submitted)?.as_slice(),
        ["123456\nab\n123456"]
    );
    assert_eq!(ui.context().read(state)?.text(), "123456\nab\n123456");
    Ok(())
}

#[test]
fn textarea_drag_resize_handle_clamps_axes_and_hides_when_disabled() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = ui.context().signal(TextInputState::new("Resizable notes"));

    // Case 1: Both axes enabled with explicit limits 160x80 .. 340x200, starting at 240x? (rows=4).
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().child(
                TextArea::new(state)
                    .w(px(240.0))
                    .rows(4)
                    .resize(TextAreaResize::Both)
                    .resize_limits(
                        Size {
                            width: px(160.0),
                            height: px(80.0),
                        },
                        Size {
                            width: px(340.0),
                            height: px(200.0),
                        },
                    )
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 500.0, 300.0)?;

    let before_frame = ui.record_frame(view)?;
    let before_size = before_frame
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Fill { size, .. } if size.width > px(200.0) => Some(*size),
            _ => None,
        })
        .expect("textarea background draw");

    // Bottom-right handle sits inside (before_size.width - 2.. -18, before_size.height - 2.. -18).
    let hx = before_size.width.get() - 8.0;
    let hy = before_size.height.get() - 8.0;
    ui.dispatch_pointer(view, PointerInput::Down(pointer_sample(hx, hy), Primary))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(pointer_sample(hx + 60.0, hy + 40.0)),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(pointer_sample(hx + 60.0, hy + 40.0), Primary),
    )?;
    accept(&mut ui, view, 500.0, 300.0)?;

    let grown_size = ui
        .record_frame(view)?
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Fill { size, .. } if size.width > px(200.0) => Some(*size),
            _ => None,
        })
        .expect("textarea background after grow");
    assert!((grown_size.width.get() - (before_size.width.get() + 60.0)).abs() < 1.0);
    assert!((grown_size.height.get() - (before_size.height.get() + 40.0)).abs() < 1.0);

    // Drag way past max and below min to verify clamping!
    let hx2 = grown_size.width.get() - 8.0;
    let hy2 = grown_size.height.get() - 8.0;
    ui.dispatch_pointer(view, PointerInput::Down(pointer_sample(hx2, hy2), Primary))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(pointer_sample(hx2 + 500.0, hy2 + 500.0)),
    )?;
    accept(&mut ui, view, 600.0, 400.0)?;
    let max_clamped = ui
        .record_frame(view)?
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Fill { size, .. } if size.width > px(200.0) => Some(*size),
            _ => None,
        })
        .expect("max clamped box");
    assert!((max_clamped.width.get() - 340.0).abs() < 1.0);
    assert!((max_clamped.height.get() - 200.0).abs() < 1.0);

    ui.dispatch_pointer(
        view,
        PointerInput::Move(pointer_sample(hx2 - 500.0, hy2 - 500.0)),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(pointer_sample(hx2 - 500.0, hy2 - 500.0), Primary),
    )?;
    accept(&mut ui, view, 600.0, 400.0)?;
    let min_clamped = ui
        .record_frame(view)?
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Fill { size, .. } if size.width > px(100.0) => Some(*size),
            _ => None,
        })
        .expect("min clamped box");
    assert!((min_clamped.width.get() - 160.0).abs() < 1.0);
    assert!((min_clamped.height.get() - 80.0).abs() < 1.0);

    // Case 2: TextAreaResize::Disabled omits resize handle completely.
    let disabled_resize = ui.context().signal(TextInputState::new("fixed"));
    let fixed_view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().child(
                TextArea::new(disabled_resize)
                    .w(px(220.0))
                    .h(px(100.0))
                    .resize(TextAreaResize::Disabled)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, fixed_view, 400.0, 200.0)?;
    ui.dispatch_pointer(
        fixed_view,
        PointerInput::Down(pointer_sample(212.0, 92.0), Primary),
    )?;
    ui.dispatch_pointer(fixed_view, PointerInput::Move(pointer_sample(280.0, 150.0)))?;
    ui.dispatch_pointer(
        fixed_view,
        PointerInput::Up(pointer_sample(280.0, 150.0), Primary),
    )?;
    accept(&mut ui, fixed_view, 400.0, 200.0)?;
    let fixed_size = ui
        .record_frame(fixed_view)?
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Fill { size, .. } if size.width > px(100.0) => Some(*size),
            _ => None,
        })
        .expect("fixed box");
    assert!((fixed_size.width.get() - 220.0).abs() < 1.0);
    assert!((fixed_size.height.get() - 100.0).abs() < 1.0);
    Ok(())
}

#[test]
fn input_variants_parts_size_and_theme_scope_resolve_colors_and_metrics() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let invalid_state = ui.context().signal(TextInputState::new("bad"));
    let scoped_state = ui.context().signal(TextInputState::new("styled"));

    let custom_caret = rgb(0xd97706);
    let scope_border = rgb(0x059669);

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div()
                .p(px(16.0))
                .gap(px(12.0))
                .child(
                    TextInput::new(invalid_state)
                        .invalid(true)
                        .size(ControlSize::Lg)
                        .transition_duration(Duration::ZERO),
                )
                .child(
                    TextInput::new(scoped_state)
                        .style_with(move |s, _| {
                            s.border_fill = Fill::Solid(scope_border);
                            s.caret_color = custom_caret;
                            s.caret_width = px(3.0);
                            s.selection_bg = rgba(0xf59e0b44);
                        })
                        .transition_duration(Duration::ZERO),
                ),
        )
    }))?;
    accept(&mut ui, view, 400.0, 200.0)?;
    let scoped_node = find_nodes(&ui, view, Role::TextInput)?[1].0;
    ui.focus(view, scoped_node)?;
    accept(&mut ui, view, 400.0, 200.0)?;

    let frame = ui.record_frame(view)?;
    let expected_error = NeutralTheme::light().palette().error;
    let has_error_border = frame.draws().iter().any(|d| match d {
        Draw::Border { paint, .. } => paint.fills.top == Some(Fill::Solid(expected_error)),
        _ => false,
    });
    assert!(has_error_border, "invalid input should render error border");

    let has_scoped_caret = frame.draws().iter().any(|d| match d {
        Draw::Fill { fill, size, .. } => {
            *fill == Fill::Solid(custom_caret) && (size.width.get() - 3.0).abs() < 0.05
        }
        _ => false,
    });
    assert!(
        has_scoped_caret,
        "focused input should honor custom caret color and width"
    );
    Ok(())
}

#[test]
fn password_and_read_only_inputs_control_ime_enablement() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let pw_state = ui.context().signal(TextInputState::new("pw"));
    let opt_in_state = ui.context().signal(TextInputState::new("pw2"));
    let area_ro = ui.context().signal(true);
    let area_state = ui.context().signal(TextInputState::new("notes"));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div()
                .p(px(16.0))
                .gap(px(12.0))
                .child(TextInput::password(pw_state).transition_duration(Duration::ZERO))
                .child(
                    TextInput::password(opt_in_state)
                        .password_ime(true)
                        .transition_duration(Duration::ZERO),
                )
                .child(
                    TextArea::new(area_state)
                        .read_only(area_ro)
                        .transition_duration(Duration::ZERO),
                ),
        )
    }))?;
    accept(&mut ui, view, 400.0, 260.0)?;

    // Standard password field disables IME while masked, enables when revealed,
    // and cancels active preedit when re-masked.
    let pw_nodes = find_nodes(&ui, view, Role::PasswordInput)?;
    let default_pw = pw_nodes[0].0;
    let opt_in_pw = pw_nodes[1].0;
    ui.focus(view, default_pw)?;
    accept(&mut ui, view, 400.0, 260.0)?;
    assert_eq!(ui.text_input_mode(view)?, Some(TextInputMode::Password));
    assert!(!ui.text_input_ime_enabled(view)?);
    assert!(!ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "pin".into(),
            selection: None,
        }),
    )?);

    let toggle_node = find_nodes(&ui, view, Role::Button)?
        .into_iter()
        .find(|(_, label)| label == "Show password")
        .expect("toggle button")
        .0;
    assert!(ui.dispatch_semantic_action(view, toggle_node, SemanticAction::Click)?);
    accept(&mut ui, view, 400.0, 260.0)?;
    assert!(ui.text_input_ime_enabled(view)?);
    assert!(ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "pin".into(),
            selection: None,
        }),
    )?);
    assert!(ui.context().read(pw_state)?.preedit().is_some());

    let hide_node = find_nodes(&ui, view, Role::Button)?
        .into_iter()
        .find(|(_, label)| label == "Hide password")
        .expect("hide toggle")
        .0;
    assert!(ui.dispatch_semantic_action(view, hide_node, SemanticAction::Click)?);
    accept(&mut ui, view, 400.0, 260.0)?;
    assert!(!ui.text_input_ime_enabled(view)?);
    assert!(ui.context().read(pw_state)?.preedit().is_none());

    // Opt-in `.password_ime(true)` allows IME even while masked.
    ui.focus(view, opt_in_pw)?;
    accept(&mut ui, view, 400.0, 260.0)?;
    assert!(ui.text_input_ime_enabled(view)?);

    // Read-only TextArea disables IME until read_only clears.
    let area_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, area_node)?;
    accept(&mut ui, view, 400.0, 260.0)?;
    assert!(!ui.text_input_ime_enabled(view)?);
    ui.context().set(area_ro, false)?;
    accept(&mut ui, view, 400.0, 260.0)?;
    assert!(ui.text_input_ime_enabled(view)?);
    Ok(())
}

const TEST_ICON_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16"/></svg>"#;

#[test]
fn configurable_icons_provider_overrides_and_prefix_suffix_actions() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let outer_clear_color = rgb(0xe11d48);
    let inner_search_color = rgb(0x0d9488);
    let instance_eye_color = rgb(0xd97706);
    let instance_hide_color = rgb(0x7c3aed);
    let grip_color = rgb(0x2563eb);
    let prefix_color = rgb(0x059669);
    let suffix_color = rgb(0x9333ea);

    let sentinel = |c| {
        IconSource::custom(move |icon_cx, _| {
            let size = icon_cx.size.clone();
            div()
                .w(size.clone())
                .h(size)
                .paint(move |paint_cx| {
                    paint_cx.fill_rounded_rect(Origin::default(), paint_cx.size, px(2.0), c)
                })
                .into_element()
        })
    };

    let prefix_clicks = ui.context().signal(0usize);
    let suffix_clicks = ui.context().signal(0usize);
    let area_suffix_clicks = ui.context().signal(0usize);
    let disabled = ui.context().signal(false);

    let search_state = ui.context().signal(TextInputState::new("query"));
    let pw_state = ui.context().signal(TextInputState::new("secret"));
    let area_state = ui.context().signal(TextInputState::new("notes"));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        let outer_icons = WidgetIcons::default()
            .clear(sentinel(outer_clear_color))
            .search(solor_icons::lucide::SEARCH)
            .resize_handle(sentinel(grip_color));
        let inner_icons = WidgetIcons::default().search(sentinel(inner_search_color));

        provide_widget_theme(
            runtime,
            provide_icons(
                outer_icons,
                div()
                    .p(px(16.0))
                    .gap(px(12.0))
                    .child(provide_icons(
                        inner_icons,
                        TextInput::new(search_state)
                            .search_icon()
                            .clearable(true)
                            .disabled(disabled)
                            .prefix_action(sentinel(prefix_color), "Prefix action", move |cx| {
                                cx.update_in_place(prefix_clicks, |n| *n += 1)?;
                                Ok(())
                            })
                            .suffix_action(sentinel(suffix_color), "Suffix action", move |cx| {
                                cx.update_in_place(suffix_clicks, |n| *n += 1)?;
                                Ok(())
                            })
                            .transition_duration(Duration::ZERO),
                    ))
                    .child(
                        TextInput::password(pw_state)
                            .password_icons(
                                sentinel(instance_eye_color),
                                sentinel(instance_hide_color),
                            )
                            .transition_duration(Duration::ZERO),
                    )
                    .child(
                        TextArea::new(area_state)
                            .rows(3)
                            .prefix_icon(TEST_ICON_SVG)
                            .suffix_action(TEST_ICON_SVG, "Area suffix action", move |cx| {
                                cx.update_in_place(area_suffix_clicks, |n| *n += 1)?;
                                Ok(())
                            })
                            .transition_duration(Duration::ZERO),
                    ),
            ),
        )
    }))?;

    accept(&mut ui, view, 420.0, 320.0)?;
    let frame = ui.record_frame(view)?;
    let fills: Vec<Fill> = frame
        .draws()
        .iter()
        .filter_map(|d| match d {
            Draw::Fill { fill, .. } => Some(fill.clone()),
            _ => None,
        })
        .collect();
    let svg_count = frame
        .draws()
        .iter()
        .filter(|d| matches!(d, Draw::Svg { .. }))
        .count();

    // Inner provider wins over outer provider for Search; outer provider supplies Clear & ResizeGrip;
    // instance overrides win for Password Show; TextArea prefix & suffix render SVGs.
    assert!(fills.contains(&Fill::Solid(inner_search_color)));
    assert!(fills.contains(&Fill::Solid(outer_clear_color)));
    assert!(fills.contains(&Fill::Solid(instance_eye_color)));
    assert!(fills.contains(&Fill::Solid(grip_color)));
    assert!(fills.contains(&Fill::Solid(prefix_color)));
    assert!(fills.contains(&Fill::Solid(suffix_color)));
    assert!(!fills.contains(&Fill::Solid(instance_hide_color)));
    assert!(svg_count >= 2);

    // Toggling password visibility switches from instance_eye_color to instance_hide_color.
    let toggle_btn = find_nodes(&ui, view, Role::Button)?
        .into_iter()
        .find(|(_, label)| label == "Show password")
        .expect("show password button")
        .0;
    assert!(ui.dispatch_semantic_action(view, toggle_btn, SemanticAction::Click)?);
    accept(&mut ui, view, 420.0, 320.0)?;
    let revealed_fills: Vec<Fill> = ui
        .record_frame(view)?
        .draws()
        .iter()
        .filter_map(|d| match d {
            Draw::Fill { fill, .. } => Some(fill.clone()),
            _ => None,
        })
        .collect();
    assert!(revealed_fills.contains(&Fill::Solid(instance_hide_color)));
    assert!(!revealed_fills.contains(&Fill::Solid(instance_eye_color)));

    // Prefix & suffix action buttons fire callbacks on both TextInput and TextArea.
    let buttons = find_nodes(&ui, view, Role::Button)?;
    let prefix_btn = buttons
        .iter()
        .find(|(_, l)| l == "Prefix action")
        .expect("prefix action button")
        .0;
    let suffix_btn = buttons
        .iter()
        .find(|(_, l)| l == "Suffix action")
        .expect("suffix action button")
        .0;
    let area_suffix_btn = buttons
        .iter()
        .find(|(_, l)| l == "Area suffix action")
        .expect("area suffix action button")
        .0;

    assert!(ui.dispatch_semantic_action(view, prefix_btn, SemanticAction::Click)?);
    assert!(ui.dispatch_semantic_action(view, suffix_btn, SemanticAction::Click)?);
    assert!(ui.dispatch_semantic_action(view, area_suffix_btn, SemanticAction::Click)?);
    assert_eq!(*ui.context().read(prefix_clicks)?, 1);
    assert_eq!(*ui.context().read(suffix_clicks)?, 1);
    assert_eq!(*ui.context().read(area_suffix_clicks)?, 1);

    // Disabled input suppresses prefix/suffix action clicks.
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 420.0, 320.0)?;
    let prefix_btn = find_nodes(&ui, view, Role::Button)?
        .into_iter()
        .find(|(_, l)| l == "Prefix action")
        .expect("disabled prefix action")
        .0;
    assert!(!ui.dispatch_semantic_action(view, prefix_btn, SemanticAction::Click)?);
    assert_eq!(*ui.context().read(prefix_clicks)?, 1);
    Ok(())
}

#[test]
fn textarea_visible_scrollbar_and_auto_scroll_on_enter() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let sb_color = rgb(0x0ea5e9);
    let caret_color = rgb(0xf97316);
    let state = ui.context().signal(TextInputState::new("line 1"));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().p(px(12.0)).child(
                TextArea::new(state)
                    .rows(3)
                    .w(px(260.0))
                    .style_with(move |s, _| {
                        s.scrollbar_thumb = sb_color;
                        s.caret_color = caret_color;
                        s.caret_width = px(3.0);
                    })
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 300.0, 200.0)?;

    // Single line fits inside 3 rows: scrollbar thumb should not paint.
    let initial_sb_thumbs = ui
        .record_frame(view)?
        .draws()
        .iter()
        .filter(|d| matches!(d, Draw::Fill { fill, .. } if *fill == Fill::Solid(sb_color)))
        .count();
    assert_eq!(initial_sb_thumbs, 0);

    // Focus TextArea and press Enter 5 times so content overflows 3 rows.
    let area_node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, area_node)?;
    for _ in 0..5 {
        ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    }
    accept(&mut ui, view, 300.0, 200.0)?;

    let frame = ui.record_frame(view)?;
    let thumb_right = frame
        .draws()
        .iter()
        .find_map(|draw| match draw {
            Draw::Fill {
                origin, size, fill, ..
            } if *fill == Fill::Solid(sb_color) => Some(origin.x + size.width),
            _ => None,
        })
        .expect("visible thumb on overflow");
    let edge_gap = px(12.0 + 260.0) - thumb_right;
    assert!(
        (px(0.0)..=px(5.0)).contains(&edge_gap),
        "thumb inset: {edge_gap:?}"
    );

    // Caret draw rect must stay inside the visible TextArea viewport bounds after Enter on last line.
    let (caret_origin, caret_size) = frame
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Fill {
                origin, size, fill, ..
            } if *fill == Fill::Solid(caret_color) => Some((*origin, *size)),
            _ => None,
        })
        .expect("visible caret draw after Enter");
    let frame_outer = ui
        .geometry(view, ui.children(view, ui.root(view)?)?.next().unwrap())
        .expect("textarea frame geometry");
    assert!(caret_origin.y >= px(12.0));
    assert!(
        caret_origin.y + caret_size.height <= px(12.0) + frame_outer.metrics.size.height,
        "caret ({caret_origin:?}, {caret_size:?}) exceeded TextArea height ({:?})",
        frame_outer.metrics.size.height
    );
    Ok(())
}

#[test]
fn shortcuts_follow_runtime_secondary_modifier_and_handle_uppercase_and_apple_keys() -> Result<()> {
    let key_with_mods = |key: Key, modifiers: Modifiers| KeyEvent {
        modifiers,
        ..KeyEvent::new(key, KeyState::Down)
    };
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let cmd = Modifiers {
        meta: true,
        ..Default::default()
    };
    let option = Modifiers {
        alt: true,
        ..Default::default()
    };
    let ctrl_shift = Modifiers {
        control: true,
        shift: true,
        ..Default::default()
    };
    let cmd_shift = Modifiers {
        meta: true,
        shift: true,
        ..Default::default()
    };

    // Part 1: Control host (Linux / Windows / non-Apple browser).
    with_command_modifier(false, || -> Result<()> {
        let mut ui = Ui::with_font(FONT.to_vec())?;
        let state = ui.context().signal(TextInputState::new("hello "));
        let view = ui.mount(component(move |cx| {
            let runtime = setup_runtime(cx);
            provide_widget_theme(
                runtime,
                div()
                    .p(px(12.0))
                    .child(TextInput::new(state).transition_duration(Duration::ZERO)),
            )
        }))?;
        accept(&mut ui, view, 320.0, 120.0)?;
        let node = find_nodes(&ui, view, Role::TextInput)?[0].0;
        ui.focus(view, node)?;

        // Type "world", Undo with Ctrl+z, Redo with uppercase Ctrl+Shift+Z!
        for ch in ['w', 'o', 'r', 'l', 'd'] {
            ui.dispatch_key(view, &key_down(Key::Character(ch)))?;
        }
        assert_eq!(ui.context().read(state)?.text(), "hello world");

        ui.dispatch_key(view, &key_with_mods(Key::Character('z'), ctrl))?;
        assert_eq!(ui.context().read(state)?.text(), "hello ");

        // Uppercase 'Z' with Shift must still trigger Redo!
        ui.dispatch_key(view, &key_with_mods(Key::Character('Z'), ctrl_shift))?;
        assert_eq!(ui.context().read(state)?.text(), "hello world");

        // Meta+A (wrong modifier on Control host) must NOT select all; CapsLock Ctrl+'A' MUST.
        ui.dispatch_key(view, &key_with_mods(Key::Character('A'), cmd))?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection::caret(11)
        );

        ui.dispatch_key(view, &key_with_mods(Key::Character('A'), ctrl))?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection {
                anchor: 0,
                head: 11
            }
        );

        // Ctrl+Left moves by word; Ctrl+Backspace deletes previous word.
        ui.dispatch_key(
            view,
            &key_with_mods(Key::Named(NamedKey::End), Modifiers::default()),
        )?;
        ui.dispatch_key(view, &key_with_mods(Key::Named(NamedKey::ArrowLeft), ctrl))?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection::caret(6)
        );
        ui.dispatch_key(view, &key_with_mods(Key::Named(NamedKey::Backspace), ctrl))?;
        assert_eq!(ui.context().read(state)?.text(), "world");
        Ok(())
    })?;

    // Part 2: Apple host (macOS native OR macOS WASM browser detected at runtime).
    with_command_modifier(true, || -> Result<()> {
        let mut ui = Ui::with_font(FONT.to_vec())?;
        let state = ui
            .context()
            .signal(TextInputState::new("alpha beta\ngamma delta"));
        let view = ui.mount(component(move |cx| {
            let runtime = setup_runtime(cx);
            provide_widget_theme(
                runtime,
                div().p(px(12.0)).child(
                    TextArea::new(state)
                        .rows(3)
                        .transition_duration(Duration::ZERO),
                ),
            )
        }))?;
        accept(&mut ui, view, 320.0, 160.0)?;
        let node = find_nodes(&ui, view, Role::TextInput)?[0].0;
        ui.focus(view, node)?;

        // Ctrl+'A' on an Apple host must NOT select all; Cmd+'A' MUST.
        ui.context()
            .update_in_place(state, |s| s.select(TextSelection::caret(5)))??;
        ui.dispatch_key(view, &key_with_mods(Key::Character('a'), ctrl))?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection::caret(5)
        );

        ui.dispatch_key(view, &key_with_mods(Key::Character('A'), cmd))?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection {
                anchor: 0,
                head: 22
            }
        );

        // Cmd+ArrowUp / Cmd+ArrowDown jump to start/end of document.
        ui.dispatch_key(view, &key_with_mods(Key::Named(NamedKey::ArrowUp), cmd))?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection::caret(0)
        );
        ui.dispatch_key(view, &key_with_mods(Key::Named(NamedKey::ArrowDown), cmd))?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection::caret(22)
        );

        // Cmd+ArrowLeft jumps to line start (11); Option+ArrowRight jumps by word ("gamma" -> 16).
        ui.dispatch_key(view, &key_with_mods(Key::Named(NamedKey::ArrowLeft), cmd))?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection::caret(11)
        );
        ui.dispatch_key(
            view,
            &key_with_mods(Key::Named(NamedKey::ArrowRight), option),
        )?;
        assert_eq!(
            ui.context().read(state)?.selection(),
            TextSelection::caret(16)
        );

        // Cmd+Delete deletes to end of line (" delta"); Cmd+Backspace deletes to line start ("gamma").
        ui.dispatch_key(view, &key_with_mods(Key::Named(NamedKey::Delete), cmd))?;
        assert_eq!(ui.context().read(state)?.text(), "alpha beta\ngamma");
        ui.dispatch_key(view, &key_with_mods(Key::Named(NamedKey::Backspace), cmd))?;
        assert_eq!(ui.context().read(state)?.text(), "alpha beta\n");

        // Cmd+Z undoes, uppercase Cmd+Shift+Z redoes!
        ui.dispatch_key(view, &key_with_mods(Key::Character('z'), cmd))?;
        assert_eq!(ui.context().read(state)?.text(), "alpha beta\ngamma");
        ui.dispatch_key(view, &key_with_mods(Key::Character('Z'), cmd_shift))?;
        assert_eq!(ui.context().read(state)?.text(), "alpha beta\n");
        Ok(())
    })?;

    Ok(())
}

fn caret_center_at(
    ui: &mut Ui,
    view: ViewId,
    state: solor::Signal<TextInputState>,
    offset: usize,
    width: f32,
    height: f32,
) -> Result<Origin> {
    ui.context()
        .update_in_place(state, |s| s.select(TextSelection::caret(offset)))??;
    accept(ui, view, width, height)?;
    let frame = ui.record_frame(view)?;
    let bounds = frame
        .caret_bounds()
        .expect("focused input caret bounds at offset");
    Ok(Origin {
        x: bounds.origin.x + px(bounds.size.width.get() * 0.5),
        y: bounds.origin.y + px(bounds.size.height.get() * 0.5),
    })
}

fn sample_with_shift(pos: Origin, shift: bool) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: pos,
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
    }
}

#[test]
fn text_input_mouse_drag_shift_click_double_and_triple_click_selection() -> Result<()> {
    let text = "alpha beta gamma";
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = ui.context().signal(TextInputState::new(text));
    let read_only = ui.context().signal(false);
    let disabled = ui.context().signal(false);

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().p(px(16.0)).child(
                TextInput::new(state)
                    .w(px(300.0))
                    .read_only(read_only)
                    .disabled(disabled)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 360.0, 80.0)?;
    let node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, node)?;

    let p0 = caret_center_at(&mut ui, view, state, 0, 360.0, 80.0)?;
    let p_alpha_mid = caret_center_at(&mut ui, view, state, 2, 360.0, 80.0)?;
    let p_beta_start = caret_center_at(&mut ui, view, state, 6, 360.0, 80.0)?;
    let p_beta_mid = caret_center_at(&mut ui, view, state, 8, 360.0, 80.0)?;
    let p_beta_end = caret_center_at(&mut ui, view, state, 10, 360.0, 80.0)?;
    let p_gamma_mid = caret_center_at(&mut ui, view, state, 13, 360.0, 80.0)?;
    let far_right = Origin {
        x: px(420.0),
        y: p0.y,
    };

    // 1. Click & drag forward ("beta"), drag past right edge ("beta gamma"), then back after Up.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_beta_start, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(sample_with_shift(p_beta_end, false)),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "beta");

    // Drag outside window bounds still extends selection to end.
    ui.dispatch_pointer(view, PointerInput::Leave(PointerId(1)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(sample_with_shift(far_right, false)),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "beta gamma");

    // Dragging backward from anchor (6 -> 0) flips direction cleanly ("alpha ").
    ui.dispatch_pointer(view, PointerInput::Move(sample_with_shift(p0, false)))?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection { anchor: 6, head: 0 }
    );
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p0, false), Primary),
    )?;

    // Moving mouse after release must not alter selection.
    ui.dispatch_pointer(
        view,
        PointerInput::Move(sample_with_shift(p_gamma_mid, false)),
    )?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection { anchor: 6, head: 0 }
    );

    // 2. Shift+Click extends from existing anchor (wait streak or Shift clears streak).
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_beta_mid, true), Primary),
    )?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection { anchor: 6, head: 8 }
    );
    ui.dispatch_pointer(
        view,
        PointerInput::Move(sample_with_shift(p_beta_end, true)),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "beta");
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_beta_end, true), Primary),
    )?;

    // 3. Double-click selects word ("beta"), drag extends whole words ("beta gamma"),
    //    triple-click selects entire line, 4th click collapses to caret.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_beta_mid, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_beta_mid, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_beta_mid, false), Primary),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "beta");

    ui.dispatch_pointer(
        view,
        PointerInput::Move(sample_with_shift(p_gamma_mid, false)),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "beta gamma");
    ui.dispatch_pointer(
        view,
        PointerInput::Move(sample_with_shift(p_alpha_mid, false)),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "alpha beta");
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_alpha_mid, false), Primary),
    )?;

    // Triple click at beta_mid (streak count advances 1 -> 2 -> 3 from p_beta_mid!).
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_beta_mid, false), Primary),
    )?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection {
            anchor: 0,
            head: text.len()
        }
    );
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_beta_mid, false), Primary),
    )?;

    // 4th click cycles back to collapsed caret.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_beta_mid, false), Primary),
    )?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection::caret(8)
    );
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_beta_mid, false), Primary),
    )?;

    // 4. Read-only allows drag selection; disabled blocks mouse selection.
    ui.context().set(read_only, true)?;
    accept(&mut ui, view, 360.0, 80.0)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p0, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(sample_with_shift(p_beta_end, false)),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_beta_end, false), Primary),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "alpha beta");

    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 360.0, 80.0)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_alpha_mid, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_alpha_mid, false), Primary),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "alpha beta");

    Ok(())
}

#[test]
fn password_input_mouse_drag_and_double_click_preserve_mask_privacy() -> Result<()> {
    let secret_str = "my secret pass";
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = ui.context().signal(TextInputState::new(secret_str));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().p(px(16.0)).child(
                TextInput::password(state)
                    .w(px(280.0))
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 340.0, 80.0)?;
    let node = find_nodes(&ui, view, Role::PasswordInput)?[0].0;
    ui.focus(view, node)?;

    let p3 = caret_center_at(&mut ui, view, state, 3, 340.0, 80.0)?;
    let p9 = caret_center_at(&mut ui, view, state, 9, 340.0, 80.0)?;
    let p5 = caret_center_at(&mut ui, view, state, 5, 340.0, 80.0)?;

    // Click & drag selects masked bytes 3..9 ("secret").
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p3, false), Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(sample_with_shift(p9, false)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p9, false), Primary),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "secret");

    // Double-click on masked input selects entire text without exposing underlying word boundaries.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p5, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p5, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p5, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p5, false), Primary),
    )?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection {
            anchor: 0,
            head: secret_str.len()
        }
    );
    Ok(())
}

#[test]
fn textarea_mouse_drag_and_triple_click_select_across_lines() -> Result<()> {
    let text = "line one\nline two\nline three";
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let state = ui.context().signal(TextInputState::new(text));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div().p(px(16.0)).child(
                TextArea::new(state)
                    .w(px(300.0))
                    .rows(4)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;
    accept(&mut ui, view, 360.0, 180.0)?;
    let node = find_nodes(&ui, view, Role::TextInput)?[0].0;
    ui.focus(view, node)?;

    let p_l1 = caret_center_at(&mut ui, view, state, 5, 360.0, 180.0)?; // "one" start
    let p_l2_mid = caret_center_at(&mut ui, view, state, 14, 360.0, 180.0)?; // inside "two"
    let p_l3 = caret_center_at(&mut ui, view, state, 23, 360.0, 180.0)?; // inside "three"

    // Drag across lines 1..3.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_l1, false), Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(sample_with_shift(p_l3, false)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_l3, false), Primary),
    )?;
    assert_eq!(
        ui.context().read(state)?.selection(),
        TextSelection {
            anchor: 5,
            head: 23
        }
    );

    // Triple-click on line 2 selects only "line two" (9..17), then dragging down extends to line 3 (9..28).
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_l2_mid, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_l2_mid, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_l2_mid, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_l2_mid, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(p_l2_mid, false), Primary),
    )?;
    assert_eq!(ui.context().read(state)?.selected_text(), "line two");

    ui.dispatch_pointer(view, PointerInput::Move(sample_with_shift(p_l3, false)))?;
    assert_eq!(
        ui.context().read(state)?.selected_text(),
        "line two\nline three"
    );
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(p_l3, false), Primary),
    )?;
    Ok(())
}

#[test]
fn rich_cut_paste_and_undo_preserve_gradient_and_rebase_trimmed_ranges() -> Result<()> {
    use solor::{Ink, color_stop, linear_gradient};
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(FakeClipboard::default());
    ui.set_clipboard(clipboard.clone());
    let mut source = TextInputState::new("A\r\n中文Z");
    let gradient = linear_gradient(
        90.,
        [color_stop(rgb(0xff0000), 0.), color_stop(rgb(0x0000ff), 1.)],
    )?
    .gradient_midpoint(0, 0.25)?;
    source.format(3..9, |s| s.foreground(Ink::from(gradient)).font_weight(700))?;
    let original = source.styled_text(..)?;
    let state = ui.context().signal(source);
    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(runtime, TextInput::new(state).max_length(3))
    }))?;
    accept(&mut ui, view, 400., 120.)?;
    ui.focus(view, find_nodes(&ui, view, Role::TextInput)?[0].0)?;
    ui.dispatch_key(view, &shortcut('a', false))?;
    ui.dispatch_key(view, &shortcut('x', false))?;
    assert_eq!(clipboard.text.borrow().as_str(), original.text());
    assert_eq!(ui.context().read(state)?.text(), "");
    ui.dispatch_key(view, &shortcut('z', false))?;
    assert_eq!(ui.context().read(state)?.styled_text(..)?, original);
    ui.dispatch_key(view, &shortcut('v', false))?;
    let inserted = ui.context().read(state)?.styled_text(..)?;
    assert_eq!(inserted.text(), "A中文");
    let runs = inserted.runs().unwrap();
    assert_eq!(runs.foregrounds[0].range, 1..7);
    assert_eq!(runs.fonts[0].range, 1..7);
    assert_eq!(
        runs.foregrounds[0].ink,
        original.runs().unwrap().foregrounds[0].ink
    );
    Ok(())
}

#[test]
fn masked_password_blocks_stray_ime_commit_and_printable_key_repeats() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let pw_state = ui.context().signal(TextInputState::new(""));
    let opt_in_state = ui.context().signal(TextInputState::new(""));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div()
                .p(px(16.0))
                .gap(px(12.0))
                .child(TextInput::password(pw_state).transition_duration(Duration::ZERO))
                .child(
                    TextInput::password(opt_in_state)
                        .password_ime(true)
                        .transition_duration(Duration::ZERO),
                ),
        )
    }))?;
    accept(&mut ui, view, 400.0, 200.0)?;

    let pw_nodes = find_nodes(&ui, view, Role::PasswordInput)?;
    let default_pw = pw_nodes[0].0;
    let opt_in_pw = pw_nodes[1].0;
    ui.focus(view, default_pw)?;
    accept(&mut ui, view, 400.0, 200.0)?;

    // Stray IME Commit while masked with password_ime=false must not insert characters.
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("leaked".into()))?);
    assert_eq!(ui.context().read(pw_state)?.text(), "");

    // Non-repeat printable key inserts normally; repeat printable keys are ignored while masked.
    let press_a = KeyEvent {
        key: Key::Character('a'),
        physical_key: solor::keyboard::PhysicalKey::Unidentified,
        state: KeyState::Down,
        repeat: false,
        modifiers: Modifiers::default(),
    };
    let repeat_a = KeyEvent {
        repeat: true,
        ..press_a.clone()
    };
    let repeat_text = KeyEvent {
        key: Key::Text("bc".into()),
        physical_key: solor::keyboard::PhysicalKey::Unidentified,
        state: KeyState::Down,
        repeat: true,
        modifiers: Modifiers::default(),
    };
    let repeat_bs = KeyEvent {
        key: Key::Named(NamedKey::Backspace),
        physical_key: solor::keyboard::PhysicalKey::Unidentified,
        state: KeyState::Down,
        repeat: true,
        modifiers: Modifiers::default(),
    };
    ui.dispatch_key(view, &press_a)?;
    ui.dispatch_key(view, &repeat_a)?;
    ui.dispatch_key(view, &repeat_text)?;
    assert_eq!(ui.context().read(pw_state)?.text(), "a");

    // Backspace repeat continues to work while masked.
    ui.dispatch_key(view, &repeat_bs)?;
    assert_eq!(ui.context().read(pw_state)?.text(), "");

    // Revealing the password re-enables both IME Commit and printable key repeat.
    let toggle_node = find_nodes(&ui, view, Role::Button)?
        .into_iter()
        .find(|(_, label)| label == "Show password")
        .expect("toggle button")
        .0;
    assert!(ui.dispatch_semantic_action(view, toggle_node, SemanticAction::Click)?);
    accept(&mut ui, view, 400.0, 200.0)?;
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("ok".into()))?);
    ui.dispatch_key(view, &repeat_a)?;
    assert_eq!(ui.context().read(pw_state)?.text(), "oka");

    // Opt-in password_ime(true) still accepts IME Commit while masked.
    ui.focus(view, opt_in_pw)?;
    accept(&mut ui, view, 400.0, 200.0)?;
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("pin".into()))?);
    assert_eq!(ui.context().read(opt_in_state)?.text(), "pin");
    Ok(())
}

#[test]
fn textarea_auto_hide_scrollbar_overlays_without_reserving_width() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let fixed_state = ui.context().signal(TextInputState::new("short"));
    let overlay_state = ui.context().signal(TextInputState::new("short"));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .child(
                    TextArea::new(fixed_state)
                        .accessible_label("Fixed gutter")
                        .w(px(240.0))
                        .rows(2)
                        .scrollbar_auto_hide(false)
                        .transition_duration(Duration::ZERO),
                )
                .child(
                    TextArea::new(overlay_state)
                        .accessible_label("Overlay scrollbar")
                        .w(px(240.0))
                        .rows(2)
                        .scrollbar_auto_hide(true)
                        .transition_duration(Duration::ZERO),
                ),
        )
    }))?;
    accept(&mut ui, view, 320.0, 260.0)?;

    let inputs = find_nodes(&ui, view, Role::TextInput)?;
    let fixed_node = inputs
        .iter()
        .find(|(_, label)| label == "Fixed gutter")
        .expect("fixed gutter textarea")
        .0;
    let overlay_node = inputs
        .iter()
        .find(|(_, label)| label == "Overlay scrollbar")
        .expect("overlay scrollbar textarea")
        .0;

    let fixed_geom = ui.geometry(view, fixed_node).expect("fixed geometry");
    let overlay_geom = ui.geometry(view, overlay_node).expect("overlay geometry");
    let width_diff = overlay_geom.metrics.size.width.get() - fixed_geom.metrics.size.width.get();
    assert!(
        (width_diff - 11.0).abs() < 0.5,
        "expected scrollbar_auto_hide(true) to reclaim the 11px scrollbar gutter, got diff {width_diff}"
    );

    // Clicking near the trailing edge of the non-overflowing overlay TextArea still focuses it.
    let tree = ui.semantic_tree(view)?;
    let overlay_bounds = tree
        .get(overlay_node)
        .expect("overlay semantic node")
        .bounds
        .expect("overlay bounds");
    let trailing_click = Origin {
        x: px(overlay_bounds.origin.x.get() + overlay_bounds.size.width.get() - 3.0),
        y: px(overlay_bounds.origin.y.get() + 8.0),
    };
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_with_shift(trailing_click, false), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_with_shift(trailing_click, false), Primary),
    )?;
    assert_eq!(ui.focused(view)?, Some(overlay_node));
    Ok(())
}

#[test]
fn textarea_allow_newlines_false_submits_on_enter_and_strips_newlines() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(FakeClipboard::default());
    ui.set_clipboard(clipboard.clone());
    let submitted: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let submitted_cb = Rc::clone(&submitted);
    let url_state = ui
        .context()
        .signal(TextInputState::new("https://example.com"));
    let plain_state = ui.context().signal(TextInputState::new("no-submit"));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        let submitted_cb = Rc::clone(&submitted_cb);
        provide_widget_theme(
            runtime,
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .child(
                    TextArea::new(url_state)
                        .accessible_label("URL field")
                        .w(px(240.0))
                        .rows(2)
                        .allow_newlines(false)
                        .purpose(solor::text::TextInputPurpose::Url)
                        .on_submit(move |value, _| {
                            submitted_cb.borrow_mut().push(value.to_owned());
                            Ok(())
                        })
                        .transition_duration(Duration::ZERO),
                )
                .child(
                    TextArea::new(plain_state)
                        .accessible_label("No submit field")
                        .w(px(240.0))
                        .rows(2)
                        .allow_newlines(false)
                        .transition_duration(Duration::ZERO),
                ),
        )
    }))?;
    accept(&mut ui, view, 320.0, 260.0)?;

    let inputs = find_nodes(&ui, view, Role::TextInput)?;
    let url_node = inputs
        .iter()
        .find(|(_, label)| label == "URL field")
        .expect("url textarea")
        .0;
    let plain_node = inputs
        .iter()
        .find(|(_, label)| label == "No submit field")
        .expect("plain textarea")
        .0;

    ui.focus(view, url_node)?;
    accept(&mut ui, view, 320.0, 260.0)?;
    assert_eq!(
        ui.text_input_mode(view)?,
        Some(solor::text::TextInputMode::SingleLine)
    );
    assert_eq!(
        ui.text_input_purpose(view)?,
        Some(solor::text::TextInputPurpose::Url)
    );

    // Enter submits instead of inserting '\n'.
    let enter = KeyEvent {
        key: Key::Named(NamedKey::Enter),
        physical_key: solor::keyboard::PhysicalKey::Unidentified,
        state: KeyState::Down,
        repeat: false,
        modifiers: Modifiers::default(),
    };
    ui.dispatch_key(view, &enter)?;
    assert_eq!(ui.context().read(url_state)?.text(), "https://example.com");
    assert_eq!(submitted.borrow().as_slice(), ["https://example.com"]);

    // IME Commit strips CR/LF.
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("/a\r\nb\nc".into()),)?);
    assert_eq!(
        ui.context().read(url_state)?.text(),
        "https://example.com/abc"
    );

    // Paste strips CR/LF.
    clipboard.write_text("?x=1\n&y=2\r\n".to_owned())?;
    ui.dispatch_key(view, &shortcut('v', false))?;
    ui.flush()?;
    assert_eq!(
        ui.context().read(url_state)?.text(),
        "https://example.com/abc?x=1&y=2"
    );

    // Without on_submit, Enter still must not fall back to inserting '\n'.
    ui.focus(view, plain_node)?;
    accept(&mut ui, view, 320.0, 260.0)?;
    ui.dispatch_key(view, &enter)?;
    assert_eq!(ui.context().read(plain_state)?.text(), "no-submit");
    Ok(())
}

#[test]
fn textarea_break_all_fills_first_line_for_url_input() -> Result<()> {
    let url = "https://api.example.com/v1/app/0123456789abcdef0123456789abcdef";
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let normal_state = ui.context().signal(TextInputState::new(url));
    let break_all_state = ui.context().signal(TextInputState::new(url));

    let view = ui.mount(component(move |cx| {
        let runtime = setup_runtime(cx);
        provide_widget_theme(
            runtime,
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .child(
                    TextArea::new(normal_state)
                        .w(px(360.0))
                        .rows(2)
                        .allow_newlines(false)
                        .scrollbar_auto_hide(true)
                        .transition_duration(Duration::ZERO),
                )
                .child(
                    TextArea::new(break_all_state)
                        .w(px(360.0))
                        .rows(2)
                        .allow_newlines(false)
                        .scrollbar_auto_hide(true)
                        .break_all()
                        .transition_duration(Duration::ZERO),
                ),
        )
    }))?;
    accept(&mut ui, view, 420.0, 260.0)?;
    let frame = ui.record_frame(view)?;
    let paragraphs: Vec<_> = frame
        .draws()
        .iter()
        .filter_map(|d| match d {
            Draw::Text { paragraph, .. } => Some(paragraph),
            _ => None,
        })
        .collect();
    assert_eq!(paragraphs.len(), 2);
    let normal_first = paragraphs[0].lines[0].width;
    let break_all_first = paragraphs[1].lines[0].width;
    assert!(
        break_all_first > normal_first + 40.0,
        "expected TextArea::break_all() to fill first line ({break_all_first} vs {normal_first})"
    );
    Ok(())
}
