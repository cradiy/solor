//! Exercise shared widgets, terminal cell layout and Kitty protocol interoperability.
use anyhow::Result;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use lune_kitty_graphics::{Decoder, ImageChange, ImageStore};
use solor::{
    ImageAsset, SharedString, Styled, Ui, component, div, image, px, text, text::TextInputState,
};
use solor_tui::{GraphicsProtocol, TerminalArea, Tui, WindowSize, cols, rows};
use solor_widgets::{Button, TextInput};

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

#[test]
fn mounted_widgets_edit_and_activate_from_terminal_input() -> Result<()> {
    let mut view = Tui::default().mount(
        Ui::new(),
        component(|cx| {
            let state = cx.signal(TextInputState::new(""));
            let message = cx.signal(SharedString::from("Waiting"));
            let editor = TextInput::new(state).placeholder("Draft").auto_focus(true);
            let apply = Button::new("Apply").on_press(move |cx| {
                let next = SharedString::from(cx.read(state)?.text().to_owned());
                cx.set(message, next)?;
                Ok(())
            });
            div()
                .w_full()
                .h_full()
                .flex_col()
                .child(div().flex_row().items_center().child(editor).child(apply))
                .child(text(message))
        }),
    )?;
    let mut buf = Vec::new();
    view.draw(&mut buf, 60, 2)?;
    let out = String::from_utf8(buf)?;
    assert!(out.contains("Apply") && out.contains("Waiting"), "{out:?}");
    assert!(view.event(key(KeyCode::Char('你')))?);
    assert!(view.event(Event::Paste("bc".to_string()))?);
    assert!(view.event(key(KeyCode::Tab))?);
    view.draw(&mut Vec::new(), 60, 2)?;
    view.event(key(KeyCode::Enter))?;
    let mut buf = Vec::new();
    view.draw(&mut buf, 60, 2)?;
    let out = String::from_utf8(buf)?;
    assert!(out.contains("你") && out.contains("bc"), "{out:?}");
    Ok(())
}

#[test]
fn standalone_icons_use_cell_width_and_inherit_the_foreground() -> Result<()> {
    use solor::rgb;
    use solor_widgets::{BuiltinIcon, IconSource, icon};

    let mut view = Tui::default().graphics(GraphicsProtocol::None).mount(
        Ui::new(),
        component(|cx| {
            let size = cx.signal(px(48.));
            div()
                .flex_row()
                .text_color(rgb(0x8cd49c))
                .child(icon(BuiltinIcon::SidebarLeft).size(size))
                .child(icon("search.svg").cell_glyph("/"))
                .child(icon(IconSource::svg("add.svg").cell_glyph("+")).size(size))
                .child(text("A"))
        }),
    )?;
    let frame = view.draw_cells(16, 1)?;
    let row = frame.rows().next().unwrap();
    for (cell, expected) in row.iter().zip(["◧", "/", "+", "A"]) {
        assert_eq!(cell.text(), expected);
        assert_eq!(cell.style().fg, Some(rgb(0x8cd49c)));
    }
    Ok(())
}

#[test]
fn icon_buttons_show_their_state_and_accept_clicks_on_the_glyph() -> Result<()> {
    use crossterm::event::{
        MouseButton::Left,
        MouseEvent,
        MouseEventKind::{Down, Up},
    };
    use solor::rgb;
    use solor_widgets::{BuiltinIcon, IconSource};

    for protocol in [GraphicsProtocol::None, GraphicsProtocol::Kitty] {
        let mut view = Tui::default().graphics(protocol).mount(
            Ui::new(),
            component(|cx| {
                let tint = cx.signal(rgb(0x2266cc));
                let add = Button::new("")
                    .icon(BuiltinIcon::Plus)
                    .style_with_cx(move |style, _, cx| {
                        style.icon_color = *cx.read(tint)?;
                        Ok(())
                    })
                    .on_press(move |cx| cx.set(tint, rgb(0x888888)));
                let save = Button::new("Save").icon(IconSource::svg("save.svg").cell_glyph("↓"));
                div().flex_row().items_center().child(add).child(save)
            }),
        )?;
        let frame = view.draw_cells(32, 1)?;
        let row = frame.rows().next().unwrap();
        let column = row
            .iter()
            .position(|cell| cell.text() == "+")
            .expect("plus icon");
        assert_eq!(row[column].style().fg, Some(rgb(0x2266cc)));
        assert!(row.iter().any(|cell| cell.text() == "↓"));
        for kind in [Down(Left), Up(Left)] {
            view.event(Event::Mouse(MouseEvent {
                kind,
                column: column as u16,
                row: 0,
                modifiers: KeyModifiers::NONE,
            }))?;
        }
        let frame = view.draw_cells(32, 1)?;
        let icon = &frame.rows().next().unwrap()[column];
        assert_eq!(icon.text(), "+");
        assert_eq!(icon.style().fg, Some(rgb(0x888888)));
    }
    Ok(())
}

