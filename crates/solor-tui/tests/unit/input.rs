use super::*;
use event::{Event, KeyCode, KeyEvent, KeyModifiers};
use solor::{component, text::TextInputState};
use solor_widgets::TextInput;
use std::{cell::RefCell, collections::VecDeque};

const SIZE: WindowSize = WindowSize {
    columns: 40,
    rows: 3,
    width: 0,
    height: 0,
};

struct Ready(VecDeque<Event>);
impl Stream for Ready {
    type Item = io::Result<Event>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.0.pop_front().map(Ok))
    }
}

#[test]
fn consecutive_input_reaches_the_editor_once_before_submit() -> Result<()> {
    let edits = Rc::new(RefCell::new(Vec::new()));
    let changed = Rc::clone(&edits);
    let submitted = Rc::clone(&edits);
    let mut view = Tui::default().graphics(GraphicsProtocol::None).mount(
        Ui::new(),
        component(move |cx| {
            let state = cx.signal(TextInputState::default());
            TextInput::new(state)
                .auto_focus(true)
                .on_change(move |text, _| {
                    changed.borrow_mut().push(text.to_owned());
                    Ok(())
                })
                .on_submit(move |text, _| {
                    submitted.borrow_mut().push(format!("submit {text}"));
                    Ok(())
                })
        }),
    )?;
    let keys = "你好，世界"
        .chars()
        .map(KeyCode::Char)
        .chain([KeyCode::Enter])
        .map(|key| Event::Key(KeyEvent::new(key, KeyModifiers::NONE)))
        .collect();
    view.run_events(
        &mut Vec::new(),
        Ready(keys),
        SIZE,
        None,
        &mut RunState::new(),
    )?;
    assert_eq!(&*edits.borrow(), &["你好，世界", "submit 你好，世界"]);

    edits.borrow_mut().clear();
    view.events(
        "中文"
            .chars()
            .map(KeyCode::Char)
            .chain([KeyCode::Enter])
            .map(|code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE))),
    )?;
    assert_eq!(
        &*edits.borrow(),
        &["你好，世界中文", "submit 你好，世界中文"]
    );
    Ok(())
}

fn ctrl(ch: char) -> Event {
    Event::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL))
}

#[test]
fn input_filter_can_override_quit_and_receive_paste_outside_an_editor() -> Result<()> {
    use solor::{div, keyboard::Key, text::TextInputEvent};
    let mut ui = Ui::new();
    let pasted = ui.context().signal(String::new());
    let keys = ui.context().signal(Vec::new());
    let mut view = Tui::default()
        .on_input(move |event, cx| match event {
            WindowEvent::Key(k) => Ok(k.modifiers.control && k.key == Key::Character('c')),
            WindowEvent::TextInput(TextInputEvent::Commit(s)) => {
                cx.set(pasted, s.clone())?;
                Ok(true)
            }
            _ => Ok(false),
        })
        .mount(
            ui,
            component(move |_| {
                div()
                    .focusable()
                    .auto_focus()
                    .on_key_down(move |k, cx| {
                        if k.key == Key::Character('r') {
                            cx.prevent_default();
                        }
                        cx.update(keys, |v| v.push(k.key.clone()))
                    })
                    .on_key_up(move |k, cx| cx.update(keys, |v| v.push(k.key.clone())))
            }),
        )?;
    view.run_events(
        &mut Vec::new(),
        Ready([ctrl('c'), Event::Paste("one\ntwo".into())].into()),
        SIZE,
        None,
        &mut RunState::new(),
    )?;
    assert!(view.is_open());
    assert_eq!(view.context().read(pasted)?.as_str(), "one\ntwo");
    assert!(view.context().read(keys)?.is_empty());
    assert!(!view.event(ctrl('k'))?);
    assert!(view.event(ctrl('r'))?);
    assert_eq!(view.context().read(keys)?.len(), 4);
    Ok(())
}

