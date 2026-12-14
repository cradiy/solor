//! Unit tests for read-only selectable text, `TextSelectionHandle`, and clickable ranges.
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    SharedString, Styled, TextSelectionHandle, Ui,
    clipboard::{ClipboardRead, PlatformClipboard},
    component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px, rgb, rgba,
    style::{Cursor, Transform},
    text,
    text::TextInputEvent,
};

const FONT: &[u8] = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");

#[derive(Default)]
struct MockClipboard(RefCell<String>);

impl PlatformClipboard for MockClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        self.0.replace(text);
        Ok(())
    }

    fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
        let text = self.0.borrow().clone();
        Ok(Box::pin(std::future::ready(Ok(Some(text)))))
    }
}

fn mouse(x: f32, y: f32, shift: bool) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
    }
}

fn command_modifiers() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers {
            meta: true,
            ..Default::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Default::default()
        }
    }
}

fn step_frame(ui: &mut Ui, view: solor::ViewId, size: Size) -> Result<solor::ViewFrame> {
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.pointer_frame().clone())?;
    Ok(frame)
}

#[test]
fn readonly_selection_drag_double_click_shift_extend_clipboard_and_blur() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(MockClipboard::default());
    ui.set_clipboard(clipboard.clone());

    let content = ui
        .context()
        .signal(SharedString::from("Hello Solor world\nSecond line"));
    let (handle, sel_sig) = TextSelectionHandle::with_selection_signal(&mut ui.context());
    let handle_for_view = handle.clone();

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().p(px(20.)).bg(rgb(0xffffff)).child(
            text(content)
                .text_size(px(16.))
                .line_height(px(24.))
                .selectable(true)
                .selection_color(rgba(0x4488ff55))
                .selection_handle(&handle_for_view),
        )
    }))?;
    ui.set_window_keyboard_focus(view, true)?;

    let size = Size {
        width: px(400.),
        height: px(200.),
    };
    step_frame(&mut ui, view, size)?;

    // Before interaction: handle exposes collapsed selection on the displayed text.
    let initial = handle.selection().expect("registered selectable text");
    assert!(initial.is_empty());
    assert_eq!(initial.text.as_str(), "Hello Solor world\nSecond line");

    // Drag across the first word "Hello" (starts near x=20, y=30).
    let frags = handle
        .range_geometry(0..5)
        .expect("range geometry for Hello");
    assert_eq!(frags.len(), 1);
    let r = frags[0].bounds;
    let start_x = r.origin.x.get() + 1.0;
    let end_x = (r.origin.x + r.size.width).get() - 1.0;
    let mid_y = (r.origin.y + r.size.height / 2.0).get();

    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(start_x, mid_y, false), PointerButton::Primary),
    )?;
    // Present a frame between Down and Move (matching live native event loops).
    step_frame(&mut ui, view, size)?;
    let mid_x = (start_x + end_x) / 2.0;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(mid_x, mid_y, false)))?;
    assert!(
        ui.next_redraw(view).is_some(),
        "read-only text drag must schedule a redraw"
    );
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(end_x, mid_y, false)))?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(end_x, mid_y, false), PointerButton::Primary),
    )?;
    step_frame(&mut ui, view, size)?;

    // Read-only selection must NOT expose an editable IME session or accept TextInputEvent commits.
    assert!(ui.text_input_session(view)?.is_none());
    assert!(!ui.dispatch_text_input(view, TextInputEvent::Commit("X".into()))?);

    let after_drag = handle.selection().expect("selection after drag");
    assert!(!after_drag.is_empty());
    assert!(
        after_drag.selected_text().starts_with("Hell"),
        "expected drag over Hello, got {:?}",
        after_drag.selected_text()
    );
    assert_eq!(ui.context().read(sel_sig)?.as_ref(), Some(&after_drag));

    // Ctrl/Cmd+C writes selected slice to system clipboard.
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    assert_eq!(clipboard.0.borrow().as_str(), after_drag.selected_text());

    // Shift+click near the end of "Solor" extends selection from existing anchor.
    let solor_r = handle.range_geometry(6..11).expect("Solor bounds")[0].bounds;
    let solor_end_x = (solor_r.origin.x + solor_r.size.width).get() - 1.0;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(solor_end_x, mid_y, true), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(solor_end_x, mid_y, true), PointerButton::Primary),
    )?;
    let extended = handle.selection().expect("extended selection");
    assert!(extended.range().end >= 10);

    // Double-click inside "Solor" selects the whole word.
    let solor_mid_x = (solor_r.origin.x + solor_r.size.width / 2.0).get();
    for _ in 0..2 {
        ui.dispatch_pointer(
            view,
            PointerInput::Down(mouse(solor_mid_x, mid_y, false), PointerButton::Primary),
        )?;
        ui.dispatch_pointer(
            view,
            PointerInput::Up(mouse(solor_mid_x, mid_y, false), PointerButton::Primary),
        )?;
    }
    let word = handle.selection().expect("double-click word");
    assert_eq!(word.selected_text(), "Solor");

    // Ctrl/Cmd+A selects all text.
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('a'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    let all = handle.selection().expect("select all");
    assert_eq!(all.selected_text(), "Hello Solor world\nSecond line");

    // Updating the reactive text clears the selection cleanly.
    ui.context()
        .set(content, SharedString::from("Updated paragraph"))?;
    step_frame(&mut ui, view, size)?;
    let updated = handle.selection().expect("updated text selection");
    assert_eq!(updated.text.as_str(), "Updated paragraph");
    assert!(updated.is_empty());

    // Select all again, then click outside the text -> blur clears selection.
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('a'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    assert!(!handle.selection().unwrap().is_empty());
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(5.0, 5.0, false), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(5.0, 5.0, false), PointerButton::Primary),
    )?;
    assert!(handle.selection().unwrap().is_empty());

    // Escape clears selection when focused.
    let updated_r = handle.range_geometry(0..7).expect("Updated bounds")[0].bounds;
    let ux = (updated_r.origin.x + updated_r.size.width / 2.0).get();
    let uy = (updated_r.origin.y + updated_r.size.height / 2.0).get();
    for _ in 0..2 {
        ui.dispatch_pointer(
            view,
            PointerInput::Down(mouse(ux, uy, false), PointerButton::Primary),
        )?;
        ui.dispatch_pointer(
            view,
            PointerInput::Up(mouse(ux, uy, false), PointerButton::Primary),
        )?;
    }
    assert_eq!(handle.selection().unwrap().selected_text(), "Updated");
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Named(NamedKey::Escape),
            state: KeyState::Down,
            repeat: false,
            modifiers: Modifiers::default(),
        },
    )?;
    assert!(handle.selection().unwrap().is_empty());

    Ok(())
}