#[test]
fn terminal_wraps_graphemes_and_filters_control_sequences() -> Result<()> {
    let mut view = Tui::default().mount(
        Ui::new(),
        component(|_| {
            div()
                .w_full()
                .h_full()
                .flex_col()
                .child(text("A中文e\u{301}").w(px(24.)))
                .child(text("\x1b]52;c;test\x07"))
        }),
    )?;
    let mut buf = Vec::new();
    view.draw(&mut buf, 32, 8)?;
    let out = String::from_utf8(buf)?;
    assert!(
        out.contains("A中") && out.contains("文") && out.contains("e\u{301}"),
        "{out:?}"
    );
    assert!(!out.contains("\x1b]") && !out.contains('\x07'));
    let mut same = Vec::new();
    view.draw(&mut same, 32, 8)?;
    assert!(same.is_empty());
    Ok(())
}

#[test]
fn interrupted_synchronized_frame_releases_the_terminal_and_repaints() -> Result<()> {
    use std::io::{self, Write};

    #[derive(Default)]
    struct InterruptedFrame {
        bytes: Vec<u8>,
        failed: bool,
    }
    impl Write for InterruptedFrame {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if !self.failed && self.bytes.ends_with(b"\x1b[?2026h") {
                self.failed = true;
                return Err(io::Error::other("interrupted frame"));
            }
            self.bytes.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut view = Tui::default()
        .synchronized_updates(true)
        .mount(Ui::new(), component(|_| text("Ready")))?;
    let mut out = InterruptedFrame::default();
    assert!(view.draw(&mut out, 10, 2).is_err());
    assert!(out.bytes.ends_with(b"\x1b[?2026l"));
    out.bytes.clear();
    view.draw(&mut out, 10, 2)?;
    assert!(std::str::from_utf8(&out.bytes)?.contains("Ready"));
    out.bytes.clear();
    view.draw(&mut out, 10, 2)?;
    assert!(out.bytes.is_empty());
    Ok(())
}

#[test]
fn lune_decodes_chunked_rgba_and_reuses_pixels_on_resize() -> Result<()> {
    let image_data = ImageAsset::from_rgba8(64, 32, [255, 0, 0, 128].repeat(64 * 32))?;
    let mut view = Tui::default()
        .detect_graphics(|| GraphicsProtocol::Kitty)
        .mount(
            Ui::new(),
            component(move |_| {
                div()
                    .w_full()
                    .h_full()
                    .child(image(image_data.clone()).w_full().h_full())
            }),
        )?;
    let mut store = ImageStore::new(1024 * 1024, 4);
    let mut decoder = Decoder::default();
    let mut id = None;
    for (cols, lost) in [(8, false), (6, false), (6, true)] {
        if lost {
            store.clear();
            view.invalidate();
            id = None;
        } else if id.is_some() {
            view.event(Event::Resize(cols, 2))?;
        }
        let mut buf = Vec::new();
        view.draw(&mut buf, cols, 2)?;
        let out = String::from_utf8(buf)?;
        if out.contains("\x1b[2J") {
            store.clear();
        }
        let mut placed = None;
        let mut chunks = 0;
        for part in out.split("\x1b_").skip(1) {
            let command = part.split_once("\x1b\\").unwrap().0;
            decoder.start();
            decoder.push(command.as_bytes());
            let cmd = decoder.finish().unwrap().unwrap();
            if !cmd.encoded_payload().unwrap().is_empty() {
                chunks += 1;
            }
            store.receive(cmd, |change| {
                if let ImageChange::Place { placement, .. } = change {
                    placed = Some(placement);
                }
                Ok(())
            });
        }
        let placed = placed.expect("Kitty placement");
        assert_eq!(placed.cells, [u32::from(cols), 2]);
        assert!(placed.keep_cursor);
        if let Some(previous) = id {
            assert_eq!(previous, placed.image);
            assert_eq!(chunks, 0);
        } else {
            assert!(chunks > 1);
            id = Some(placed.image);
        }
        let image = store.get(placed.image.id()).unwrap();
        assert_eq!(image.dimensions(), (64, 32));
        assert_eq!(
            &image.pixels(&mut Vec::new()).unwrap()[..4],
            &[255, 0, 0, 128]
        );
    }
    Ok(())
}

#[test]
fn shaped_text_keeps_source_carets_and_cell_boundaries() -> Result<()> {
    use solor::{
        layout::Query,
        style::{TextAttributes, Typography, WhiteSpace},
    };
    Tui::default().mount(
        Ui::new(),
        component(|cx| {
            let cell = cx.text_cell_size().unwrap();
            for width in [4., 6.] {
                let paragraph = cx
                    .shape_text(
                        "Base camp",
                        &Default::default(),
                        Query::Exact(cell.width * width),
                    )
                    .unwrap();
                assert_eq!(paragraph.lines.len(), 2);
                let caret = paragraph.caret_bounds(5, px(1.)).unwrap();
                assert_eq!((caret.origin.x, caret.origin.y), (px(0.), cell.height));
                assert_eq!(paragraph.closest_caret(caret.origin), Some(5));
            }
            let style = Typography {
                attributes: Some(
                    TextAttributes {
                        white_space: Some(WhiteSpace::Pre),
                        ..Default::default()
                    }
                    .into(),
                ),
                ..Default::default()
            };
            let paragraph = cx.shape_text("A\t界\nB", &style, Query::Natural).unwrap();
            let caret = paragraph.caret_bounds(2, px(1.)).unwrap();
            assert_eq!(caret.origin.x, cell.width * 4.);
            assert_eq!(paragraph.closest_caret(caret.origin), Some(2));
            div()
        }),
    )?;
    Ok(())
}

#[test]
fn preformatted_rows_match_selectable_text_across_resizes() -> Result<()> {
    use solor::style::WhiteSpace;
    const SAMPLE: &str = "A\te\u{301}文\n\n\u{1f469}\u{200d}\u{1f4bb}\tB\n界\tend\nA\u{3000}B";
    fn render(selectable: bool) -> Result<Vec<u8>> {
        let mut view = Tui::default().graphics(GraphicsProtocol::None).mount(
            Ui::new(),
            component(move |_| {
                text(SAMPLE)
                    .w_full()
                    .white_space(WhiteSpace::Pre)
                    .text_center()
                    .selectable(selectable)
            }),
        )?;
        let mut buf = Vec::new();
        for cols in [16, 6, 25] {
            view.draw(&mut buf, cols, 5)?;
        }
        Ok(buf)
    }
    let rows = render(false)?;
    let output = std::str::from_utf8(&rows)?;
    assert!(output.contains("e\u{301}文"));
    assert!(output.contains("A\u{3000}B"));
    assert_eq!(rows, render(true)?);
    Ok(())
}

#[test]
fn edited_wrapped_rows_match_fresh_cells_and_selection_geometry() -> Result<()> {
    use solor::{TextSelectionHandle, style::WhiteSpace};
    const SHORT: &str = "heading\n界\tend of line\n";
    const LONG: &str = "heading\n\nmore words to wrap\n界\tend of line\n";
    const MERGED: &str = "heading\n\nmore words to wrap界\tend of line\n";
    const EDITED: &str = "heading\n\nmore words to wrap甲\tend of line\n";
    let mount = |initial: &'static str| -> Result<_> {
        let handle = TextSelectionHandle::new();
        let selection = handle.clone();
        let view = Tui::default().graphics(GraphicsProtocol::None).mount(
            Ui::new(),
            component(move |cx| {
                let value = cx.signal(SharedString::from(initial));
                div()
                    .focusable()
                    .auto_focus()
                    .on_key_down(move |key, cx| {
                        let next = match key.key {
                            solor::keyboard::Key::ArrowDown => LONG,
                            solor::keyboard::Key::ArrowRight => MERGED,
                            solor::keyboard::Key::ArrowLeft => EDITED,
                            _ => SHORT,
                        };
                        cx.set(value, SharedString::from(next))
                    })
                    .child(
                        text(value)
                            .w_full()
                            .white_space(WhiteSpace::PreWrap)
                            .selection_handle(&selection),
                    )
            }),
        )?;
        Ok((view, handle))
    };
    let (mut view, handle) = mount(SHORT)?;
    view.draw(&mut Vec::new(), 8, 16)?;
    for (code, value, cols) in [
        (KeyCode::Down, LONG, 8),
        (KeyCode::Right, MERGED, 8),
        (KeyCode::Left, EDITED, 8),
        (KeyCode::Right, MERGED, 8),
        (KeyCode::Down, LONG, 8),
        (KeyCode::Up, SHORT, 8),
        (KeyCode::Down, LONG, 12),
    ] {
        view.event(key(code))?;
        view.invalidate();
        let mut cells = Vec::new();
        view.draw(&mut cells, cols, 16)?;
        let (mut fresh, reference) = mount(value)?;
        let mut expected = Vec::new();
        fresh.draw(&mut expected, cols, 16)?;
        assert_eq!(cells, expected);
        let start = value.find("end").unwrap();
        let range = start..start + 3;
        let geometry = reference.range_geometry(range.clone()).unwrap();
        assert!(!geometry.is_empty());
        assert_eq!(handle.range_geometry(range).unwrap(), geometry);
    }
    Ok(())
}