#[test]
fn reported_keys_preserve_chords_until_the_terminal_releases_them() -> Result<()> {
    use event::{KeyEventKind::*, ModifierKeyCode};
    use solor::{
        div,
        keyboard::{Key, KeyState, NamedKey, PhysicalKey},
    };
    let seen = Rc::new(RefCell::new(Vec::new()));
    let down = seen.clone();
    let up = seen.clone();
    let mut view = Tui::default()
        .keyboard_mode(KeyboardMode::ReportEvents)
        .mount(
            Ui::new(),
            component(move |_| {
                div()
                    .focusable()
                    .auto_focus()
                    .on_key_down(move |event, _| {
                        down.borrow_mut().push(event.clone());
                        Ok(())
                    })
                    .on_key_up(move |event, _| {
                        up.borrow_mut().push(event.clone());
                        Ok(())
                    })
            }),
        )?;
    let ctrl = KeyCode::Modifier(ModifierKeyCode::RightControl);
    let w = KeyCode::Char('w');
    let events = [
        (ctrl, Press),
        (w, Press),
        (w, Repeat),
        (w, Release),
        (ctrl, Release),
    ]
    .map(|(code, kind)| Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::CONTROL, kind)));
    let mut out = Vec::new();
    view.run_events(
        &mut out,
        Ready(events.into()),
        SIZE,
        None,
        &mut RunState::new(),
    )?;
    view.finish(&mut out)?;
    let output = String::from_utf8(out)?;
    assert_eq!(output.matches("\x1b[>15u").count(), 1);
    assert_eq!(output.matches("\x1b[<1u").count(), 1);
    let seen = seen.borrow();
    let ctrl = Key::Named(NamedKey::Control);
    let w = Key::Character('w');
    assert_eq!(
        seen.iter()
            .map(|e| (&e.key, e.state, e.repeat))
            .collect::<Vec<_>>(),
        [
            (&ctrl, KeyState::Down, false),
            (&w, KeyState::Down, false),
            (&w, KeyState::Down, true),
            (&w, KeyState::Up, false),
            (&ctrl, KeyState::Up, false),
        ]
    );
    assert_eq!(seen[0].physical_key, PhysicalKey::ControlRight);
    assert_eq!(seen[4].physical_key, PhysicalKey::ControlRight);
    Ok(())
}

#[test]
fn guarded_quit_keeps_the_prompt_active_until_the_app_confirms() -> Result<()> {
    use solor::div;
    let mut tui = Tui::default().inline(1).graphics(GraphicsProtocol::None);
    let output = tui.inline_output(2)?;
    let mut inline = Inline::take_from(&mut tui).unwrap();
    inline.area = Some(TerminalArea::new(0, 0, SIZE.columns, 1));
    let mut view = tui.mount_with(Ui::new(), |window| {
        let prompt = output.clone();
        window.set_close_guard(move || {
            prompt.try_send("Save changes?").unwrap();
            false
        });
        component(move |_| {
            div().focusable().auto_focus().on_key_down(move |_, _| {
                output.try_send("Saved")?;
                window.close();
                Ok(())
            })
        })
    })?;
    let mut out = Vec::new();
    let events = Ready([ctrl('c'), ctrl('s'), ctrl('c')].into());
    view.run_events(
        &mut out,
        events,
        SIZE,
        Some(&mut inline),
        &mut RunState::new(),
    )?;
    let rendered = String::from_utf8(out)?;
    let (before, after) = rendered.split_once("Saved\r\n").unwrap();
    assert!(before.contains("Save changes?\r\n") && !after.contains("Save changes?"));
    assert!(!view.is_open());
    Ok(())
}

