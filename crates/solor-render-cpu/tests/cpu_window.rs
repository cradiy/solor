//! A mounted window routes against the last successfully submitted allocation.
use std::time::Duration;
use std::{cell::Cell, rc::Rc};

use anyhow::Result;
use solor::{
    Styled, Ui, component, div,
    layout::{Origin, Size},
    platform::{WindowEvent, WindowHandler},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta},
    px,
    raster::RasterScale,
    rgb,
};
use solor_render_cpu::CpuWindow;

#[test]
fn native_text_edits_repaint_the_focused_field() -> Result<()> {
    use solor::keyboard::{KeyEvent, KeyState, NamedKey};
    use solor::text::{Preedit, TextInputEvent, TextInputState};
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|cx| {
            let input = cx.signal(TextInputState::default());
            div()
                .child(div().size(px(4.)).text_input(input).paint(move |cx| {
                    let state = cx.read(input)?;
                    let color = if state.preedit().is_some() {
                        0x112233
                    } else if state.text() == "你" {
                        0x228833
                    } else {
                        0
                    };
                    cx.fill_rect(Default::default(), cx.size, rgb(color))
                }))
                .child(div().focusable())
        }),
    )?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    let draw = |w: &mut CpuWindow| -> Result<[u8; 4]> {
        let frame = w.frame(
            Size {
                width: px(8.),
                height: px(8.),
            },
            RasterScale::ONE,
        )?;
        let pixel = frame.rgba[..4].try_into()?;
        w.frame_submitted()?;
        Ok(pixel)
    };
    let tab = || WindowEvent::Key(KeyEvent::new(NamedKey::Tab.into(), KeyState::Down));
    let editor_position = Origin {
        x: px(1.),
        y: px(1.),
    };
    draw(&mut window)?;
    assert!(!window.focused_text_input_hit(editor_position));
    window.event(tab())?;
    assert!(window.focused_text_input_hit(editor_position));
    assert!(!window.focused_text_input_hit(Origin {
        x: px(7.),
        y: px(7.)
    }));
    let first = window.text_input_session().unwrap();
    window.event(WindowEvent::TextInput(TextInputEvent::Preedit(Preedit {
        text: "ni".into(),
        selection: None,
    })))?;
    assert_eq!(draw(&mut window)?, [17, 34, 51, 255]);
    window.event(WindowEvent::TextInput(TextInputEvent::Commit("你".into())))?;
    assert_eq!(draw(&mut window)?, [34, 136, 51, 255]);
    assert_eq!(window.surrounding_text(4000).unwrap().text(), "你");
    window.event(WindowEvent::TextInput(TextInputEvent::DeleteSurrounding {
        before: 3,
        after: 0,
    }))?;
    assert_eq!(draw(&mut window)?, [0, 0, 0, 255]);
    window.event(tab())?;
    assert_eq!(window.text_input_session(), None);
    window.event(tab())?;
    let current = window.text_input_session().unwrap();
    assert_ne!(current, first);
    assert!(!window.edit_text_input(first, |_| panic!("stale editor was edited"))?);
    assert!(window.text_input_state(first)?.is_none());
    assert!(window.edit_text_input(current, |state| {
        state.commit("current");
        Ok(true)
    })?);
    assert_eq!(window.text_input_state(current)?.unwrap().text(), "current");
    Ok(())
}

