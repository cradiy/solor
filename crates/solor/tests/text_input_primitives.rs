//! Core text input primitives: Context clipboard, caret styling, password masking, and line/vertical navigation.
use anyhow::Result;
use solor::{
    Draw, Fill, FocusHandle, Rgba, ScrollHandle, Styled, Ui, ViewId,
    clipboard::{ClipboardRead, PlatformClipboard},
    component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    pointer::{PointerButton::Primary, PointerId, PointerInput, PointerKind, PointerSample},
    px, rgba, text,
    text::{CaretMove, Preedit, TextInputEvent, TextInputMode, TextInputState, TextSelection},
};
use std::{cell::RefCell, rc::Rc};

const FONT: &[u8] = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");

#[derive(Default)]
struct FakeClipboard(RefCell<String>);

impl PlatformClipboard for FakeClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        *self.0.borrow_mut() = text;
        Ok(())
    }

    fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
        let value = self.0.borrow().clone();
        Ok(Box::pin(std::future::ready(Ok(Some(value)))))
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
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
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

#[test]
fn context_exposes_clipboard_inside_event_handlers() -> Result<()> {
    let mut ui = Ui::new();
    let backend = Rc::new(FakeClipboard(RefCell::new("hello clipboard".into())));
    ui.set_clipboard(backend.clone());
    let pasted = ui.context().signal(String::new());
    let view = ui.mount(component(move |_| {
        div().auto_focus().on_key_down(move |event, cx| {
            if event.key == Key::Character('w') {
                let write = cx.clipboard().write_text_async("copied value");
                cx.spawn(move |_| write);
            } else if event.key == Key::Character('r') {
                let clipboard = cx.clipboard();
                cx.spawn(move |async_cx| async move {
                    if let Some(value) = clipboard.read_text().await? {
                        async_cx.set(pasted, value)?;
                    }
                    Ok(())
                });
            }
            Ok(())
        })
    }))?;
    accept(&mut ui, view, 200.0, 60.0)?;

    ui.dispatch_key(view, &key_down(Key::Character('r')))?;
    ui.poll_tasks(&std::task::Waker::noop().clone())?;
    assert_eq!(ui.context().read(pasted)?.as_str(), "hello clipboard");

    ui.dispatch_key(view, &key_down(Key::Character('w')))?;
    assert_eq!(backend.0.borrow().as_str(), "copied value");
    Ok(())
}

#[test]
fn caret_color_and_caret_width_apply_to_focused_caret_draw_command() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let input = ui.context().signal(TextInputState::new("abc"));
    let focus = FocusHandle::new();
    let custom_caret: Rgba = rgba(0xe11d48ff);
    let view = ui.mount(component(move |_| {
        div()
            .w(px(200.0))
            .h(px(40.0))
            .text_input(input)
            .track_focus(focus)
            .auto_focus()
            .child(text(input).caret_color(custom_caret).caret_width(px(3.0)))
    }))?;
    accept(&mut ui, view, 200.0, 40.0)?;

    let frame = ui.record_frame(view)?;
    let caret_fill = frame.draws().iter().find_map(|draw| match draw {
        Draw::Fill { fill, size, .. } if *fill == Fill::Solid(custom_caret) => Some(*size),
        _ => None,
    });
    let caret_size = caret_fill.expect("focused input should paint caret with custom caret_color");
    assert!((caret_size.width.get() - 3.0).abs() < 0.01);
    Ok(())
}