#[test]
fn terminal_elides_paths_and_clamped_labels_on_grapheme_boundaries() -> Result<()> {
    let mut view = Tui::default().mount(
        Ui::new(),
        component(|_| {
            div()
                .w_full()
                .h_full()
                .flex_col()
                .child(
                    text("red/green.txt")
                        .w(px(48.))
                        .whitespace_nowrap()
                        .text_ellipsis_start(),
                )
                .child(
                    text("e\u{301}bcdefgh.中")
                        .w(px(56.))
                        .whitespace_nowrap()
                        .text_ellipsis_middle(),
                )
                .child(
                    text("Base camp")
                        .w(px(48.))
                        .whitespace_normal()
                        .line_clamp(std::num::NonZeroUsize::MIN)
                        .text_ellipsis(),
                )
        }),
    )?;
    let mut buf = Vec::new();
    view.draw(&mut buf, 30, 8)?;
    let out = String::from_utf8(buf)?;
    for label in ["…n.txt", "e\u{301}bc….中", "Base…"] {
        assert!(out.contains(label), "{label}: {out:?}");
    }
    Ok(())
}

#[test]
fn the_cell_caret_stays_inside_a_scrolled_edit() -> Result<()> {
    let mut view = Tui::default().mount(
        Ui::new(),
        component(|cx| {
            let state = cx.signal(TextInputState::new(""));
            div().w_full().text_input(state).auto_focus().child(
                text(state)
                    .w_full()
                    .white_space(solor::style::WhiteSpace::Pre),
            )
        }),
    )?;
    view.draw(&mut Vec::new(), 8, 2)?;
    view.event(Event::Paste("0123456789abcdefghijklmnopqrstuvwxyz".into()))?;
    let mut buf = Vec::new();
    view.draw(&mut buf, 8, 2)?;
    let out = String::from_utf8(buf)?;
    assert!(
        out.contains("tuvwxyz") && out.ends_with("\x1b[1;8H"),
        "{out:?}"
    );
    Ok(())
}