#[test]
fn range_geometry_accounts_for_wrapping_clips_transforms_and_disabled_selection() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let handle = TextSelectionHandle::new();
    let handle_for_view = handle.clone();
    let body = "Line one wraps onto a second line\nLine two is clipped below";

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().p(px(16.)).child(
            div()
                .w(px(140.))
                .h(px(28.))
                .overflow_hidden()
                .transform(Rc::from([Transform::Translate(
                    px(24.).into(),
                    px(0.).into(),
                )]))
                .child(
                    text(body)
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .selectable(false)
                        .selection_handle(&handle_for_view),
                ),
        )
    }))?;

    let size = Size {
        width: px(320.),
        height: px(200.),
    };
    step_frame(&mut ui, view, size)?;

    // Selection is disabled -> selection() returns None, while range_geometry() still works!
    assert!(handle.selection().is_none());
    assert_eq!(handle.range_geometry(0..0), Some(Vec::new()));
    assert_eq!(handle.range_geometry(0..body.len() + 5), None);

    let full = handle
        .range_geometry(0..body.len())
        .expect("range geometry for full wrapped text");
    assert!(
        full.len() >= 2,
        "wrapped multiline range should produce multiple fragments, got {}",
        full.len()
    );
    // First line starts at padding (16) + translate_x (24) = 40.
    assert!(
        (full[0].bounds.origin.x.get() - 40.0).abs() < 2.0,
        "expected x≈40 with transform, got {}",
        full[0].bounds.origin.x.get()
    );
    assert!(full[0].visible_bounds.is_some());
    // Last line lies below the 28px overflow-hidden clip -> bounds remain, visible_bounds is None.
    assert!(
        full.last().unwrap().visible_bounds.is_none(),
        "line below overflow_hidden container should have visible_bounds: None"
    );

    Ok(())
}