#[test]
fn bottom_inline_view_reserves_fresh_lines_and_tracks_the_cursor_on_resize() -> Result<()> {
    let mut tui = Tui::default()
        .inline(2)
        .cursor_reports(false)
        .graphics(GraphicsProtocol::None);
    let mut inline = Inline::take_from(&mut tui).unwrap();
    let mut out = Vec::new();
    inline.reserve(&mut out, &SIZE, 0)?;
    assert_eq!(out, b"\x1b[3;1H\r\n\r\n");
    let mut view = tui.mount(Ui::new(), component(|_| solor::div()))?;
    view.set_cursor(&mut out, Cursor::at(2, 10))?;
    view.run_events(
        &mut out,
        Ready([Event::Resize(30, 6)].into()),
        SIZE,
        Some(&mut inline),
        &mut RunState::new(),
    )?;
    assert_eq!(view.area, Some(TerminalArea::new(0, 4, 30, 2)));
    let rendered = String::from_utf8(out)?;
    let (_, resize) = rendered.split_once("\x1b[3;3H").unwrap();
    assert!(resize.contains("\x1b[1A\x1b[2K"));
    assert!(resize.ends_with("\x1b[6;3H\x1b[?25h"));
    Ok(())
}

#[test]
fn inline_messages_wrap_above_the_prompt_and_keep_its_cursor() -> Result<()> {
    use solor::{Styled, div, text};
    let mut tui = Tui::default()
        .inline(2)
        .graphics(GraphicsProtocol::None)
        .synchronized_updates(true);
    let output = tui.inline_output(2)?;
    let mut inline = Inline::take_from(&mut tui).unwrap();
    inline.area = Some(TerminalArea::new(0, 0, 6, 2));
    let mut view = tui.mount(
        Ui::new(),
        component(move |_| {
            div()
                .w_full()
                .h_full()
                .focusable()
                .auto_focus()
                .child(text("run"))
                .on_key_down(move |_, _| {
                    output.try_send("12345中文\r\n")?;
                    output.try_send("a\tb\n\x1b[2J")?;
                    Ok(())
                })
        }),
    )?;
    let mut out = Vec::new();
    view.set_cursor(&mut out, Cursor::at(3, 0))?;
    let size = WindowSize {
        columns: 6,
        rows: 5,
        ..SIZE
    };
    let events = Ready([ctrl('r')].into());
    view.run_events(
        &mut out,
        events,
        size,
        Some(&mut inline),
        &mut RunState::new(),
    )?;
    let rendered = String::from_utf8(out)?;
    let (first, update) = rendered.split_once("\x1b[?2026l\x1b[?2026h").unwrap();
    assert!(first.contains("run"));
    let (before, after) = update
        .split_once("12345\r\n中文\r\na   b\r\n?[2J\r\n")
        .unwrap();
    assert!(before.contains("\x1b[2K") && after.contains("run"));
    assert!(after.ends_with("\x1b[4;4H\x1b[?25h\x1b[?2026l"));
    assert_eq!(rendered.matches("\x1b[?2026h").count(), 2);
    Ok(())
}

#[test]
fn releasing_mouse_capture_cancels_a_drag_before_the_next_press() -> Result<()> {
    use event::{
        MouseButton::Left,
        MouseEvent,
        MouseEventKind::{Down, Up},
    };
    use solor::{Styled, div, keyboard::Key};
    let mut ui = Ui::new();
    let actions = ui.context().signal(Vec::new());
    let mut view = Tui::default().mount_inner(
        ui,
        move |window| {
            component(move |_| {
                div()
                    .w_full()
                    .h_full()
                    .focusable()
                    .auto_focus()
                    .on_key_down(move |key, _| {
                        window.set_mouse_capture(key.key == Key::Character('m'))
                    })
                    .on_pointer_down(move |_, cx| {
                        cx.capture_pointer();
                        cx.update(actions, |v| v.push("down"))
                    })
                    .on_pointer_cancel(move |_, cx| cx.update(actions, |v| v.push("cancel")))
                    .on_pointer_up(move |_, cx| cx.update(actions, |v| v.push("up")))
            })
        },
        true,
    )?;
    let mouse = |kind| {
        Event::Mouse(MouseEvent {
            kind,
            column: 1,
            row: 0,
            modifiers: KeyModifiers::NONE,
        })
    };
    let events = [
        mouse(Down(Left)),
        ctrl('n'),
        mouse(Up(Left)),
        mouse(Down(Left)),
        ctrl('m'),
        mouse(Down(Left)),
        mouse(Up(Left)),
    ];
    view.run_events(
        &mut Vec::new(),
        Ready(events.into()),
        SIZE,
        None,
        &mut RunState::new(),
    )?;
    assert_eq!(
        view.context().read(actions)?.as_slice(),
        ["down", "cancel", "down", "up"]
    );
    Ok(())
}