#[test]
fn text_input_geometry_follows_the_submitted_frame_and_focus_session() -> Result<()> {
    use solor::keyboard::{KeyEvent, KeyState, NamedKey};
    use solor::text::{TextInputState, TextSelection};

    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|cx| {
            let input = cx.signal(TextInputState::new("abc"));
            div().child(
                div()
                    .w_full()
                    .h(px(24.))
                    .text_input(input)
                    .child(solor::text(input)),
            )
        }),
    )?;
    let small = Size {
        width: px(64.),
        height: px(32.),
    };
    let large = Size {
        width: px(96.),
        ..small
    };
    window.event(WindowEvent::KeyboardFocus(true))?;
    window.frame(small, RasterScale::ONE)?;
    window.frame_submitted()?;
    window.event(WindowEvent::Key(KeyEvent::new(
        NamedKey::Tab.into(),
        KeyState::Down,
    )))?;
    let session = window.text_input_session().unwrap();
    assert!(window.caret_bounds().is_none());
    window.frame(small, RasterScale::ONE)?;
    window.frame_submitted()?;
    let original_caret = window.caret_bounds().unwrap();
    let original_editor = window.text_input_bounds(session).unwrap();
    let original_selection = window.text_input_selection_bounds(session).unwrap();
    assert_eq!(original_selection.anchor, Some(original_caret));
    assert_eq!(
        window.text_input_offset(session, original_caret.origin),
        Some(3)
    );

    window.edit_text_input(session, |state| {
        state.select(TextSelection { anchor: 3, head: 0 })?;
        Ok(true)
    })?;
    window.frame(large, RasterScale::ONE)?;
    assert_eq!(window.caret_bounds(), Some(original_caret));
    assert_eq!(window.text_input_bounds(session), Some(original_editor));
    assert_eq!(
        window.text_input_selection_bounds(session),
        Some(original_selection)
    );
    window.frame(large, RasterScale::ONE)?;
    window.frame_submitted()?;
    assert!(window.caret_bounds().unwrap().origin.x < original_caret.origin.x);
    assert!(window.text_input_bounds(session).unwrap().size.width > original_editor.size.width);
    let selection = window.text_input_selection_bounds(session).unwrap();
    assert_eq!(selection.anchor, Some(original_caret));
    assert_eq!(
        window.text_input_offset(session, selection.head.unwrap().origin),
        Some(0)
    );

    window.event(WindowEvent::KeyboardFocus(false))?;
    assert_eq!(window.caret_bounds(), None);
    assert_eq!(window.text_input_bounds(session), None);
    assert_eq!(window.text_input_selection_bounds(session), None);
    assert_eq!(
        window.text_input_offset(session, original_caret.origin),
        None
    );
    Ok(())
}

#[test]
fn text_input_scroll_reveals_clipped_lines_in_submitted_frames() -> Result<()> {
    use solor::style::WhiteSpace;
    use solor::text::TextInputState;

    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|cx| {
            let multiline = cx.signal(TextInputState::new(
                "first\nsecond\nthird\nfourth\nfifth\nsixth",
            ));
            let short = cx.signal(TextInputState::new("short"));
            div()
                .flex_row()
                .child(
                    div()
                        .flex_col()
                        .w(px(96.))
                        .h(px(48.))
                        .overflow_y_scroll()
                        .text_input(multiline)
                        .child(
                            solor::text(multiline)
                                .white_space(WhiteSpace::PreWrap)
                                .line_height(px(16.))
                                .flex_shrink(0.),
                        )
                        .child(div().min_h(px(128.))),
                )
                .child(
                    div()
                        .flex_col()
                        .w(px(96.))
                        .h(px(48.))
                        .overflow_y_scroll()
                        .child(
                            div()
                                .h(px(20.))
                                .flex_shrink(0.)
                                .text_input(short)
                                .child(solor::text(short)),
                        )
                        .child(div().min_h(px(128.))),
                )
        }),
    )?;
    let extent = Size {
        width: px(192.),
        height: px(48.),
    };
    let present = |window: &mut CpuWindow| -> Result<()> {
        window.frame(extent, RasterScale::ONE)?;
        window.frame_submitted()
    };
    let focus = |window: &mut CpuWindow, x| -> Result<u64> {
        let sample = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Touch,
            position: Origin {
                x: px(x),
                y: px(8.),
            },
            modifiers: Default::default(),
        };
        window.event(WindowEvent::Pointer(PointerInput::Down(
            sample,
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            sample,
            PointerButton::Primary,
        )))?;
        Ok(window.text_input_session().unwrap())
    };
    window.event(WindowEvent::KeyboardFocus(true))?;
    present(&mut window)?;
    let session = focus(&mut window, 8.)?;
    let vertical = |y| ScrollDelta {
        y: px(y),
        ..Default::default()
    };
    let initial = window.text_input_scroll_bounds(session).unwrap();
    assert!(!initial.above && initial.below);
    assert!(!window.scroll_text_input(session, vertical(-20.))?);
    let edge = Origin {
        x: px(4.),
        y: px(44.),
    };
    let initial_offset = window.text_input_offset(session, edge).unwrap();

    assert!(window.scroll_text_input(session, vertical(32.))?);
    window.frame(extent, RasterScale::ONE)?;
    assert_eq!(window.text_input_scroll_bounds(session), Some(initial));
    assert_eq!(
        window.text_input_offset(session, edge),
        Some(initial_offset)
    );
    window.frame_submitted()?;
    assert!(window.text_input_offset(session, edge).unwrap() > initial_offset);
    assert!(window.text_input_scroll_bounds(session).unwrap().above);

    assert!(window.scroll_text_input(session, vertical(200.))?);
    present(&mut window)?;
    assert!(!window.text_input_scroll_bounds(session).unwrap().below);
    assert!(!window.scroll_text_input(session, vertical(1.))?);
    assert!(window.text_input_offset(session, edge).unwrap() > initial_offset);
    assert!(window.scroll_text_input(session, vertical(-200.))?);
    present(&mut window)?;
    assert_eq!(window.text_input_scroll_bounds(session), Some(initial));
    assert_eq!(
        window.text_input_offset(session, edge),
        Some(initial_offset)
    );
    let short = focus(&mut window, 100.)?;
    assert_ne!(short, session);
    assert!(!window.scroll_text_input(session, vertical(-10.))?);
    let visible = window.text_input_scroll_bounds(short).unwrap();
    assert!(!visible.above && !visible.below);
    assert!(!window.scroll_text_input(short, vertical(10.))?);
    Ok(())
}