#[test]
fn reflowed_link_and_fixed_footer_follow_the_presented_frame() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let label = ui.context().signal(SharedString::from("Go home"));
    let clicks = ui.context().signal(0);
    let view = ui.mount(component(move |_| {
        div()
            .p(px(3.25))
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .flex_row()
                    .justify_between()
                    .child(text("Next"))
                    .child(text(label).on_range_click([0..2, 3..7], move |_, cx| {
                        cx.update(clicks, |count| *count += 1)
                    })),
            )
            .child(div().h(px(12.)).bg(rgb(0x4488ff)))
    }))?;
    let size = Size {
        width: px(240.),
        height: px(120.),
    };
    step_frame(&mut ui, view, size)?;
    let before = step_frame(&mut ui, view, size)?;
    ui.context().set(label, "Go back to files".into())?;
    ui.flush()?;
    ui.layout(view, size)?;
    let wider = ui.record_frame(view)?;
    assert_eq!(before.common_draw_edges(&wider), (1, 1));
    let [
        _,
        solor::Draw::Text { origin, .. },
        solor::Draw::Fill { origin: footer, .. },
    ] = wider.draws()
    else {
        panic!("expected a heading, link and footer");
    };
    let p = mouse(origin.x.get() + 2., origin.y.get() + 8., false);
    let click = |ui: &mut Ui| -> Result<()> {
        ui.dispatch_pointer(view, PointerInput::Down(p, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(p, PointerButton::Primary))?;
        Ok(())
    };
    ui.dispatch_pointer(view, PointerInput::Move(p))?;
    click(&mut ui)?;
    assert_eq!(*ui.context().read(clicks)?, 0);
    ui.accept_pointer_frame(wider.pointer_frame().clone())?;
    assert_eq!(ui.pointer_cursor(view, p.id), Cursor::Pointer);
    click(&mut ui)?;
    assert_eq!(*ui.context().read(clicks)?, 1);

    ui.context().set(label, "Go\nback to files".into())?;
    let taller = step_frame(&mut ui, view, size)?;
    let Some(solor::Draw::Fill { origin, .. }) = taller.draws().last() else {
        panic!("expected a footer");
    };
    assert!(origin.y > footer.y);
    assert_eq!(wider.common_draw_edges(&taller).1, 0);
    Ok(())
}

#[test]
fn range_click_shows_pointer_cursor_and_skips_when_dragging() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let label = ui
        .context()
        .signal(SharedString::from("Read docs or guide"));
    let handle = TextSelectionHandle::new();
    let handle_for_view = handle.clone();
    let clicked = Rc::new(RefCell::new(Vec::<usize>::new()));
    let clicked_cb = Rc::clone(&clicked);

    let view = ui.mount(component(move |_| {
        let clicked_cb = Rc::clone(&clicked_cb);
        div().w_full().h_full().p(px(20.)).child(
            text(label)
                .w_full()
                .text_size(px(16.))
                .line_height(px(24.))
                .selectable(true)
                .selection_handle(&handle_for_view)
                .on_range_click(vec![5..9, 13..18], move |index, _| {
                    clicked_cb.borrow_mut().push(index);
                    Ok(())
                }),
        )
    }))?;

    let size = Size {
        width: px(360.),
        height: px(120.),
    };
    step_frame(&mut ui, view, size)?;

    let docs_rect = handle.range_geometry(5..9).expect("docs rect")[0].bounds;
    let read_rect = handle.range_geometry(0..4).expect("read rect")[0].bounds;
    let docs_x = (docs_rect.origin.x + docs_rect.size.width / 2.0).get();
    let docs_y = (docs_rect.origin.y + docs_rect.size.height / 2.0).get();
    let read_x = (read_rect.origin.x + read_rect.size.width / 2.0).get();

    // Hovering "docs" shows Pointer; hovering "Read" shows Text (I-beam).
    ui.dispatch_pointer(view, PointerInput::Move(mouse(docs_x, docs_y, false)))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::Pointer);
    ui.context().set(label, "iiii docs or guide".into())?;
    step_frame(&mut ui, view, size)?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::Text);
    ui.context().set(label, "Read docs or guide".into())?;
    step_frame(&mut ui, view, size)?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::Pointer);
    ui.dispatch_pointer(view, PointerInput::Move(mouse(read_x, docs_y, false)))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::Text);

    // Simple click inside "docs" invokes range click callback with index 0.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(docs_x, docs_y, false), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(docs_x, docs_y, false), PointerButton::Primary),
    )?;
    assert_eq!(*clicked.borrow(), vec![0]);

    // Dragging across "docs" selects text and does NOT fire range click again.
    let drag_start = docs_rect.origin.x.get() + 1.0;
    let drag_end = (docs_rect.origin.x + docs_rect.size.width).get() - 1.0;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(drag_start, docs_y, false), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(drag_end, docs_y, false)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(drag_end, docs_y, false), PointerButton::Primary),
    )?;
    assert_eq!(*clicked.borrow(), vec![0]);
    assert!(!handle.selection().unwrap().is_empty());

    Ok(())
}