#[test]
fn composing_after_a_long_prefix_keeps_the_entire_label_and_document_offsets() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let prefix = "中文 ".repeat(800);
    let mut state = TextInputState::new(format!("{prefix}ABC"));
    state.select(TextSelection {
        anchor: prefix.len() + 2,
        head: prefix.len(),
    })?;
    let input = ui.context().signal(state);
    let view = ui.mount(component(move |_| {
        div().text_input(input).auto_focus().child(text(input))
    }))?;
    ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "ni".into(),
            selection: Some(TextSelection::caret(2)),
        }),
    )?;
    accept(&mut ui, view, 240.0, 80.0)?;
    let frame = ui.record_frame(view)?;
    let displayed = frame.draws().iter().find_map(|draw| match draw {
        Draw::Text { paragraph, .. } => Some(paragraph.text.as_str()),
        _ => None,
    });
    assert_eq!(displayed, Some(format!("{prefix}niC").as_str()));
    ui.dispatch_text_input(view, TextInputEvent::Commit("你".into()))?;
    let cx = ui.context();
    let state = cx.read(input)?;
    assert_eq!(state.text(), format!("{prefix}你C"));
    assert_eq!(
        state.selection(),
        TextSelection::caret(prefix.len() + "你".len())
    );
    Ok(())
}

#[test]
fn password_masking_preserves_utf8_text_pointer_hit_and_unmasked_preedit() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let mut initial = TextInputState::new("a😀b");
    assert!(initial.set_masked(true));
    assert!(!initial.set_masked(true));
    assert!(initial.is_masked());
    assert_eq!(initial.mask_char(), '•');
    let input = ui.context().signal(initial);
    let view = ui.mount(component(move |_| {
        div()
            .w(px(240.0))
            .h(px(40.0))
            .text_input(input)
            .auto_focus()
            .child(text(input).w_full())
    }))?;
    accept(&mut ui, view, 240.0, 40.0)?;

    let frame = ui.record_frame(view)?;
    let rendered = frame.draws().iter().find_map(|draw| match draw {
        Draw::Text { paragraph, .. } => Some(paragraph.text.clone()),
        _ => None,
    });
    assert_eq!(rendered.as_deref(), Some("•••"));
    assert_eq!(ui.context().read(input)?.text(), "a😀b");

    // Clicking at origin places caret at byte 0; clicking past the bullets places at byte "a😀b".len() = 6.
    ui.dispatch_pointer(view, PointerInput::Down(pointer_sample(0.5, 16.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(pointer_sample(0.5, 16.0), Primary))?;
    assert_eq!(
        ui.context().read(input)?.selection(),
        TextSelection::caret(0)
    );

    ui.dispatch_pointer(
        view,
        PointerInput::Down(pointer_sample(180.0, 16.0), Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Up(pointer_sample(180.0, 16.0), Primary))?;
    assert_eq!(
        ui.context().read(input)?.selection(),
        TextSelection::caret("a😀b".len())
    );

    // Preedit stays unmasked at the display insertion point and commits cleanly back to masked bullets.
    ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "ni".into(),
            selection: Some(TextSelection::caret(2)),
        }),
    )?;
    assert_eq!(
        ui.context().read(input)?.display_segments(),
        ["•••", "ni", ""]
    );
    ui.dispatch_text_input(view, TextInputEvent::Commit("你".into()))?;
    assert_eq!(ui.context().read(input)?.text(), "a😀b你");
    assert_eq!(
        ui.context().read(input)?.display_segments(),
        ["••••", "", ""]
    );
    Ok(())
}