#[test]
fn manual_scroll_after_focus_is_preserved_until_caret_or_text_changes() -> Result<()> {
    use solor::style::WhiteSpace;
    use solor::text::{TextInputState, TextSelection};

    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|cx| {
            let multiline = cx.signal(TextInputState::new(
                "first\nsecond\nthird\nfourth\nfifth\nsixth",
            ));
            div()
                .flex_col()
                .w(px(96.))
                .h(px(48.))
                .overflow_y_scroll()
                .text_input(multiline)
                .child(
                    solor::text(multiline)
                        .white_space(WhiteSpace::PreWrap)
                        .line_height(px(16.))
                        .flex_shrink(0.),
                )
                .child(div().min_h(px(128.)))
        }),
    )?;
    let extent = Size {
        width: px(96.),
        height: px(48.),
    };
    let present = |window: &mut CpuWindow| -> Result<()> {
        window.frame(extent, RasterScale::ONE)?;
        window.frame_submitted()
    };
    let sample = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Touch,
        position: Origin {
            x: px(8.),
            y: px(8.),
        },
        modifiers: Default::default(),
    };

    window.event(WindowEvent::KeyboardFocus(true))?;
    present(&mut window)?;
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample,
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample,
        PointerButton::Primary,
    )))?;
    let session = window.text_input_session().unwrap();
    let edge = Origin {
        x: px(4.),
        y: px(44.),
    };
    let initial_offset = window.text_input_offset(session, edge).unwrap();

    // Scroll away from the caret immediately after focusing, before the next layout.
    assert!(window.scroll_text_input(
        session,
        ScrollDelta {
            y: px(64.),
            ..Default::default()
        },
    )?);
    present(&mut window)?;
    assert!(window.text_input_scroll_bounds(session).unwrap().above);
    assert!(window.text_input_offset(session, edge).unwrap() > initial_offset);

    // Moving the caret / editing text on line 1 must still auto-reveal the caret.
    window.edit_text_input(session, |state| {
        state.select(TextSelection::caret(0))?;
        state.commit("!");
        Ok(true)
    })?;
    present(&mut window)?;
    assert!(!window.text_input_scroll_bounds(session).unwrap().above);
    assert_eq!(
        window.text_input_offset(session, edge),
        Some(initial_offset + 1)
    );
    Ok(())
}