#[test]
fn selection_scope_coordinates_cross_node_drag_reverse_shift_copy_and_control_isolation()
-> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(MockClipboard::default());
    ui.set_clipboard(clipboard.clone());

    let h1 = TextSelectionHandle::new();
    let h2 = TextSelectionHandle::new();
    let h3 = TextSelectionHandle::new();
    let (h1_v, h2_v, h3_v) = (h1.clone(), h2.clone(), h3.clone());
    let button_clicks = Rc::new(RefCell::new(0usize));
    let button_clicks_cb = Rc::clone(&button_clicks);

    let view = ui.mount(component(move |_| {
        let button_clicks_cb = Rc::clone(&button_clicks_cb);
        div().w_full().h_full().p(px(16.)).bg(rgb(0xffffff)).child(
            div()
                .selection_scope(true)
                .flex_col()
                .gap(px(12.))
                .p(px(12.))
                .child(
                    text("Alpha heading")
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .selectable(true)
                        .selection_handle(&h1_v),
                )
                .child(
                    div()
                        .flex_row()
                        .gap(px(8.))
                        .child(text("•").text_size(px(16.)).line_height(px(24.)))
                        .child(
                            text("Beta middle paragraph")
                                .text_size(px(16.))
                                .line_height(px(24.))
                                .selectable(true)
                                .selection_handle(&h2_v),
                        ),
                )
                .child(
                    div()
                        .w(px(80.))
                        .h(px(24.))
                        .focusable()
                        .on_click(move |_| {
                            *button_clicks_cb.borrow_mut() += 1;
                            Ok(())
                        })
                        .child(text("Action")),
                )
                .child(
                    text("Gamma closing line")
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .selectable(true)
                        .selection_handle(&h3_v),
                ),
        )
    }))?;
    ui.set_window_keyboard_focus(view, true)?;

    let size = Size {
        width: px(420.),
        height: px(280.),
    };
    step_frame(&mut ui, view, size)?;

    let r1 = h1.range_geometry(6..13).expect("heading bounds")[0].bounds;
    let r2 = h2.range_geometry(5..11).expect("middle bounds")[0].bounds;
    let r3 = h3.range_geometry(0..5).expect("Gamma bounds")[0].bounds;

    // 1. Cross-frame forward drag from "heading" in h1 through gap + non-selectable bullet + button into "Gamma" in h3.
    let start_x = r1.origin.x.get() + 1.0;
    let start_y = (r1.origin.y + r1.size.height / 2.0).get();
    let gap_y = (r1.origin.y + r1.size.height).get() + 5.0;
    let end_x = (r3.origin.x + r3.size.width).get() - 1.0;
    let end_y = (r3.origin.y + r3.size.height / 2.0).get();

    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(start_x, start_y, false), PointerButton::Primary),
    )?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(start_x, gap_y, false)))?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(end_x, end_y, false)))?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(end_x, end_y, false), PointerButton::Primary),
    )?;
    step_frame(&mut ui, view, size)?;

    let s1 = h1.selection().expect("h1 selection");
    let s2 = h2.selection().expect("h2 selection");
    let s3 = h3.selection().expect("h3 selection");
    assert_eq!(s1.selected_text(), "heading");
    assert_eq!(s2.selected_text(), "Beta middle paragraph");
    assert!(
        s3.selected_text().starts_with("Gamm"),
        "expected Gamma prefix, got {:?}",
        s3.selected_text()
    );

    // Ctrl/Cmd+C joins participating selected slices with newlines (skipping "•" and "Action").
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    let copied = clipboard.0.borrow().clone();
    assert_eq!(
        copied,
        format!(
            "{}\n{}\n{}",
            s1.selected_text(),
            s2.selected_text(),
            s3.selected_text()
        )
    );

    // 2. Reverse drag (upward) from h3 ("Gamma") up into h2 ("middle").
    let rev_start_x = (r3.origin.x + r3.size.width).get() - 1.0;
    let rev_end_x = r2.origin.x.get() + 1.0;
    let rev_end_y = (r2.origin.y + r2.size.height / 2.0).get();
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(rev_start_x, end_y, false), PointerButton::Primary),
    )?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(rev_end_x, rev_end_y, false)))?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(rev_end_x, rev_end_y, false), PointerButton::Primary),
    )?;
    step_frame(&mut ui, view, size)?;
    assert!(h1.selection().unwrap().is_empty());
    assert!(
        h2.selection()
            .unwrap()
            .selected_text()
            .ends_with("paragraph")
    );
    assert!(h3.selection().unwrap().selected_text().starts_with("Gamm"));

    // 3. Shift+click extends from the scope's anchor in h3 up to h1.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(start_x, start_y, true), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(start_x, start_y, true), PointerButton::Primary),
    )?;
    assert_eq!(h1.selection().unwrap().selected_text(), "heading");
    assert_eq!(
        h2.selection().unwrap().selected_text(),
        "Beta middle paragraph"
    );

    // 4. Ctrl/Cmd+A selects all participating labels in the scope.
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('a'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    assert_eq!(
        clipboard.0.borrow().as_str(),
        "Alpha heading\nBeta middle paragraph\nGamma closing line"
    );

    // 5. Clicking the inner interactive button blurs the scope (clearing selection) and fires on_click.
    let btn_x = r2.origin.x.get();
    let btn_y = (r2.origin.y + r2.size.height).get() + 20.0;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(btn_x, btn_y, false), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(btn_x, btn_y, false), PointerButton::Primary),
    )?;
    assert_eq!(*button_clicks.borrow(), 1);
    assert!(h1.selection().unwrap().is_empty());
    assert!(h2.selection().unwrap().is_empty());
    assert!(h3.selection().unwrap().is_empty());

    Ok(())
}