#[test]
fn drag_copies_wide_cells_with_the_selected_background() -> Result<()> {
    use event::{
        MouseButton::Left,
        MouseEvent,
        MouseEventKind::{Down, Drag, Up},
    };
    use solor::{Styled, div, rgb, text};
    for (padding, offset) in [(0., 0u16), (4., 1)] {
        let mut view = Tui::default().graphics(GraphicsProtocol::Kitty).mount(
            Ui::new(),
            component(move |_| {
                div()
                    .w_full()
                    .h_full()
                    .p(px(padding))
                    .bg(rgb(0x102030))
                    .text_color(rgb(0xf0e0d0))
                    .child(
                        text("AB中文EF")
                            .selectable(true)
                            .selection_color(rgb(0x345678)),
                    )
            }),
        )?;
        let mouse = |kind, column: u16| {
            Event::Mouse(MouseEvent {
                kind,
                column: column + offset,
                row: 0,
                modifiers: KeyModifiers::NONE,
            })
        };
        let events = [
            mouse(Down(Left), 1),
            mouse(Drag(Left), 2),
            mouse(Up(Left), 2),
            ctrl('c'),
            mouse(Down(Left), 6),
            mouse(Drag(Left), 5),
            mouse(Up(Left), 5),
            ctrl('c'),
            ctrl('a'),
            ctrl('c'),
        ];
        let mut bytes = Vec::new();
        view.run_events(
            &mut bytes,
            Ready(events.into()),
            SIZE,
            None,
            &mut RunState::new(),
        )?;
        let output = String::from_utf8(bytes)?;
        assert!(
            output.contains("38;2;240;224;208;48;2;16;32;48mAB中"),
            "{output:?}"
        );
        assert!(
            output.contains("38;2;240;224;208;48;2;52;86;120mB中"),
            "{output:?}"
        );
        for text in ["B中", "文E", "AB中文EF"] {
            use base64::{Engine, engine::general_purpose::STANDARD};
            assert!(
                output.contains(&format!("\x1b]52;c;{}\x1b\\", STANDARD.encode(text))),
                "{output:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn editor_copies_and_pastes_before_quitting_with_an_empty_selection() -> Result<()> {
    let mut view = Tui::default().mount(
        Ui::new(),
        component(|cx| TextInput::new(cx.signal(TextInputState::new("a中"))).auto_focus(true)),
    )?;
    let events = [
        ctrl('a'),
        ctrl('c'),
        Event::Key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE)),
        ctrl('v'),
        ctrl('c'),
        Event::Paste("extra".into()),
    ];
    view.run_events(
        &mut Vec::new(),
        Ready(events.into()),
        SIZE,
        None,
        &mut RunState::new(),
    )?;
    let session = view.window.text_input_session().unwrap();
    assert_eq!(
        view.window.text_input_state(session)?.unwrap().text(),
        "a中a中"
    );
    Ok(())
}

#[test]
fn modal_keys_reach_the_focused_view_until_the_chosen_exit_key() -> Result<()> {
    use solor::{div, keyboard::Key};
    let seen = Rc::new(RefCell::new(Vec::new()));
    let keys = seen.clone();
    let mut view = Tui::default()
        .keyboard_mode(KeyboardMode::EscapePrefix)
        .quit_key(KeyCode::F(10), KeyModifiers::NONE)
        .mount(
            Ui::new(),
            component(move |_| {
                div().focusable().auto_focus().on_key_down(move |event, _| {
                    keys.borrow_mut().push((
                        event.key.clone(),
                        event.modifiers.control,
                        event.modifiers.alt,
                    ));
                    Ok(())
                })
            }),
        )?;
    let events = [
        ctrl('c'),
        Event::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT)),
        Event::Key(KeyEvent::new(KeyCode::F(10), KeyModifiers::NONE)),
        ctrl('r'),
    ];
    view.run_events(
        &mut Vec::new(),
        Ready(events.into()),
        SIZE,
        None,
        &mut RunState::new(),
    )?;
    assert_eq!(
        &*seen.borrow(),
        &[
            (Key::Character('c'), true, false),
            (Key::Escape, false, false),
            (Key::Character('j'), false, false),
        ]
    );
    Ok(())
}