#[test]
fn line_and_vertical_caret_navigation_work_across_multiline_lines() -> Result<()> {
    let mut state = TextInputState::new("alpha\nbeta gamma\nend");
    state.select(TextSelection::caret(10))?; // inside "beta gamma" at "beta |gamma"
    state.move_caret(CaretMove::LineStart);
    assert_eq!(state.selection(), TextSelection::caret(6));
    state.move_caret(CaretMove::LineEnd);
    assert_eq!(state.selection(), TextSelection::caret(16));

    let mut ui = Ui::with_font(FONT.to_vec())?;
    let initial = TextInputState::new("123456\nab\n123456");
    let memo = ui.context().signal(initial);
    let preferred_x = ui.context().signal(None::<f32>);
    let view = ui.mount(component(move |_| {
        div()
            .w(px(260.0))
            .h(px(120.0))
            .multiline_text_input(memo)
            .auto_focus()
            .child(text(memo).w_full())
            .on_key_down(move |event, cx| {
                let delta = if event.key == Key::Named(NamedKey::ArrowUp) {
                    Some(-1)
                } else if event.key == Key::Named(NamedKey::ArrowDown) {
                    Some(1)
                } else {
                    None
                };
                if let Some(delta) = delta {
                    let prev = *cx.read(preferred_x)?;
                    let next = cx.move_caret_vertical(memo, delta, event.modifiers.shift, prev)?;
                    if let Some(next_x) = next {
                        cx.set(preferred_x, Some(next_x))?;
                    }
                    cx.prevent_default();
                }
                Ok(())
            })
    }))?;
    // Start at end of first line ("123456|", offset 6).
    ui.context()
        .update_in_place(memo, |s| s.select(TextSelection::caret(6)))??;
    accept(&mut ui, view, 260.0, 120.0)?;

    // Move down to short middle line ("ab", offsets 7..=9): clamps to end of "ab" (offset 9) while keeping x!
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?;
    assert_eq!(
        ui.context().read(memo)?.selection(),
        TextSelection::caret(9)
    );
    accept(&mut ui, view, 260.0, 120.0)?;

    // Move down again with Shift held to bottom line ("123456", offsets 10..=16): restores preferred_x -> offset 16!
    let mut shift_down = key_down(Key::Named(NamedKey::ArrowDown));
    shift_down.modifiers.shift = true;
    ui.dispatch_key(view, &shift_down)?;
    assert_eq!(
        ui.context().read(memo)?.selection(),
        TextSelection {
            anchor: 9,
            head: 16
        }
    );
    Ok(())
}

#[test]
fn password_text_input_disables_ime_by_default_and_honors_reactive_toggle() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let secret = ui.context().signal(TextInputState::new("pw12"));
    let ime_allowed = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        div()
            .w(px(220.0))
            .h(px(40.0))
            .password_text_input(secret)
            .text_input_ime(ime_allowed)
            .auto_focus()
            .child(text(secret).w_full())
    }))?;
    accept(&mut ui, view, 220.0, 40.0)?;

    assert_eq!(ui.text_input_mode(view)?, Some(TextInputMode::Password));
    assert!(!ui.text_input_ime_enabled(view)?);
    assert!(!ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "ni".into(),
            selection: Some(TextSelection::caret(2)),
        }),
    )?);
    assert!(!ui.dispatch_text_input(
        view,
        TextInputEvent::DeleteSurrounding {
            before: 1,
            after: 0,
        },
    )?);
    assert_eq!(ui.context().read(secret)?.text(), "pw12");

    // Enabling IME reactively allows Preedit while keeping DeleteSurrounding blocked for Password.
    ui.context().set(ime_allowed, true)?;
    assert!(ui.text_input_ime_enabled(view)?);
    assert!(ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "ni".into(),
            selection: Some(TextSelection::caret(2)),
        }),
    )?);
    assert!(ui.context().read(secret)?.preedit().is_some());
    assert!(!ui.dispatch_text_input(
        view,
        TextInputEvent::DeleteSurrounding {
            before: 1,
            after: 0,
        },
    )?);
    Ok(())
}