#[test]
fn wrapping_resizes_the_parent_and_moves_the_button_only_on_presentation() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let short = "Audio";
    let long = "Audio settings and output device settings";
    let label = ui.context().signal(SharedString::from(short));
    let clicks = ui.context().signal(0);
    let view = ui.mount(component(move |_| {
        div()
            .child(
                div().w(px(140.)).bg(rgb(0xeeeeee)).child(
                    text(label)
                        .w_full()
                        .line_height(px(20.))
                        .whitespace_normal(),
                ),
            )
            .child(
                div()
                    .size(px(16.))
                    .bg(rgb(0x225588))
                    .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(180.))
                    .size(px(8.))
                    .bg(rgb(0x778899)),
            )
    }))?;
    let size = Size {
        width: px(220.),
        height: px(200.),
    };
    for value in [short, long, short] {
        ui.context().set(label, value.into())?;
        step_frame(&mut ui, view, size)?;
    }
    let before = step_frame(&mut ui, view, size)?;
    ui.context().set(label, long.into())?;
    ui.flush()?;
    ui.layout(view, size)?;
    let after = ui.record_frame(view)?;
    let button = |frame: &solor::ViewFrame| {
        let [
            solor::Draw::Fill { size, .. },
            solor::Draw::Text { .. },
            solor::Draw::Fill { origin, .. },
            _,
        ] = frame.draws()
        else {
            panic!("expected a paragraph, button and fixed decoration")
        };
        assert_eq!(size.height, origin.y);
        mouse(6., origin.y.get() + 4., false)
    };
    let old = button(&before);
    let new = button(&after);
    assert!(new.position.y > old.position.y);
    assert_eq!(before.common_draw_edges(&after), (0, 1));
    let click = |ui: &mut Ui, sample| -> Result<()> {
        ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?;
        Ok(())
    };
    click(&mut ui, new)?;
    assert_eq!(*ui.context().read(clicks)?, 0);
    click(&mut ui, old)?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    ui.accept_pointer_frame(after.into_pointer_frame())?;
    click(&mut ui, old)?;
    assert_eq!(*ui.context().read(clicks)?, 1);
    click(&mut ui, new)?;
    assert_eq!(*ui.context().read(clicks)?, 2);
    Ok(())
}