#[test]
fn editor_handles_ctrl_c_and_continues_receiving_commands() -> Result<()> {
    use solor::{div, keyboard::Key};
    let seen = Rc::new(RefCell::new(Vec::new()));
    let commands = seen.clone();
    let mut view = Tui::default().without_quit_key().mount(
        Ui::new(),
        component(move |_| {
            div().focusable().auto_focus().on_key_down(move |event, _| {
                if event.modifiers.control {
                    commands.borrow_mut().push(event.key.clone());
                }
                Ok(())
            })
        }),
    )?;
    view.run_events(
        &mut Vec::new(),
        Ready([ctrl('c'), ctrl('r')].into()),
        SIZE,
        None,
        &mut RunState::new(),
    )?;
    assert_eq!(&*seen.borrow(), &[Key::Character('c'), Key::Character('r')]);
    Ok(())
}

#[test]
fn modal_commands_survive_input_batching_without_splitting_paste() -> Result<()> {
    use solor::{keyboard::Key, text::TextInputEvent};
    for delivery in ["split", "batch", "managed"] {
        let mut ui = Ui::new();
        let state = ui.context().signal(TextInputState::default());
        let pasted = ui.context().signal(Vec::new());
        let mut inserting = false;
        let mut view = Tui::default()
            .graphics(GraphicsProtocol::None)
            .separate_keys(|ch| ch == 'i')
            .on_input(move |event, cx| match event {
                WindowEvent::Key(key) if !inserting => {
                    inserting = key.key == Key::Character('i');
                    Ok(true)
                }
                WindowEvent::Key(key) => {
                    assert!(
                        matches!(key.key, Key::Character('x' | 'i'))
                            || key.key == Key::Text("中文".into())
                    );
                    Ok(false)
                }
                WindowEvent::TextInput(TextInputEvent::Commit(text)) => {
                    cx.update(pasted, |items| items.push(text.clone()))?;
                    Ok(false)
                }
                _ => Ok(false),
            })
            .mount(
                ui,
                component(move |_| TextInput::new(state).auto_focus(true)),
            )?;
        view.draw_sized(&mut Vec::new(), &SIZE)?;
        let key = |ch| Event::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        let keys = [key('i'), key('x')];
        match delivery {
            "managed" => view.run_events(
                &mut Vec::new(),
                Ready(keys.into()),
                SIZE,
                None,
                &mut RunState::new(),
            )?,
            "batch" => {
                view.events(keys)?;
            }
            _ => {
                for event in keys {
                    view.event(event)?;
                }
            }
        }
        assert_eq!(view.context().read(state)?.text(), "x", "{delivery}");
        view.events([key('中'), key('文'), key('i'), Event::Paste("ix".into())])?;
        assert_eq!(view.context().read(state)?.text(), "x中文iix");
        assert_eq!(view.context().read(pasted)?.as_slice(), &["ix"]);
    }
    Ok(())
}