#[test]
fn horizontal_text_scroll_keeps_the_moving_anchor_in_long_text() -> Result<()> {
    use solor::style::{TextOverflow, WhiteSpace};
    use solor::text::{CaretMove, TextInputState, TextSelection};

    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|cx| {
            let input = cx.signal(TextInputState::new("éø".repeat(2400)));
            div().h(px(28.)).overflow_hidden().text_input(input).child(
                solor::text(input)
                    .white_space(WhiteSpace::Pre)
                    .text_overflow(TextOverflow::Clip),
            )
        }),
    )?;
    let extent = Size {
        width: px(112.),
        height: px(28.),
    };
    let render = |window: &mut CpuWindow| -> Result<()> {
        window.frame(extent, RasterScale::ONE)?;
        window.frame_submitted()
    };
    window.event(WindowEvent::KeyboardFocus(true))?;
    render(&mut window)?;
    let sample = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Touch,
        position: Origin {
            x: px(12.),
            y: px(8.),
        },
        modifiers: Default::default(),
    };
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample,
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample,
        PointerButton::Primary,
    )))?;
    let session = window.text_input_session().unwrap();
    window.edit_text_input(session, |state| {
        state.select_revealing_anchor(TextSelection {
            anchor: 0,
            head: 64,
        })?;
        Ok(true)
    })?;
    render(&mut window)?;
    let geometry = window.text_input_selection_bounds(session).unwrap();
    assert!(geometry.anchor.is_some() && geometry.head.is_none());
    window.edit_text_input(session, |state| {
        state.select_revealing_anchor(TextSelection {
            anchor: 4800,
            head: 0,
        })?;
        Ok(true)
    })?;
    render(&mut window)?;
    let geometry = window.text_input_selection_bounds(session).unwrap();
    assert!(geometry.anchor.is_some() && geometry.head.is_none());
    let viewport = window.text_input_scroll_bounds(session).unwrap();
    assert!(viewport.left && viewport.right);
    let right = Origin {
        x: viewport.bounds.origin.x + viewport.bounds.size.width - px(1.),
        y: px(8.),
    };
    let scroll = |x| ScrollDelta {
        x: px(x),
        ..Default::default()
    };
    let mut offset = window.text_input_offset(session, right).unwrap();
    let initial = offset;
    for step in 0..8 {
        assert!(window.scroll_text_input(session, scroll(32.))?);
        let frame = window.frame(extent, RasterScale::ONE)?;
        if step == 0 {
            assert!(!frame.damage.is_empty());
        }
        assert_eq!(window.text_input_offset(session, right), Some(offset));
        window.frame_submitted()?;
        let next = window.text_input_offset(session, right).unwrap();
        assert!(next > offset);
        window.edit_text_input(session, |state| {
            state.select_revealing_anchor(TextSelection {
                anchor: next,
                head: state.selection().head,
            })?;
            Ok(true)
        })?;
        // Apply the next edge tick before presenting the updated selection, as the Android host does.
        offset = next;
    }
    render(&mut window)?;
    assert!(offset > initial);
    assert_eq!(
        window.text_input_state(session)?.unwrap().selection(),
        TextSelection {
            anchor: offset,
            head: 0
        }
    );
    assert!(
        window
            .text_input_selection_bounds(session)
            .unwrap()
            .anchor
            .is_some()
    );

    window.edit_text_input(session, |state| {
        state.move_caret(CaretMove::End);
        Ok(true)
    })?;
    render(&mut window)?;
    let end = window.text_input_state(session)?.unwrap().text().len();
    assert_eq!(window.text_input_offset(session, right), Some(end));
    assert!(!window.scroll_text_input(session, scroll(32.))?);
    assert!(window.scroll_text_input(session, scroll(-32.))?);
    render(&mut window)?;
    assert!(window.text_input_offset(session, right).unwrap() < end);
    window.frame(
        Size {
            width: px(96.),
            ..extent
        },
        RasterScale::ONE,
    )?;
    window.frame_submitted()?;
    assert!(window.caret_bounds().is_some());
    Ok(())
}