#[test]
fn wrapping_reveals_clipped_hits_with_the_presented_text() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let short = "Audio";
    let long = "Audio settings and output device settings";
    let label = ui.context().signal(SharedString::from(short));
    let clicks = ui.context().signal(0);
    let handle = TextSelectionHandle::new();
    let selection = handle.clone();
    let view = ui.mount(component(move |_| {
        div()
            .child(
                div()
                    .w(px(140.))
                    .overflow_hidden()
                    .rounded(px(12.))
                    .child(
                        text(label)
                            .w_full()
                            .line_height(px(20.))
                            .whitespace_normal()
                            .selection_handle(&selection),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(40.))
                            .left(px(0.))
                            .size(px(20.))
                            .overflow_hidden()
                            .child(
                                div()
                                    .size(px(20.))
                                    .bg(rgb(0x225588))
                                    .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
                            ),
                    )
                    .child(
                        text("Info")
                            .absolute()
                            .top(px(40.))
                            .left(px(40.))
                            .line_height(px(16.)),
                    ),
            )
            .child(div().absolute().top(px(96.)).size(px(8.)).bg(rgb(0x778899)))
    }))?;
    let size = Size {
        width: px(200.),
        height: px(120.),
    };
    for value in [short, long, short] {
        ui.context().set(label, value.into())?;
        step_frame(&mut ui, view, size)?;
    }
    let hit = |ui: &mut Ui, x, y| -> Result<bool> {
        let before = *ui.context().read(clicks)?;
        let p = mouse(x, y, false);
        ui.dispatch_pointer(view, PointerInput::Down(p, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(p, PointerButton::Primary))?;
        Ok(*ui.context().read(clicks)? > before)
    };
    let mut previous = step_frame(&mut ui, view, size)?;
    let mut presented = short;
    for (value, height) in [(long, 60.), (short, 20.), (long, 60.)] {
        ui.context().set(label, value.into())?;
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        assert_eq!(previous.common_draw_edges(&frame), (0, 1));
        let [
            solor::Draw::Text {
                clip: Some(clip), ..
            },
            revealed @ ..,
            solor::Draw::Fill { .. },
        ] = frame.draws()
        else {
            panic!("expected clipped text")
        };
        if value == long {
            assert!(matches!(
                revealed,
                [solor::Draw::Fill { .. }, solor::Draw::Text { .. }]
            ));
        } else {
            assert!(revealed.is_empty());
        }
        assert_eq!(clip.y, Some(px(0.)..px(height)));
        let rounded = clip.rounded.as_ref().unwrap().iter().next().unwrap();
        assert_eq!(rounded.size.height, px(height));
        let ranges = handle.range_geometry(0..value.len()).unwrap();
        assert!(ranges.last().unwrap().visible_bounds.is_some());
        assert_eq!(hit(&mut ui, 10., 50.)?, presented == long);
        ui.accept_pointer_frame(frame.pointer_frame().clone())?;
        previous = frame;
        assert!(!hit(&mut ui, 1., 59.)?);
        assert_eq!(hit(&mut ui, 10., 50.)?, value == long);
        presented = value;
    }
    Ok(())
}