#[test]
fn kitty_placements_leave_ime_at_the_input_caret() -> Result<()> {
    let size = solor_tui::WindowSize {
        columns: 60,
        rows: 20,
        width: 900,
        height: 480,
    };
    for canvas in [false, true] {
        let tui = Tui::default().graphics(GraphicsProtocol::Kitty);
        let tui = if canvas { tui.canvas_mode() } else { tui };
        let icon = ImageAsset::from_rgba8(2, 2, [255; 16].to_vec())?;
        let mut view = tui.mount(
            Ui::new(),
            component(move |cx| {
                let state = cx.signal(TextInputState::new(""));
                div()
                    .w_full()
                    .flex_col()
                    .child(image(icon.clone()).size(px(32.)))
                    .child(
                        div()
                            .ml(px(40.))
                            .w(px(280.))
                            .text_input(state)
                            .auto_focus()
                            .child(
                                text(state)
                                    .w_full()
                                    .white_space(solor::style::WhiteSpace::Pre),
                            ),
                    )
            }),
        )?;
        let mut buf = Vec::new();
        view.draw_sized(&mut buf, &size)?;
        let out = std::str::from_utf8(&buf)?;
        let end = out.rsplit_once("\x1b\\").unwrap().1;
        if canvas {
            assert_eq!(end, "\x1b[3;5H\x1b[?25h");
        } else {
            assert_eq!(end, "\x1b[3;6H\x1b[?25h");
        }
        buf.clear();
        view.event(Event::Paste("你".into()))?;
        view.draw_sized(&mut buf, &size)?;
        let out = std::str::from_utf8(&buf)?;
        if canvas {
            let end = out.rsplit_once("\x1b\\").unwrap().1;
            assert!(end.starts_with("\x1b[3;") && end.ends_with('H'), "{end:?}");
        } else {
            assert!(out.contains("你") && out.ends_with("\x1b[3;8H"), "{out:?}");
        }
        let local_caret = out
            .rsplit_once("\x1b[3;")
            .unwrap()
            .1
            .strip_suffix('H')
            .unwrap()
            .parse::<u16>()?;
        let larger = WindowSize {
            columns: 80,
            rows: 30,
            width: 1200,
            height: 720,
        };
        buf.clear();
        view.draw_in(&mut buf, &larger, TerminalArea::new(7, 4, 60, 20))?;
        let moved = std::str::from_utf8(&buf)?;
        let action = if canvas { 'T' } else { 'p' };
        assert!(moved.contains(&format!("\x1b[5;8H\x1b_Ga={action}")));
        assert!(moved.ends_with(&format!("\x1b[7;{}H", local_caret + 7)));
    }
    Ok(())
}