#[test]
fn rejected_resize_keeps_old_hit_geometry_until_retry_is_submitted() -> Result<()> {
    let clicks = Rc::new(Cell::new(0));
    let observed = clicks.clone();
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(move |cx| {
            let visible = cx.signal(false);
            div()
                .flex_col()
                .child(div().w_full().h(px(10.0)).on_click(move |cx| {
                    observed.set(observed.get() + 1);
                    cx.update(visible, |open| *open = !*open)
                }))
                .child_when(visible, || div().w_full().h(px(10.0)).bg(rgb(0xff0000)))
        }),
    )?;
    let small = Size {
        width: px(32.0),
        height: px(20.0),
    };
    let large = Size {
        width: px(64.0),
        ..small
    };
    let click = |window: &mut CpuWindow, x| -> Result<bool> {
        let p = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin {
                x: px(x),
                y: px(5.0),
            },
            modifiers: Default::default(),
        };
        window.event(WindowEvent::Pointer(PointerInput::Down(
            p,
            PointerButton::Primary,
        )))?;
        window
            .event(WindowEvent::Pointer(PointerInput::Up(
                p,
                PointerButton::Primary,
            )))
            .map(|response| response.redraw)
    };
    window.frame(small, RasterScale::ONE)?;
    window.frame_submitted()?;
    assert!(
        !window
            .event(WindowEvent::FrameReady(Duration::ZERO))?
            .redraw
    );

    window.frame(large, RasterScale::ONE)?;
    // The platform rejects this buffer. A failed preparation supersedes it, too.
    assert!(window.frame(large, RasterScale(0.0)).is_err());
    assert!(!click(&mut window, 48.0)?);
    assert_eq!(clicks.get(), 0);
    assert!(click(&mut window, 12.0)?);
    let retry = window.frame(large, RasterScale::ONE)?;
    let sample = (15 * retry.size.width as usize + 48) * 4;
    assert_eq!(&retry.rgba[sample..sample + 4], [255, 0, 0, 255]);
    assert!(!click(&mut window, 48.0)?);
    window.frame_submitted()?;
    assert!(click(&mut window, 48.0)?);
    assert_eq!(clicks.get(), 2);
    let closed = window.frame(large, RasterScale::ONE)?;
    assert_eq!(&closed.rgba[sample..sample + 4], [255; 4]);
    window.frame_submitted()?;
    assert!(
        !window
            .event(WindowEvent::FrameReady(Duration::ZERO))?
            .redraw
    );
    Ok(())
}

fn click(window: &mut CpuWindow, x: f32, y: f32) -> Result<()> {
    let p = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    };
    window.event(WindowEvent::Pointer(PointerInput::Down(
        p,
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        p,
        PointerButton::Primary,
    )))?;
    Ok(())
}

#[test]
fn in_flight_frames_publish_hits_in_presentation_order() -> Result<()> {
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let mut window = CpuWindow::mount(
        ui,
        component(move |_| {
            div().child(
                div()
                    .relative()
                    .left(solor::percent(25.))
                    .size(px(20.))
                    .bg(rgb(0xff0000))
                    .on_click(move |cx| cx.update(clicks, |count| *count += 1)),
            )
        }),
    )?;
    let size = |width| Size {
        width: px(width),
        height: px(40.),
    };
    let (_, a) = window.prepare_frame(size(40.), RasterScale::ONE)?;
    let (_, late) = window.prepare_frame(size(40.), RasterScale::ONE)?;
    let (_, b) = window.prepare_frame(size(280.), RasterScale::ONE)?;
    assert!(window.accept_frame(a)?);
    click(&mut window, 20., 8.)?;
    assert_eq!(*window.context().read(clicks)?, 1);
    click(&mut window, 80., 8.)?;
    assert_eq!(*window.context().read(clicks)?, 1);
    assert!(window.accept_frame(b)?);
    assert!(!window.accept_frame(late)?);
    click(&mut window, 20., 8.)?;
    assert_eq!(*window.context().read(clicks)?, 1);
    click(&mut window, 80., 8.)?;
    assert_eq!(*window.context().read(clicks)?, 2);
    Ok(())
}