#[test]
fn multiline_caret_auto_scrolls_on_enter_and_arrows_without_fighting_wheel_scroll() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let mut initial = TextInputState::new("L1\nL2\nL3");
    initial.select(TextSelection::caret(initial.text().len()))?;
    let memo = ui.context().signal(initial);
    let scroll_handle = ScrollHandle::new();
    let tracked = scroll_handle.clone();

    let view = ui.mount(component(move |_| {
        div()
            .w(px(220.0))
            .h(px(64.0))
            .overflow_y_scroll()
            .track_scroll(&tracked)
            .child(
                div()
                    .w_full()
                    .multiline_text_input(memo)
                    .auto_focus()
                    .on_key_down(move |event, cx| {
                        match event.key {
                            Key::Named(NamedKey::Enter) => {
                                cx.update_in_place(memo, |s| s.commit("\n"))?;
                            }
                            Key::Character(ch) => {
                                let mut buf = [0u8; 4];
                                let s = ch.encode_utf8(&mut buf);
                                cx.update_in_place(memo, |st| st.commit(s))?;
                            }
                            Key::Named(NamedKey::ArrowUp) => {
                                cx.move_caret_vertical(memo, -1, false, None)?;
                            }
                            _ => return Ok(()),
                        }
                        cx.prevent_default();
                        Ok(())
                    })
                    .child(
                        text(memo)
                            .w_full()
                            .text_size(px(14.0))
                            .line_height(px(20.0)),
                    ),
            )
    }))?;
    accept(&mut ui, view, 220.0, 64.0)?;

    // Three lines fit in 64px (60px total): starts at y = 0.
    let initial_metrics = scroll_handle.metrics().expect("scroll metrics");
    assert_eq!(initial_metrics.offset.y, px(0.0));
    assert_eq!(initial_metrics.max_offset.height, px(0.0));

    // Pressing Enter on the last line adds an empty trailing line and scrolls down on the same frame!
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    accept(&mut ui, view, 220.0, 64.0)?;
    let after_first_enter = scroll_handle.metrics().expect("after first enter");
    assert!(after_first_enter.max_offset.height > px(0.0));
    assert!(after_first_enter.offset.y > px(0.0));

    // Another Enter scrolls even further downward to reveal the new trailing empty line.
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    accept(&mut ui, view, 220.0, 64.0)?;
    let after_second_enter = scroll_handle.metrics().expect("after second enter");
    assert!(after_second_enter.offset.y > after_first_enter.offset.y);

    // Manual user scroll to the top must NOT snap back on subsequent layouts while caret/text don't change.
    scroll_handle.scroll_to_offset(Origin {
        x: px(0.0),
        y: px(0.0),
    })?;
    accept(&mut ui, view, 220.0, 64.0)?;
    assert_eq!(scroll_handle.metrics().unwrap().offset.y, px(0.0));
    accept(&mut ui, view, 220.0, 64.0)?;
    assert_eq!(scroll_handle.metrics().unwrap().offset.y, px(0.0));

    // Typing resumes auto-scroll and reveals the bottom caret immediately.
    ui.dispatch_key(view, &key_down(Key::Character('x')))?;
    accept(&mut ui, view, 220.0, 64.0)?;
    assert!(scroll_handle.metrics().unwrap().offset.y > px(0.0));

    // Moving caret back to the top line via ArrowUp reveals the top line cleanly.
    for _ in 0..4 {
        ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowUp)))?;
    }
    accept(&mut ui, view, 220.0, 64.0)?;
    assert_eq!(scroll_handle.metrics().unwrap().offset.y, px(0.0));
    Ok(())
}

#[test]
fn line_selection_at_selects_logical_lines_and_handles_crlf_and_empty_lines() -> Result<()> {
    let state = TextInputState::new("alpha\r\nbeta gamma\n\nomega");
    assert_eq!(
        state.line_selection_at(2),
        Some(TextSelection { anchor: 0, head: 5 })
    );
    // Inside "\r\n" right after "alpha\r" still belongs to the first line without including "\r\n".
    assert_eq!(
        state.line_selection_at(6),
        Some(TextSelection { anchor: 0, head: 5 })
    );
    // Line 2: "beta gamma" (bytes 7..17).
    assert_eq!(
        state.line_selection_at(12),
        Some(TextSelection {
            anchor: 7,
            head: 17
        })
    );
    // Empty line between two '\n's at byte 18 selects 18..18.
    assert_eq!(
        state.line_selection_at(18),
        Some(TextSelection {
            anchor: 18,
            head: 18
        })
    );
    // Final line: "omega" (bytes 19..24).
    assert_eq!(
        state.line_selection_at(24),
        Some(TextSelection {
            anchor: 19,
            head: 24
        })
    );
    // Non-char boundary rejects cleanly.
    let utf8 = TextInputState::new("你好\n世界");
    assert_eq!(utf8.line_selection_at(1), None);
    Ok(())
}