#[test]
fn editing_an_earlier_row_moves_inline_color_to_the_correct_cell() -> Result<()> {
    use solor::{Ink, rgb, style::WhiteSpace, text::StyledText};
    let styled = |s| -> Result<StyledText> {
        let mut value = StyledText::new(s, Default::default())?;
        value.format(5..6, |f| f.foreground(Ink::from(rgb(0x123456))))?;
        Ok(value)
    };
    let initial = styled("abc\nXYZ\nfooter")?;
    let edited = styled("abcd\nXYZ\nfooter")?;
    let mut view = Tui::default().graphics(GraphicsProtocol::None).mount(
        Ui::new(),
        component(move |cx| {
            let label = cx.signal(initial);
            div()
                .focusable()
                .auto_focus()
                .on_key_down(move |_, cx| cx.set(label, edited.clone()))
                .child(text(label).white_space(WhiteSpace::Pre))
        }),
    )?;
    let mut first = Vec::new();
    view.draw(&mut first, 16, 6)?;
    assert!(String::from_utf8(first)?.contains("38;2;18;52;86mY"));
    view.event(key(KeyCode::Down))?;
    let mut update = Vec::new();
    view.draw(&mut update, 16, 6)?;
    assert!(String::from_utf8(update)?.contains("38;2;18;52;86mX"));
    Ok(())
}

#[test]
fn terminal_styles_follow_graphemes_and_reset_between_runs() -> Result<()> {
    use solor::{Ink, rgb, text::StyledText};
    let mut label = StyledText::new("A中B", Default::default())?;
    label.format(1..4, |s| {
        s.font_weight(700)
            .italic()
            .foreground(Ink::from(rgb(0x123456)))
            .underline(Ink::from(rgb(0xabcdef)))
            .strikethrough(Ink::from(rgb(0x123456)))
    })?;
    let mut view = Tui::default().graphics(GraphicsProtocol::None).mount(
        Ui::new(),
        component(move |cx| {
            let strike = cx.signal(true);
            div()
                .on_click(move |cx| cx.set(strike, false))
                .flex_col()
                .text_color(rgb(0xffffff))
                .child(text(label))
                .child(
                    text("Note")
                        .font_weight(600)
                        .italic()
                        .underline_wavy()
                        .text_strikethrough(strike),
                )
        }),
    )?;
    let mut bytes = Vec::new();
    view.draw(&mut bytes, 8, 3)?;
    let out = String::from_utf8(bytes)?;
    assert!(
        out.contains("A\x1b[0;1;3;4;9;38;2;18;52;86;58;2;171;205;239m中"),
        "{out:?}"
    );
    assert!(out.contains("\x1b[0;38;2;255;255;255mB"), "{out:?}");
    assert!(
        out.contains("\x1b[0;1;3;4:3;9;38;2;255;255;255mNote"),
        "{out:?}"
    );
    use crossterm::event::{
        MouseButton::Left,
        MouseEvent,
        MouseEventKind::{Down, Up},
    };
    for kind in [Down(Left), Up(Left)] {
        view.event(Event::Mouse(MouseEvent {
            kind,
            column: 0,
            row: 1,
            modifiers: KeyModifiers::NONE,
        }))?;
    }
    let mut update = Vec::new();
    view.draw(&mut update, 8, 3)?;
    let update = String::from_utf8(update)?;
    assert!(
        update.contains("\x1b[0;1;3;4:3;38;2;255;255;255mNote"),
        "{update:?}"
    );
    Ok(())
}

#[test]
fn editor_cursor_survives_redraw_resize_and_return_to_text_input() -> Result<()> {
    use solor_tui::{Cursor, KeyboardMode};
    let mut view = Tui::default().keyboard_mode(KeyboardMode::Enhanced).mount(
        Ui::new(),
        component(|cx| {
            let state = cx.signal(TextInputState::default());
            div()
                .w_full()
                .text_input(state)
                .auto_focus()
                .child(text(state).w_full())
        }),
    )?;
    let mut out = Vec::new();
    let block = Cursor::at(15, 3).block();
    view.set_cursor(&mut out, block)?;
    view.draw(&mut out, 20, 5)?;
    assert!(out.starts_with(b"\x1b[>1u"));
    assert!(out.ends_with(b"\x1b[2 q\x1b[4;16H\x1b[?25h"));
    out.clear();
    view.set_cursor(&mut out, block)?;
    view.set_cursor(&mut out, Cursor::at(16, 3).block())?;
    assert_eq!(out, b"\x1b[4;17H");
    out.clear();
    view.event(Event::Paste("ab".into()))?;
    view.draw(&mut out, 10, 2)?;
    assert!(out.ends_with(b"\x1b[2;10H"));
    out.clear();
    view.draw(&mut out, 20, 5)?;
    assert!(out.ends_with(b"\x1b[4;17H"));
    out.clear();
    view.set_cursor(&mut out, Cursor::at(16, 3).underline())?;
    view.set_cursor(&mut out, Cursor::default().bar())?;
    assert_eq!(out, b"\x1b[4 q\x1b[6 q\x1b[1;3H");
    out.clear();
    view.suspend(&mut out)?;
    assert_eq!(out, b"\x1b[<1u\x1b[0 q");
    out.clear();
    view.draw(&mut out, 20, 5)?;
    assert!(out.starts_with(b"\x1b[>1u"));
    assert!(out.windows(2).any(|pair| pair == b"ab"));
    assert!(out.ends_with(b"\x1b[6 q\x1b[1;3H\x1b[?25h"));
    out.clear();
    view.finish(&mut out)?;
    assert_eq!(out, b"\x1b[<1u\x1b[0 q");
    Ok(())
}