#[test]
fn changing_only_an_ancestor_clip_repairs_old_pixels_and_publishes_hits_on_submission() -> Result<()>
{
    use solor::raster::Clip;
    use solor::style::PointerEvents;
    let clicks = Rc::new(Cell::new(0));
    let seen = clicks.clone();
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(move |cx| {
            let narrow = cx.signal(false);
            div()
                .items_stretch()
                .child(
                    div()
                        .flex_row()
                        .child(
                            div().flex_1().h(px(10.0)).overflow_hidden().child(
                                div()
                                    .min_w(px(80.0))
                                    .h(px(10.0))
                                    .bg(rgb(0xaa2211))
                                    .on_click(move |_| {
                                        seen.set(seen.get() + 1);
                                        Ok(())
                                    }),
                            ),
                        )
                        .child_when(narrow, || {
                            div().w(px(32.0)).pointer_events(PointerEvents::None)
                        }),
                )
                .child(
                    div()
                        .h(px(10.0))
                        .on_click(move |cx| cx.update(narrow, |n| *n = !*n)),
                )
        }),
    )?;
    let size = Size {
        width: px(64.0),
        height: px(24.0),
    };
    let sample = 4 * (5 * 64 + 48);
    let wide = window.frame(size, RasterScale::ONE)?;
    assert_eq!(&wide.rgba[sample..sample + 4], [0xaa, 0x22, 0x11, 255]);
    window.frame_submitted()?;
    click(&mut window, 4.0, 15.0)?;
    let narrow = window.frame(size, RasterScale::ONE)?;
    assert_eq!(
        narrow.damage.bounds(),
        Some(Clip {
            left: 0,
            top: 0,
            right: 64,
            bottom: 10
        })
    );
    assert_eq!(&narrow.rgba[sample..sample + 4], [255; 4]);
    click(&mut window, 48.0, 5.0)?;
    assert_eq!(clicks.get(), 1);
    // Retry a discarded submission and compare the full repair with its pending image.
    let retry = window.frame(size, RasterScale::ONE)?;
    assert_eq!(&retry.rgba[sample..sample + 4], [255; 4]);
    window.frame_submitted()?;
    click(&mut window, 48.0, 5.0)?;
    click(&mut window, 16.0, 5.0)?;
    assert_eq!(clicks.get(), 2);
    assert!(window.frame(size, RasterScale::ONE)?.damage.is_empty());
    window.frame_submitted()?;

    let resized = window.frame(
        Size {
            width: px(48.0),
            ..size
        },
        RasterScale::ONE,
    )?;
    assert_eq!(&resized.rgba[8 * 4..9 * 4], [0xaa, 0x22, 0x11, 255]);
    assert_eq!(&resized.rgba[24 * 4..25 * 4], [255; 4]);
    click(&mut window, 24.0, 5.0)?;
    assert_eq!(clicks.get(), 3);
    window.frame_submitted()?;
    click(&mut window, 24.0, 5.0)?;
    assert_eq!(clicks.get(), 3);
    Ok(())
}

#[test]
fn window_keys_follow_focus_and_retire_with_their_controls() -> Result<()> {
    use solor::keyboard::{KeyEvent, KeyState, Modifiers, NamedKey};

    let transitions = Rc::new(Cell::new(0));
    let observed = transitions.clone();
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(move |cx| {
            let shown = cx.signal(true);
            let attached = cx.signal(true);
            div()
                .flex_row()
                .child(
                    div()
                        .focusable()
                        .visible_when(shown)
                        .size(px(20.))
                        .on_key_down(move |event, cx| {
                            assert_eq!(event.key, NamedKey::Enter.into());
                            assert!(event.modifiers.shift);
                            cx.set(shown, false)
                        }),
                )
                .child_when(attached, move || {
                    let observed = observed.clone();
                    div().focusable().size(px(20.)).on_key_up(move |_, cx| {
                        observed.set(observed.get() + 1);
                        cx.set(attached, false)
                    })
                })
        }),
    )?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    let submit = |window: &mut CpuWindow| -> Result<()> {
        window.frame(
            Size {
                width: px(60.),
                height: px(24.),
            },
            RasterScale::ONE,
        )?;
        window.frame_submitted()
    };
    let press = |window: &mut CpuWindow, x| -> Result<()> {
        let pointer = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin {
                x: px(x),
                y: px(2.),
            },
            modifiers: Modifiers::default(),
        };
        window.event(WindowEvent::Pointer(PointerInput::Down(
            pointer,
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            pointer,
            PointerButton::Primary,
        )))?;
        Ok(())
    };
    let key = |window: &mut CpuWindow, state| -> Result<bool> {
        Ok(window
            .event(WindowEvent::Key(KeyEvent {
                modifiers: Modifiers {
                    shift: true,
                    ..Default::default()
                },
                ..KeyEvent::new(NamedKey::Enter.into(), state)
            }))?
            .redraw)
    };

    submit(&mut window)?;
    assert!(!key(&mut window, KeyState::Down)?);
    press(&mut window, 2.)?;
    press(&mut window, 22.)?;
    assert!(!key(&mut window, KeyState::Down)?);
    assert!(key(&mut window, KeyState::Up)?);
    submit(&mut window)?;
    assert!(!key(&mut window, KeyState::Up)?);
    assert_eq!(transitions.get(), 1);
    window.event(WindowEvent::Key(KeyEvent::new(
        NamedKey::Tab.into(),
        KeyState::Down,
    )))?;
    assert!(key(&mut window, KeyState::Down)?);
    submit(&mut window)?;
    assert!(!key(&mut window, KeyState::Down)?);
    Ok(())
}

#[test]
fn focus_indicator_moves_over_hover_backgrounds_and_under_content() -> Result<()> {
    use solor::keyboard::{KeyEvent, KeyState, NamedKey};
    use solor::{PaintContext, Rgba};

    let idle = rgb(0x282929);
    let hover = rgb(0x5d6666);
    let focus = rgb(0x31558a);
    let ink = rgb(0xffffdd);
    let indicator = move |cx: &mut PaintContext<'_>| {
        cx.fill(cx.size, focus);
        Ok(())
    };
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(move |cx| {
            let bg = cx.signal(idle);
            div()
                .flex_row()
                .child(
                    div()
                        .size(px(20.))
                        .bg(bg)
                        .p(px(4.))
                        .focus_indicator(indicator)
                        .on_hover(move |inside, cx| cx.set(bg, if inside { hover } else { idle }))
                        .child(div().size(px(4.)).bg(ink)),
                )
                .child(div().size(px(20.)).bg(idle).focus_indicator(indicator))
        }),
    )?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    let render = |window: &mut CpuWindow, expected: [Rgba; 3]| -> Result<()> {
        let frame = window.frame(
            Size {
                width: px(40.),
                height: px(20.),
            },
            RasterScale::ONE,
        )?;
        for ((x, y), color) in [(1, 1), (5, 5), (21, 1)].into_iter().zip(expected) {
            let i = (y * 40 + x) * 4;
            assert_eq!(
                frame.rgba[i..i + 4],
                [color.red, color.green, color.blue, color.alpha]
            );
        }
        window.frame_submitted()
    };
    let sample = |x| PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(x),
            y: px(1.),
        },
        modifiers: Default::default(),
    };
    let tab = || WindowEvent::Key(KeyEvent::new(NamedKey::Tab.into(), KeyState::Down));
    render(&mut window, [idle, ink, idle])?;
    assert!(
        window
            .event(WindowEvent::Pointer(PointerInput::Move(sample(1.))))?
            .redraw
    );
    render(&mut window, [hover, ink, idle])?;
    assert!(window.event(tab())?.redraw);
    render(&mut window, [focus, ink, idle])?;
    assert!(window.event(tab())?.redraw);
    render(&mut window, [hover, ink, focus])?;
    assert!(
        window
            .event(WindowEvent::Pointer(PointerInput::Down(
                sample(21.),
                PointerButton::Primary
            )))?
            .redraw
    );
    render(&mut window, [idle, ink, idle])?;
    Ok(())
}

#[test]
fn translucent_layers_repair_to_transparent_without_a_full_repaint() -> Result<()> {
    use solor::{platform::WindowBackground, raster::Clip, rgba};

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let visible = cx.signal(true);
            div()
                .on_frame_when(visible, move |_, cx| cx.set(visible, false))
                .child_when(visible, || {
                    div()
                        .size(px(12.0))
                        .rounded(px(4.0))
                        .bg(rgba(0xc8000080))
                        .child(div().size(px(6.0)).bg(rgba(0x0000c880)))
                })
        }),
        WindowBackground::Transparent,
    )?;
    let size = Size {
        width: px(32.0),
        height: px(20.0),
    };
    let frame = window.frame(size, RasterScale::ONE)?;
    let at = |x: usize, y: usize| (y * 32 + x) * 4;
    assert_eq!(frame.rgba[at(4, 4)..][..4], [50, 0, 100, 192]);
    assert_eq!(frame.rgba[at(7, 7)..][..4], [100, 0, 0, 128]);
    assert_eq!(frame.rgba[at(20, 12)..][..4], [0; 4]);
    assert!(
        frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0 && p[3] < 128)
    );
    window.frame_submitted()?;
    window.event(WindowEvent::FrameReady(Duration::ZERO))?;
    let repaired = window.frame(size, RasterScale::ONE)?;
    assert_eq!(
        repaired.damage.bounds(),
        Some(Clip {
            left: 0,
            top: 0,
            right: 12,
            bottom: 12
        })
    );
    assert!(repaired.rgba.iter().all(|&byte| byte == 0));
    Ok(())
}