#[test]
fn moving_an_overlay_restores_the_underlying_wide_glyph() -> Result<()> {
    use solor::rgb;
    let icon = ImageAsset::from_rgba8(1, 1, vec![0, 128, 255, 255])?;
    let mut view = Tui::default().graphics(GraphicsProtocol::Kitty).mount(
        Ui::new(),
        component(move |cx| {
            let top = cx.signal(rows(1));
            div()
                .w_full()
                .h_full()
                .focusable()
                .auto_focus()
                .on_key_down(move |_, cx| cx.set(top, rows(3)))
                .child(text("中文").absolute().top(rows(1)))
                .child(text("AB").absolute().top(rows(3)))
                .child(image(icon).absolute().top(rows(2)).w(cols(1)).h(rows(1)))
                .child(
                    div()
                        .absolute()
                        .top(top)
                        .left(cols(1))
                        .w(cols(1))
                        .h(rows(1))
                        .bg(rgb(0xabcdef)),
                )
        }),
    )?;
    let mut out = Vec::new();
    view.draw(&mut out, 20, 8)?;
    assert!(out.windows(3).any(|bytes| bytes == b"\x1b_G"));
    view.event(key(KeyCode::Down))?;
    out.clear();
    view.draw(&mut out, 20, 8)?;
    let output = String::from_utf8(out)?;
    // The placement between the repaired rows remains on screen.
    assert!(!output.contains("\x1b_G"), "{output:?}");
    assert!(
        output.contains("\x1b[2;1H") && output.contains('中'),
        "{output:?}"
    );
    assert!(
        output.contains("\x1b[4;2H") && output.contains("48;2;171;205;239m "),
        "{output:?}"
    );
    Ok(())
}

#[test]
fn scrolling_and_replacing_visible_lines_emit_the_same_cells() -> Result<()> {
    use crossterm::event::{MouseEvent, MouseEventKind};
    use solor::{ScrollHandle, rgb};
    const MIDDLE: usize = 512;
    fn updates(scroll: bool, overlay: bool) -> Result<Vec<Vec<u8>>> {
        let offset = ScrollHandle::new();
        offset.scroll_to_percent(50.)?;
        let icon = ImageAsset::from_rgba8(1, 1, vec![255; 4])?;
        let mut view = Tui::default().graphics(GraphicsProtocol::Kitty).mount(
            Ui::new(),
            component(move |cx| {
                let lines = |first, count| {
                    SharedString::from(
                        (first..first + count)
                            .map(|n| format!("行{n:02} 中文"))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                };
                let text_value = cx.signal(if scroll {
                    lines(0, MIDDLE * 2 + 6)
                } else {
                    lines(MIDDLE, 6)
                });
                div()
                    .w_full()
                    .h_full()
                    .flex_col()
                    .bg(rgb(0x102030))
                    .focusable()
                    .auto_focus()
                    .on_key_down(move |key, cx| {
                        let first = if key.key == solor::keyboard::Key::ArrowDown {
                            3
                        } else {
                            0
                        };
                        cx.set(text_value, lines(MIDDLE + first, 6))
                    })
                    .child(image(icon).w(px(8.)).h(px(16.)))
                    .child(
                        div()
                            .w_full()
                            .h(px(96.))
                            .overflow_y_scroll()
                            .track_scroll(&offset)
                            .child(
                                text(text_value)
                                    .white_space(solor::style::WhiteSpace::Pre)
                                    .flex_shrink(0.),
                            ),
                    )
                    .when(overlay, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(48.))
                                .w(px(16.))
                                .h(px(16.))
                                .bg(rgb(0xabcdef)),
                        )
                    })
            }),
        )?;
        view.draw(&mut Vec::new(), 20, 7)?;
        let mut updates = Vec::new();
        for (kind, code) in [
            (MouseEventKind::ScrollDown, KeyCode::Down),
            (MouseEventKind::ScrollUp, KeyCode::Up),
        ] {
            view.event(if scroll {
                Event::Mouse(MouseEvent {
                    kind,
                    column: 8,
                    row: 4,
                    modifiers: KeyModifiers::NONE,
                })
            } else {
                key(code)
            })?;
            let mut bytes = Vec::new();
            view.draw(&mut bytes, 20, 7)?;
            updates.push(bytes);
        }
        Ok(updates)
    }
    for overlay in [false, true] {
        let actual = updates(true, overlay)?;
        assert!(actual.iter().all(|bytes| !bytes.is_empty()));
        assert_eq!(actual, updates(false, overlay)?);
    }
    Ok(())
}