#[test]
fn variable_length_paint_between_fixed_siblings_matches_full_repaint() -> Result<()> {
    fn scene(count: u32) -> impl solor::Render {
        component(move |cx| {
            let bars = cx.signal(count);
            let fixed = || (0..80).map(|_| div().absolute().size(px(1.)).bg(rgb(0x224488)));
            div()
                .bg(rgb(0x102030))
                .on_frame(move |t, cx| cx.set(bars, t.as_secs() as u32))
                .children(fixed())
                .child(div().size(px(8.)).paint(move |cx| {
                    let count = *cx.read(bars)?;
                    for i in 0..count {
                        let origin = Origin {
                            x: px(2. + i as f32),
                            y: px(1.),
                        };
                        cx.fill_rect(
                            origin,
                            Size {
                                width: px(1.),
                                height: px(4.),
                            },
                            rgb(0xff8800),
                        )?;
                    }
                    Ok(())
                }))
                .children(fixed())
        })
    }

    let size = Size {
        width: px(12.),
        height: px(8.),
    };
    let mut window = CpuWindow::mount(Ui::new(), scene(0))?;
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    for count in [1, 4, 0, 3] {
        window.event(WindowEvent::FrameReady(Duration::from_secs(count)))?;
        let frame = window.frame(size, RasterScale::ONE)?;
        let mut reference = CpuWindow::mount(Ui::new(), scene(count as u32))?;
        let full = reference.frame(size, RasterScale::ONE)?;
        assert!(!frame.damage.is_empty());
        assert_ne!(frame.damage, full.damage);
        assert_eq!(frame.rgba, full.rgba);
        window.frame_submitted()?;
    }
    Ok(())
}

#[test]
fn frame_timing_tracks_render_attempts_independently_of_presentation() -> Result<()> {
    let mut window = CpuWindow::mount(Ui::new(), component(|_| div().bg(rgb(0x114477))))?;
    let size = Size {
        width: px(40.),
        height: px(40.),
    };
    let samples = Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = samples.clone();
    let subscription = window
        .context()
        .observe_frame_timing(move |s| sink.borrow_mut().push(s));

    let (_, first) = window.prepare_frame(size, RasterScale::ONE)?;
    let (_, latest) = window.prepare_frame(size, RasterScale::ONE)?;
    let sequences = (first.sequence(), latest.sequence());
    assert!(window.accept_frame(latest)?);
    assert!(!window.accept_frame(first)?);
    drop(subscription);
    window.frame(size, RasterScale::ONE)?;

    let samples = samples.borrow();
    assert_eq!(samples.len(), 2);
    assert_eq!((samples[0].sequence, samples[1].sequence), sequences);
    assert!(samples[0].geometry_changes > 0);
    assert_eq!(samples[1].geometry_changes, 0);
    for sample in samples.iter() {
        assert_eq!(sample.draw_count, 1);
        assert!(sample.submission.is_none());
        assert!(sample.total >= sample.flush + sample.layout + sample.record + sample.render);
    }
    Ok(())
}

#[test]
fn trim_idle_and_hidden_release_caches_and_reproduce_identical_pixels() -> Result<()> {
    use solor::{layout::Query, style::Typography};

    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|_| {
            div().w_full().h_full().bg(rgb(0x182030)).child(
                div()
                    .size(px(48.))
                    .rounded(px(8.))
                    .bg(rgb(0x2d6cdf))
                    .shadow([
                        solor::style::BoxShadow::new(px(0.), px(2.), solor::rgba(0x00000080))
                            .blur(px(6.)),
                    ])
                    .child(solor::text("Hi")),
            )
        }),
    )?;
    let size = Size {
        width: px(96.),
        height: px(64.),
    };
    let baseline = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;

    let shaper = window.text_shaper().expect("mounted text shaper");
    shaper.shape_text("Cached", &Typography::default(), Query::Natural)?;
    assert_eq!(shaper.cache_usage().0, 1);

    window.trim_idle();
    assert_eq!(shaper.cache_usage(), (0, 0));
    let after_idle = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;
    assert_eq!(after_idle, baseline);

    shaper.shape_text("Cached", &Typography::default(), Query::Natural)?;
    assert_eq!(shaper.cache_usage().0, 1);

    window.trim_hidden();
    assert_eq!(shaper.cache_usage(), (0, 0));
    let after_hidden = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;
    assert_eq!(after_hidden, baseline);
    Ok(())
}