#[test]
fn native_scroll_keeps_fixed_rows_and_repositions_the_editor_cursor() -> Result<()> {
    use crossterm::event::{MouseEvent, MouseEventKind};
    let lines = ('a'..='p')
        .map(|c| format!("中{}", c.to_string().repeat(10)))
        .collect::<Vec<_>>()
        .join("\n");
    let mut view = Tui::default().native_scroll(true).mount(
        Ui::new(),
        component(move |_| {
            div()
                .w_full()
                .h_full()
                .flex_col()
                .child(text("Header").h(rows(1)))
                .child(
                    div().w_full().h(rows(10)).overflow_y_scroll().child(
                        text(lines)
                            .white_space(solor::style::WhiteSpace::Pre)
                            .flex_shrink(0.),
                    ),
                )
                .child(text("Footer").h(rows(1)))
        }),
    )?;
    let mut out = Vec::new();
    view.set_cursor(&mut out, solor_tui::Cursor::at(2, 5).block())?;
    view.draw(&mut out, 12, 12)?;
    for (kind, scroll, exposed) in [
        (MouseEventKind::ScrollDown, "3M", "kkkkkkkkkk"),
        (MouseEventKind::ScrollUp, "3L", "aaaaaaaaaa"),
    ] {
        view.event(Event::Mouse(MouseEvent {
            kind,
            column: 7,
            row: 4,
            modifiers: KeyModifiers::NONE,
        }))?;
        out.clear();
        view.draw(&mut out, 12, 12)?;
        let update = std::str::from_utf8(&out)?;
        assert!(
            update.starts_with(&format!("\x1b[2;11r\x1b[2;1H\x1b[{scroll}\x1b[r")),
            "{update:?}"
        );
        assert!(
            update.matches('中').count() == 3 && update.contains(exposed),
            "{update:?}"
        );
        assert!(update.ends_with("\x1b[6;3H"), "{update:?}");
    }
    let mut screen: Vec<_> = view.draw_cells(12, 12)?.rows().flatten().cloned().collect();
    view.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 7,
        row: 4,
        modifiers: KeyModifiers::NONE,
    }))?;
    let frame = view.draw_cells(12, 12)?;
    for (x, y, span) in frame.changes() {
        let start = usize::from(y) * 12 + usize::from(x);
        screen[start..start + span.len()].clone_from_slice(span);
    }
    assert_eq!(screen[14].text(), "d");
    assert!(frame.rows().flatten().eq(&screen));

    let window = WindowSize {
        columns: 30,
        rows: 20,
        width: 0,
        height: 0,
    };
    let pane = TerminalArea::new(6, 3, 12, 12);
    view.draw_in(&mut out, &window, pane)?;
    view.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 13,
        row: 7,
        modifiers: KeyModifiers::NONE,
    }))?;
    out.clear();
    view.draw_in(&mut out, &window, pane)?;
    let update = std::str::from_utf8(&out)?;
    assert!(
        update.starts_with("\x1b[5;9H") && update.contains("aaaaaaaaaa"),
        "{update:?}"
    );
    assert!(update.ends_with("\x1b[9;9H"));
    Ok(())
}

#[test]
fn fixed_area_clips_layout_and_maps_mouse_and_cursor_positions() -> Result<()> {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    use solor_tui::{Cursor, cell_canvas, pointer_cell};

    let window = WindowSize {
        columns: 20,
        rows: 8,
        width: 0,
        height: 0,
    };
    let pane = TerminalArea::new(12, 5, 16, 6);
    let mut ui = Ui::new();
    let hit = ui.context().signal(None);
    let mut view = Tui::default().mount(
        ui,
        component(move |_| {
            cell_canvas(move |canvas, _| {
                canvas.put(0, 0, "123456789");
                Ok(())
            })
            .w_full()
            .h_full()
            .on_pointer_down(move |ev, cx| cx.set(hit, pointer_cell(ev)))
        }),
    )?;
    let mut out = Vec::new();
    view.draw_in(&mut out, &window, pane)?;
    let frame = std::str::from_utf8(&out)?;
    assert!(frame.starts_with("\x1b[6;13H") && frame.contains("12345678\x1b[7;13H"));
    out.clear();
    view.set_cursor(&mut out, Cursor::at(15, 5))?;
    assert!(out.starts_with(b"\x1b[8;20H"));
    let pointer = |kind, column, row| {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    let down = MouseEventKind::Down(MouseButton::Left);
    let up = MouseEventKind::Up(MouseButton::Left);
    assert!(!view.event(pointer(down, 1, 1))?);
    assert_eq!(*view.context().read(hit)?, None);
    assert!(view.event(pointer(down, 14, 6))?);
    assert_eq!(*view.context().read(hit)?, Some((2, 1)));
    assert!(view.event(pointer(up, 1, 1))?);
    assert!(view.event(pointer(down, 15, 6))?);
    assert_eq!(*view.context().read(hit)?, Some((3, 1)));
    Ok(())
}

#[test]
fn cell_layout_tracks_sidebar_width_and_terminal_resize() -> Result<()> {
    use solor_tui::cell_canvas;
    use std::{cell::Cell, rc::Rc};

    for protocol in [GraphicsProtocol::None, GraphicsProtocol::Kitty] {
        let mut ui = Ui::new();
        let sidebar = ui.context().signal(cols(5));
        let content = Rc::new(Cell::new((0, 0)));
        let measured = content.clone();
        let mut view = Tui::default().graphics(protocol).mount(
            ui,
            component(move |_| {
                div()
                    .w_full()
                    .h_full()
                    .flex_row()
                    .gap(cols(1))
                    .child(div().w(sidebar).flex_shrink(0.))
                    .child(
                        cell_canvas(move |canvas, _| {
                            measured.set((canvas.columns(), canvas.rows()));
                            Ok(())
                        })
                        .flex_1()
                        .h(rows(5))
                        .px(cols(1))
                        .py(rows(1)),
                    )
            }),
        )?;
        let mut out = Vec::new();
        view.draw(&mut out, 24, 8)?;
        assert_eq!(content.get(), (16, 3));
        view.context().set(sidebar, cols(8))?;
        view.draw(&mut out, 24, 8)?;
        assert_eq!(content.get(), (13, 3));
        view.draw_sized(
            &mut out,
            &WindowSize {
                columns: 40,
                rows: 10,
                width: 440,
                height: 190,
            },
        )?;
        assert_eq!(content.get(), (29, 3));
    }
    Ok(())
}

#[test]
fn canvas_uses_content_cells_for_pointer_edits_and_clips_wide_text() -> Result<()> {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    use solor::rgb;
    use solor_tui::{CellStyle, cell_canvas, pointer_cell};

    let mut view = Tui::default().graphics(GraphicsProtocol::Kitty).mount(
        Ui::new(),
        component(|cx| {
            let mark = cx.signal(None);
            cell_canvas(move |canvas, cx| {
                canvas.fill(0..canvas.columns(), 0..1, rgb(0x102030));
                canvas.put_styled(
                    0,
                    0,
                    "Header",
                    CellStyle {
                        fg: Some(rgb(0x456789)),
                        bold: true,
                        ..Default::default()
                    },
                );
                canvas.put(1, 1, "a\t中");
                canvas.put(canvas.columns().saturating_sub(1), 1, "文");
                if let Some((x, y)) = *cx.read(mark)? {
                    canvas.put(x, y, "X");
                }
                Ok(())
            })
            .w_full()
            .h_full()
            .px(cols(1))
            .py(rows(1))
            .on_pointer_down(move |event, cx| cx.set(mark, pointer_cell(event)))
        }),
    )?;
    let mut bytes = Vec::new();
    view.draw(&mut bytes, 10, 5)?;
    let frame = String::from_utf8(bytes)?;
    assert!(
        frame.contains("0;1;38;2;69;103;137;48;2;16;32;48mHeader"),
        "{frame:?}"
    );
    assert!(
        frame.contains("a  中") && !frame.contains('文'),
        "{frame:?}"
    );

    // Hitting the trailing cell replaces both halves of the previous glyph.
    view.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 6,
        row: 2,
        modifiers: KeyModifiers::NONE,
    }))?;
    let mut update = Vec::new();
    view.draw(&mut update, 10, 5)?;
    let update = String::from_utf8(update)?;
    assert!(
        update.contains("\x1b[3;6H") && update.contains('X') && !update.contains("Header"),
        "{update:?}"
    );
    Ok(())
}

#[test]
fn keyboard_reply_can_upgrade_a_live_view_and_restore_the_host_mode() -> Result<()> {
    use solor_tui::KeyboardMode;
    let mut view = Tui::default().mount(Ui::new(), component(|_| div()))?;
    let mut out = Vec::new();
    view.draw(&mut out, 10, 2)?;
    out.clear();
    let mode = KeyboardMode::from_reply(b"\x1b[?0u").unwrap();
    view.set_keyboard_mode(&mut out, mode)?;
    view.set_keyboard_mode(&mut out, mode)?;
    view.set_keyboard_mode(&mut out, KeyboardMode::Enhanced)?;
    view.set_keyboard_mode(&mut out, KeyboardMode::EscapePrefix)?;
    view.finish(&mut out)?;
    assert_eq!(out, b"\x1b[>15u\x1b[<1u\x1b[>1u\x1b[<1u");
    Ok(())
}
