//! Pointer navigation through the same mounted window used by the native launcher.
use anyhow::Result;
use solor::clipboard::{ClipboardRead, PlatformClipboard};
use solor::{
    WindowControl,
    keyboard::{Key, KeyEvent, KeyState, NamedKey},
    layout::{Origin, Size},
    platform::{WindowEvent, WindowHandler},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    raster::RasterScale,
};
use solor_render_cpu::CpuWindow;
use std::{cell::RefCell, rc::Rc, time::Duration};

fn gallery() -> Result<(solor::Ui, impl solor::Render)> {
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    solor_gallery::gallery(solor::Ui::with_font(font.to_vec())?)
}

#[test]
fn typography_sample_displays_keyboard_and_composed_text() -> Result<()> {
    use solor::text::{Preedit, TextInputEvent};
    let (ui, root) = gallery()?;
    let mut window = CpuWindow::mount(ui, root)?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    let size = Size {
        width: px(800.),
        height: px(560.),
    };
    let render = |w: &mut CpuWindow| -> Result<_> {
        let frame = w.frame(size, RasterScale::ONE)?;
        let pixels = frame.rgba[230 * 800 * 4..320 * 800 * 4].to_vec();
        w.frame_submitted()?;
        Ok(pixels)
    };
    let key = |key, repeat| {
        WindowEvent::Key(KeyEvent {
            key,
            state: KeyState::Down,
            repeat,
            modifiers: Default::default(),
        })
    };
    render(&mut window)?;
    open_typography(
        &mut window,
        Size {
            width: px(800.),
            height: px(560.),
        },
    )?;
    click(&mut window, 345., 245.)?;
    let original = render(&mut window)?;
    let original_caret = window.caret_bounds().expect("focused sample caret");
    assert_eq!(window.surrounding_text(32).unwrap().text(), "Aa");
    assert!(window.event(WindowEvent::KeyboardFocus(false))?.redraw);
    assert_ne!(render(&mut window)?, original);
    assert!(window.caret_bounds().is_none());
    assert!(window.event(WindowEvent::KeyboardFocus(true))?.redraw);
    assert_eq!(render(&mut window)?, original);
    assert_eq!(window.caret_bounds(), Some(original_caret));
    for repeat in [false, true, true] {
        window.event(key(Key::from("e\u{301}"), repeat))?;
    }
    assert_eq!(
        window.surrounding_text(64).unwrap().text(),
        "Aae\u{301}e\u{301}e\u{301}"
    );
    assert_ne!(render(&mut window)?, original);
    assert!(window.caret_bounds().unwrap().origin.x > original_caret.origin.x);
    for repeat in [false, true, true] {
        window.event(key(Key::Backspace, repeat))?;
    }
    assert_eq!(render(&mut window)?, original);
    assert_eq!(window.caret_bounds(), Some(original_caret));
    window.event(WindowEvent::TextInput(TextInputEvent::Preedit(Preedit {
        text: "zhong".into(),
        selection: None,
    })))?;
    let composing = render(&mut window)?;
    assert_ne!(composing, original);
    let preedit_caret = window.caret_bounds().unwrap();
    window.event(WindowEvent::TextInput(TextInputEvent::Preedit(Preedit {
        text: "zhong".into(),
        selection: Some(solor::text::TextSelection::caret(5)),
    })))?;
    assert_ne!(render(&mut window)?, composing);
    assert_eq!(window.caret_bounds(), Some(preedit_caret));
    assert_eq!(window.surrounding_text(32).unwrap().text(), "Aa");
    window.event(WindowEvent::TextInput(TextInputEvent::Commit("中".into())))?;
    assert_ne!(render(&mut window)?, composing);
    assert_eq!(window.surrounding_text(32).unwrap().text(), "Aa中");
    let long = "中文".repeat(900);
    window.event(WindowEvent::TextInput(TextInputEvent::Commit(long.clone())))?;
    render(&mut window)?;
    assert!(window.caret_bounds().is_some());
    assert_eq!(
        window.surrounding_text(8192).unwrap().text(),
        format!("Aa中{long}")
    );
    let end = window.caret_bounds().unwrap();
    window.event(key(Key::Home, false))?;
    render(&mut window)?;
    let start = window.caret_bounds().unwrap();
    assert!(start.origin.x < end.origin.x);
    assert_eq!(window.surrounding_text(8192).unwrap().selection().head, 0);
    click(
        &mut window,
        original_caret.origin.x.get(),
        start.origin.y.get() + 10.,
    )?;
    assert_eq!(window.surrounding_text(8192).unwrap().selection().head, 2);
    window.event(key(Key::ArrowRight, false))?;
    assert_eq!(
        window.surrounding_text(8192).unwrap().selection().head,
        "Aa中".len()
    );
    window.event(key(Key::End, false))?;
    render(&mut window)?;
    assert_eq!(window.caret_bounds(), Some(end));
    click(&mut window, end.origin.x.get(), end.origin.y.get() + 10.)?;
    let state = window.surrounding_text(8192).unwrap();
    assert_eq!(state.selection().head, state.text().len());
    window.event(key(Key::ArrowLeft, false))?;
    window.event(key(Key::Delete, false))?;
    assert!(
        window
            .surrounding_text(8192)
            .unwrap()
            .text()
            .ends_with("中")
    );
    Ok(())
}

#[test]
fn keyboard_selection_highlights_and_replaces_complete_graphemes() -> Result<()> {
    use solor::text::{TextInputEvent, TextSelection};

    let (ui, root) = gallery()?;
    let mut window = CpuWindow::mount(ui, root)?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    let size = Size {
        width: px(800.),
        height: px(560.),
    };
    let render = |window: &mut CpuWindow| -> Result<usize> {
        let frame = window.frame(size, RasterScale::ONE)?;
        let selected = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| **p == [0x62, 0x55, 0x81, 255])
            .count();
        window.frame_submitted()?;
        Ok(selected)
    };
    let press = |w: &mut CpuWindow, key, shift| -> Result<()> {
        w.event(WindowEvent::Key(KeyEvent {
            key,
            state: KeyState::Down,
            repeat: false,
            modifiers: solor::keyboard::Modifiers {
                shift,
                ..Default::default()
            },
        }))?;
        Ok(())
    };
    render(&mut window)?;
    open_typography(
        &mut window,
        Size {
            width: px(800.),
            height: px(560.),
        },
    )?;
    click(&mut window, 345., 245.)?;
    press(&mut window, Key::End, false)?;
    window.event(WindowEvent::TextInput(TextInputEvent::Commit(
        "e\u{301}中".into(),
    )))?;
    let plain = render(&mut window)?;
    press(&mut window, Key::ArrowLeft, true)?;
    press(&mut window, Key::ArrowLeft, true)?;
    let end = "Aae\u{301}中".len();
    assert_eq!(
        window.surrounding_text(64).unwrap().selection(),
        TextSelection {
            anchor: end,
            head: 2
        }
    );
    assert!(render(&mut window)? > plain);
    press(&mut window, Key::End, true)?;
    assert_eq!(render(&mut window)?, plain);
    press(&mut window, Key::Home, true)?;
    window.event(WindowEvent::TextInput(TextInputEvent::Commit("字".into())))?;
    let input = window.surrounding_text(64).unwrap();
    assert_eq!(input.text(), "字");
    assert_eq!(input.selection(), TextSelection::caret("字".len()));
    assert_eq!(render(&mut window)?, plain);
    Ok(())
}

#[derive(Default)]
struct TextClipboard(RefCell<String>);

impl PlatformClipboard for TextClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        self.0.replace(text);
        Ok(())
    }
    fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
        let text = self.0.borrow().clone();
        let mut pending = true;
        Ok(Box::pin(std::future::poll_fn(move |cx| {
            if std::mem::take(&mut pending) {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(Ok(Some(text.clone())))
            }
        })))
    }
}

#[test]
fn cut_keeps_the_selection_until_the_clipboard_accepts_it() -> Result<()> {
    let (ui, root) = gallery()?;
    let clipboard = ui.clipboard();
    let contents = Rc::new(TextClipboard::default());
    let mut window = CpuWindow::mount(ui, root)?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    window.set_clipboard(contents.clone());
    window.frame(
        Size {
            width: px(800.),
            height: px(560.),
        },
        RasterScale::ONE,
    )?;
    window.frame_submitted()?;
    open_typography(
        &mut window,
        Size {
            width: px(800.),
            height: px(560.),
        },
    )?;
    click(&mut window, 345., 245.)?;
    window.event(WindowEvent::TextInput(solor::text::TextInputEvent::Commit(
        "中".into(),
    )))?;
    let shortcut = |ch| {
        WindowEvent::Key(KeyEvent {
            key: Key::Character(ch),
            state: KeyState::Down,
            repeat: false,
            modifiers: solor::keyboard::Modifiers::secondary_key(),
        })
    };
    window.event(shortcut('a'))?;
    clipboard.set_text_limit(Some(4));
    window.event(shortcut('x'))?;
    let selected = window.surrounding_text(32).unwrap();
    assert_eq!(selected.text(), "Aa中");
    assert_eq!(selected.selection().range(), 0.."Aa中".len());

    clipboard.set_text_limit(Some(5));
    window.event(shortcut('x'))?;
    assert_eq!(window.surrounding_text(32).unwrap().text(), "");
    assert_eq!(*contents.0.borrow(), "Aa中");
    Ok(())
}

#[test]
fn paste_requires_the_original_text_focus_even_after_returning_to_the_field() -> Result<()> {
    use std::task::Waker;
    let (ui, root) = gallery()?;
    let mut window = CpuWindow::mount(ui, root)?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    window.set_clipboard(Rc::new(TextClipboard(RefCell::new("中".into()))));
    let size = Size {
        width: px(800.),
        height: px(560.),
    };
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    open_typography(
        &mut window,
        Size {
            width: px(800.),
            height: px(560.),
        },
    )?;
    click(&mut window, 345., 245.)?;
    let paste = || {
        WindowEvent::Key(KeyEvent {
            key: Key::Character('v'),
            state: KeyState::Down,
            repeat: false,
            modifiers: solor::keyboard::Modifiers::secondary_key(),
        })
    };
    window.event(paste())?;
    window.event(WindowEvent::Key(KeyEvent {
        key: Key::Tab,
        state: KeyState::Down,
        repeat: false,
        modifiers: Default::default(),
    }))?;
    click(&mut window, 345., 245.)?;
    window.poll_tasks(Waker::noop())?;
    assert_eq!(window.surrounding_text(32).unwrap().text(), "Aa");
    window.event(WindowEvent::Key(KeyEvent {
        key: Key::End,
        state: KeyState::Down,
        repeat: false,
        modifiers: Default::default(),
    }))?;
    window.event(paste())?;
    window.poll_tasks(Waker::noop())?;
    assert_eq!(window.surrounding_text(32).unwrap().text(), "Aa中");
    Ok(())
}

fn open_typography(window: &mut CpuWindow, size: Size) -> Result<()> {
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    click(window, 60., 334.)?;
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    Ok(())
}

fn click(window: &mut CpuWindow, x: f32, y: f32) -> Result<()> {
    let point = mouse_at(x, y);
    for input in [
        PointerInput::Down(point, PointerButton::Primary),
        PointerInput::Up(point, PointerButton::Primary),
    ] {
        assert_eq!(
            window.event(WindowEvent::Pointer(input))?.window_control,
            None
        );
    }
    Ok(())
}

#[test]
fn controls_change_the_specimen_and_choices_survive_navigation() -> Result<()> {
    let size = Size {
        width: px(964.0),
        height: px(560.0),
    };
    let specimen = |window: &mut CpuWindow| -> Result<Vec<u8>> {
        let frame = window.frame(size, RasterScale::ONE)?;
        let stride = frame.size.width as usize * 4;
        let pixels = frame.rgba[240 * stride..350 * stride]
            .chunks_exact(stride)
            .flat_map(|row| row[164 * 4..944 * 4].iter().copied())
            .collect();
        window.frame_submitted()?;
        Ok(pixels)
    };
    let (ui, gallery) = gallery()?;
    let mut window = CpuWindow::mount(ui, gallery)?;
    open_typography(&mut window, size)?;
    let normal = specimen(&mut window)?;
    click(&mut window, 463., 385.)?;
    let wide = specimen(&mut window)?;
    assert!(normal != wide, "letter spacing must change the specimen");
    click(&mut window, 60., 377.)?;
    let linear = specimen(&mut window)?;
    assert!(linear != wide, "Paint must replace the typography specimen");
    click(&mut window, 331.0, 154.0)?;
    let radial = specimen(&mut window)?;
    assert!(radial != linear, "radial and linear gradients must differ");
    click(&mut window, 336.0, 188.0)?;
    let checked = specimen(&mut window)?;
    click(&mut window, 427.0, 188.0)?;
    let striped = specimen(&mut window)?;
    assert!(radial != checked && checked != striped && striped != radial);
    click(&mut window, 268.0, 154.0)?;
    let striped_linear = specimen(&mut window)?;
    assert!(striped_linear != striped && striped_linear != linear);
    click(&mut window, 60., 424.)?;
    let center = specimen(&mut window)?;
    assert!(
        center != striped_linear,
        "Layout must replace the paint specimen"
    );
    click(&mut window, 379.0, 154.0)?;
    assert!(
        center != specimen(&mut window)?,
        "justify must reposition the items"
    );
    click(&mut window, 60., 334.)?;
    assert!(
        wide == specimen(&mut window)?,
        "returning should preserve the selected tracking"
    );
    click(&mut window, 60., 377.)?;
    assert!(striped_linear == specimen(&mut window)?);
    click(&mut window, 266.0, 188.0)?;
    assert!(linear == specimen(&mut window)?);

    click(&mut window, 342.0, 225.0)?;
    let even_odd = specimen(&mut window)?;
    click(&mut window, 414.0, 225.0)?;
    let nonzero = specimen(&mut window)?;
    let at = |x: usize| ((335 - 240) * 780 + x) * 4;
    let center = at(400)..at(400) + 4;
    let left = at(326)..at(326) + 4;
    assert_eq!(even_odd[center.clone()], [0x26, 0x23, 0x36, 255]);
    assert_ne!(even_odd[center.clone()], nonzero[center]);
    assert_eq!(even_odd[left.clone()], nonzero[left.clone()]);
    click(&mut window, 331.0, 154.0)?;
    assert_ne!(nonzero[left.clone()], specimen(&mut window)?[left]);
    click(&mut window, 524.0, 225.0)?;
    let radial_map = specimen(&mut window)?;
    click(&mut window, 268.0, 154.0)?;
    let linear_map = specimen(&mut window)?;
    let sky = |x: usize| ((304 - 240) * 780 + x) * 4;
    for x in [100, 472] {
        let pixel = sky(x)..sky(x) + 4;
        assert_ne!(linear_map[pixel.clone()], radial_map[pixel]);
    }
    let ridge = |x: usize| ((344 - 240) * 780 + x) * 4;
    assert_eq!(linear_map[ridge(111)..ridge(111) + 4], [113, 146, 137, 255]);
    assert_ne!(
        linear_map[ridge(111)..ridge(111) + 4],
        linear_map[ridge(483)..ridge(483) + 4]
    );
    Ok(())
}

#[test]
fn startup_keyboard_navigation_keeps_focus_on_the_activated_tab() -> Result<()> {
    use anyhow::Context as _;

    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    ui.set_window_keyboard_focus(view, true)?;
    let key = |ui: &mut solor::Ui, key: Key| -> Result<()> {
        for state in [KeyState::Down, KeyState::Up] {
            ui.dispatch_key(
                view,
                &KeyEvent {
                    key: key.clone(),
                    state,
                    repeat: false,
                    modifiers: Default::default(),
                },
            )?;
        }
        Ok(())
    };
    let original = submit_labels(&mut ui, view).context("render initial Gallery page")?;
    assert!(!original.iter().any(|label| label.as_str() == "#000000"));
    // The header design switch is one Tab stop ahead of the section rail.
    for _ in 0..4 {
        key(&mut ui, Key::Tab)?;
    }
    let lists = ui.focused(view)?.expect("Lists tab has focus");
    submit_labels(&mut ui, view)?;
    key(&mut ui, Key::Enter)?;
    let labels = submit_labels(&mut ui, view).context("render Lists after Enter")?;
    assert!(labels.iter().any(|label| label.as_str() == "#000000"));
    assert_eq!(ui.focused(view)?, Some(lists));

    key(&mut ui, Key::Tab)?;
    submit_labels(&mut ui, view)?;
    key(&mut ui, Key::Space)?;
    submit_labels(&mut ui, view).context("render Markets after Space")?;
    assert!(
        ui.record_frame(view)?.requests_animation_frame(),
        "Markets should start its live feed"
    );
    Ok(())
}

#[test]
fn submitted_header_starts_window_drag() -> Result<()> {
    let (ui, gallery) = gallery()?;
    let mut window = CpuWindow::mount(ui, gallery)?;
    let point = |x| PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(x),
            y: px(29.0),
        },
        modifiers: Default::default(),
    };
    let drag = PointerInput::Down(point(250.0), PointerButton::Primary);
    window.frame(
        Size {
            width: px(800.0),
            height: px(560.0),
        },
        RasterScale::ONE,
    )?;
    assert_eq!(
        window.event(WindowEvent::Pointer(drag))?.window_control,
        None
    );
    window.frame_submitted()?;
    assert_eq!(
        window.event(WindowEvent::Pointer(drag))?.window_control,
        Some(WindowControl::Drag)
    );

    Ok(())
}

fn market_window(scale: RasterScale) -> Result<(CpuWindow, Size)> {
    let size = Size {
        width: px(800.0),
        height: px(560.0),
    };
    let (ui, root) = gallery()?;
    let mut window = CpuWindow::mount(ui, root)?;
    window.event(WindowEvent::KeyboardFocus(true))?;
    window.frame(size, scale)?;
    window.frame_submitted()?;
    click(&mut window, 60.0, 218.0)?;
    window.frame(size, scale)?;
    window.frame_submitted()?;
    Ok((window, size))
}

#[test]
fn market_advances_freezes_and_retires_its_frame_listener() -> Result<()> {
    let scale = RasterScale::ONE;
    let (mut window, size) = market_window(scale)?;
    let sample = |window: &mut CpuWindow| -> Result<Vec<u8>> {
        let frame = window.frame(size, scale)?;
        let stride = frame.size.width as usize * 4;
        let pixels = frame.rgba[280 * stride..500 * stride].to_vec();
        window.frame_submitted()?;
        Ok(pixels)
    };
    assert!(
        window
            .event(WindowEvent::FrameReady(Duration::ZERO))?
            .redraw
    );
    let previous = sample(&mut window)?;
    assert!(
        window
            .event(WindowEvent::FrameReady(Duration::ZERO))?
            .redraw
    );
    let latest = sample(&mut window)?;
    assert!(previous != latest);
    click(&mut window, 750.0, 85.0)?;
    // The preceding submission may still have a callback in flight at pause.
    window.event(WindowEvent::FrameReady(Duration::from_secs(2)))?;
    let paused = sample(&mut window)?;
    assert!(paused == latest);
    assert!(
        !window
            .event(WindowEvent::FrameReady(Duration::ZERO))?
            .redraw
    );
    assert!(paused == sample(&mut window)?);
    let scroll = |window: &mut CpuWindow, x, dy| -> Result<bool> {
        let sample = mouse_at(x, 330.0);
        let delta = solor::pointer::ScrollDelta {
            x: px(0.0),
            y: px(dy),
        };
        Ok(window
            .event(WindowEvent::Pointer(PointerInput::Scroll(sample, delta)))?
            .redraw)
    };
    assert!(!scroll(&mut window, 90.0, -12.0)?);
    let move_to = |window: &mut CpuWindow, x| -> Result<bool> {
        let mouse = mouse_at(x, 330.0);
        Ok(window
            .event(WindowEvent::Pointer(PointerInput::Move(mouse)))?
            .redraw)
    };
    assert!(move_to(&mut window, 480.0)?);
    let guide = sample(&mut window)?;
    let changed: Vec<_> = guide
        .as_chunks::<4>()
        .0
        .iter()
        .zip(paused.as_chunks::<4>().0)
        .enumerate()
        .filter_map(|(i, (a, b))| (a != b).then_some(i % 800))
        .collect();
    assert!(changed.len() >= 100);
    assert!(changed.iter().all(|x| x.abs_diff(480) <= 8));
    assert!(!move_to(&mut window, 480.01)?);
    assert!(move_to(&mut window, 550.0)?);
    assert!(guide != sample(&mut window)?);
    assert!(move_to(&mut window, 480.0)?);
    sample(&mut window)?;
    assert!(scroll(&mut window, 480.0, -200.0)?);
    assert!(guide != sample(&mut window)?);
    assert!(!scroll(&mut window, 480.0, -1.0)?);
    assert!(
        !window
            .event(WindowEvent::FrameReady(Duration::from_secs(3)))?
            .redraw
    );
    assert!(scroll(&mut window, 480.0, 200.0)?);
    assert!(guide == sample(&mut window)?);
    assert!(move_to(&mut window, 90.0)?);
    assert!(paused == sample(&mut window)?);
    click(&mut window, 260.0, 233.0)?;
    assert!(paused != sample(&mut window)?);
    assert!(
        !window
            .event(WindowEvent::FrameReady(Duration::ZERO))?
            .redraw
    );
    for key in [NamedKey::Tab, NamedKey::Enter] {
        assert!(
            window
                .event(WindowEvent::Key(KeyEvent {
                    key: key.into(),
                    state: KeyState::Down,
                    repeat: false,
                    modifiers: solor::keyboard::Modifiers {
                        shift: key == NamedKey::Tab,
                        ..Default::default()
                    },
                }))?
                .redraw
        );
        sample(&mut window)?;
    }
    assert!(
        window
            .event(WindowEvent::FrameReady(Duration::ZERO))?
            .redraw
    );
    click(&mut window, 60.0, 334.0)?;
    sample(&mut window)?;
    assert!(
        !window
            .event(WindowEvent::FrameReady(Duration::ZERO))?
            .redraw
    );
    Ok(())
}

#[test]
#[ignore = "release throughput measurement"]
fn market_frame_cost() -> Result<()> {
    use std::time::Instant;
    for scale in [RasterScale::ONE, RasterScale(1.5)] {
        for inspecting in [false, true] {
            let (mut window, size) = market_window(scale)?;
            if inspecting {
                window.event(WindowEvent::Pointer(PointerInput::Move(mouse_at(
                    480.0, 330.0,
                ))))?;
                window.frame(size, scale)?;
                window.frame_submitted()?;
            }
            let mut costs = Vec::with_capacity(360);
            let clock = Instant::now();
            for frame in 0..392 {
                let start = Instant::now();
                assert!(
                    window
                        .event(WindowEvent::FrameReady(start.duration_since(clock)))?
                        .redraw
                );
                assert!(!window.frame(size, scale)?.damage.is_empty());
                window.frame_submitted()?;
                if frame >= 32 {
                    costs.push(start.elapsed());
                }
            }
            let frames_per_second =
                costs.len() as f64 / costs.iter().sum::<Duration>().as_secs_f64();
            costs.sort_unstable();
            let over = costs
                .iter()
                .filter(|&&d| d > Duration::from_secs_f64(1.0 / 120.0))
                .count();
            eprintln!(
                "800x560 scale={} inspecting={inspecting} unpaced CPU throughput={frames_per_second:.0} frames/s, frame work p50={:?} p95={:?} p99={:?} over 120 Hz budget={over}/{}",
                scale.0,
                costs[179],
                costs[341],
                costs[356],
                costs.len()
            );
        }
    }
    Ok(())
}

fn visit_live_draws<'a>(draws: &'a [solor::Draw], f: &mut impl FnMut(&'a solor::Draw)) {
    for draw in draws {
        match draw {
            solor::Draw::LayerPair { inputs, .. } => visit_live_draws(&inputs[1], f),
            solor::Draw::Group { draws, .. } => visit_live_draws(draws, f),
            other => f(other),
        }
    }
}

fn submit_labels(ui: &mut solor::Ui, view: solor::ViewId) -> Result<Vec<solor::SharedString>> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(800.0),
            height: px(560.0),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let mut labels = Vec::new();
    visit_live_draws(frame.draws(), &mut |draw| {
        if let solor::Draw::Text { paragraph, .. } = draw {
            labels.push(paragraph.text.clone());
        }
    });
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    Ok(labels)
}

fn mouse_at(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn label_target(frame: &solor::ViewFrame, name: &str) -> Option<PointerSample> {
    let mut found = None;
    visit_live_draws(frame.draws(), &mut |draw| {
        if found.is_some() {
            return;
        }
        let solor::Draw::Text {
            paragraph,
            origin,
            clip,
            ..
        } = draw
        else {
            return;
        };
        if paragraph.text.as_str() != name {
            return;
        }
        let target = mouse_at(origin.x.get() + 3.0, origin.y.get() + 5.0);
        let visible = clip.as_ref().is_none_or(|clip| {
            clip.x
                .as_ref()
                .is_none_or(|x| x.contains(&target.position.x))
                && clip
                    .y
                    .as_ref()
                    .is_none_or(|y| y.contains(&target.position.y))
        });
        if visible {
            found = Some(target);
        }
    });
    found
}

fn click_label(ui: &mut solor::Ui, view: solor::ViewId, name: &str) -> Result<PointerSample> {
    let target = label_target(&ui.record_frame(view)?, name)
        .ok_or_else(|| anyhow::anyhow!("missing visible label {name}"))?;
    for input in [
        PointerInput::Down(target, PointerButton::Primary),
        PointerInput::Up(target, PointerButton::Primary),
    ] {
        ui.dispatch_pointer(view, input)?;
    }
    Ok(target)
}

#[test]
fn atlas_scrubs_across_the_color_space_and_returns_to_idle() -> Result<()> {
    use solor::{Draw, pointer::ScrollDelta};
    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "Lists")?;
    let labels = submit_labels(&mut ui, view)?;
    assert!(labels.iter().any(|s| s.as_str() == "#000000"));
    assert!((2..20).contains(&labels.iter().filter(|s| s.starts_with('#')).count()));
    let rail = ui
        .record_frame(view)?
        .draws()
        .iter()
        .find_map(|draw| match draw {
            Draw::Fill { origin, size, .. } if size.height == px(4.0) && size.width > px(100.0) => {
                Some((*origin, *size))
            }
            _ => None,
        })
        .expect("seek rail");
    let (start, size) = rail;
    let midpoint = mouse_at((start.x + size.width / 2.0).get(), start.y.get() + 2.0);
    ui.dispatch_pointer(view, PointerInput::Down(midpoint, PointerButton::Primary))?;
    let halfway = submit_labels(&mut ui, view)?;
    assert!(halfway.iter().any(|s| s.as_str() == "#000001"));
    let outside = mouse_at(860.0, 400.0);
    ui.dispatch_pointer(view, PointerInput::Move(outside))?;
    assert!(
        submit_labels(&mut ui, view)?
            .iter()
            .any(|s| s.as_str() == "#FFFFFF")
    );
    ui.dispatch_pointer(view, PointerInput::Up(outside, PointerButton::Primary))?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(view, PointerInput::Move(midpoint))?;
    assert!(
        submit_labels(&mut ui, view)?
            .iter()
            .any(|s| s.as_str() == "#FFFFFF")
    );
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_at(240.0, 220.0),
            ScrollDelta {
                x: px(0.0),
                y: px(-167_772_160.0), // One quarter of the color rows.
            },
        ),
    )?;
    assert!(
        !submit_labels(&mut ui, view)?
            .iter()
            .any(|s| s.as_str() == "#FFFFFF")
    );
    submit_labels(&mut ui, view)?;
    let thumb = ui
        .record_frame(view)?
        .draws()
        .iter()
        .find_map(|draw| match draw {
            Draw::Fill { origin, size, .. }
                if size.width == px(12.0) && size.height == px(12.0) =>
            {
                Some(origin.x + size.width / 2.0)
            }
            _ => None,
        })
        .expect("seek thumb");
    assert!((thumb - start.x - size.width * 0.75).get().abs() < 0.5);
    assert!(ui.next_redraw(view).is_none());
    for (key, swatch) in [(Key::Home, "#000000"), (Key::End, "#FFFFFF")] {
        let press = KeyEvent {
            key,
            state: KeyState::Down,
            repeat: false,
            modifiers: Default::default(),
        };
        assert!(ui.dispatch_key(view, &press)?);
        assert!(
            submit_labels(&mut ui, view)?
                .iter()
                .any(|s| s.as_str() == swatch)
        );
    }
    click_label(&mut ui, view, "Lists")?;
    let home = KeyEvent {
        key: Key::Home,
        state: KeyState::Down,
        repeat: false,
        modifiers: Default::default(),
    };
    assert!(!ui.dispatch_key(view, &home)?);
    assert!(
        submit_labels(&mut ui, view)?
            .iter()
            .any(|s| s.as_str() == "#FFFFFF")
    );
    Ok(())
}

#[test]
fn atlas_scroll_keys_move_visible_rows_and_pages_between_frames() -> Result<()> {
    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "Lists")?;
    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "#000000")?;
    let press = |ui: &mut solor::Ui, key| -> Result<()> {
        assert!(ui.dispatch_key(
            view,
            &KeyEvent {
                state: KeyState::Down,
                repeat: false,
                modifiers: Default::default(),
                key,
            }
        )?);
        Ok(())
    };
    for key in [Key::End, Key::Home, Key::ArrowDown, Key::ArrowDown] {
        press(&mut ui, key)?;
    }
    submit_labels(&mut ui, view)?;
    let frame = ui.record_frame(view)?;
    assert!(label_target(&frame, "#008000").is_some());
    assert!(label_target(&frame, "#800000").is_none());
    press(&mut ui, Key::ArrowUp)?;
    submit_labels(&mut ui, view)?;
    let start = label_target(&ui.record_frame(view)?, "#800000").unwrap();

    press(&mut ui, Key::PageDown)?;
    submit_labels(&mut ui, view)?;
    assert!(label_target(&ui.record_frame(view)?, "#800000").is_none());
    press(&mut ui, Key::PageUp)?;
    submit_labels(&mut ui, view)?;
    assert_eq!(
        label_target(&ui.record_frame(view)?, "#800000"),
        Some(start)
    );
    Ok(())
}

fn market_view() -> Result<(solor::Ui, solor::ViewId)> {
    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    open_market(&mut ui, view)?;
    Ok((ui, view))
}

fn open_market(ui: &mut solor::Ui, view: solor::ViewId) -> Result<()> {
    submit_labels(ui, view)?;
    let point = label_target(&ui.record_frame(view)?, "Markets").unwrap();
    for input in [
        PointerInput::Down(point, PointerButton::Primary),
        PointerInput::Up(point, PointerButton::Primary),
    ] {
        ui.dispatch_pointer(view, input)?;
    }
    Ok(())
}

#[test]
fn market_zoom_passes_unused_scroll_to_its_container() -> Result<()> {
    use solor::{Styled, component, div, pointer::ScrollDelta};
    use std::{cell::RefCell, rc::Rc};

    let (mut ui, root) = gallery()?;
    let passed = Rc::new(RefCell::new(Vec::new()));
    let view = ui.mount(component(|_| {
        let passed = passed.clone();
        div()
            .items_stretch()
            .on_scroll(move |event, _| {
                passed.borrow_mut().push(event.delta);
                Ok(())
            })
            .child(root)
    }))?;
    open_market(&mut ui, view)?;
    submit_labels(&mut ui, view)?;
    let frame = ui.record_frame(view)?;
    let point = frame
        .draws()
        .iter()
        .find_map(|draw| match draw {
            solor::Draw::Polyline {
                origin, contours, ..
            } => {
                let points = contours.first()?;
                let p = points[points.len() / 2];
                Some(mouse_at((origin.x + p.x).get(), (origin.y + p.y).get()))
            }
            _ => None,
        })
        .expect("market price line");
    let delta = |x, y| ScrollDelta { x: px(x), y: px(y) };
    // The first half pixel adjusts continuous zoom without changing the rounded label.
    for (input, labels, remainder) in [
        (delta(1.25, -0.5), "96 samples", Some(delta(1.25, 0.0))),
        (delta(0.0, -0.75), "95 samples", None),
        (delta(-3.5, 4.0), "96 samples", Some(delta(-3.5, 2.75))),
        (delta(0.0, -170.25), "12 samples", Some(delta(0.0, -2.25))),
        (delta(-0.5, -0.75), "12 samples", Some(delta(-0.5, -0.75))),
    ] {
        ui.dispatch_pointer(view, PointerInput::Scroll(point, input))?;
        assert_eq!(passed.take().as_slice(), remainder.as_slice());
        assert!(
            submit_labels(&mut ui, view)?
                .iter()
                .any(|s| s.as_str() == labels)
        );
    }
    ui.dispatch_pointer(view, PointerInput::Down(point, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(point, PointerButton::Primary))?;
    let zoom = |ui: &mut solor::Ui, key, count: usize| -> Result<()> {
        assert!(ui.dispatch_key(
            view,
            &KeyEvent {
                key,
                state: KeyState::Down,
                repeat: false,
                modifiers: Default::default(),
            }
        )?);
        let label = format!("{count} samples");
        assert!(submit_labels(ui, view)?.iter().any(|s| s.as_str() == label));
        let frame = ui.record_frame(view)?;
        let lengths: Vec<_> = frame
            .draws()
            .iter()
            .filter_map(|draw| match draw {
                solor::Draw::Polyline { contours, .. } => Some(contours.first()?.len()),
                _ => None,
            })
            .collect();
        assert_eq!(lengths, [count, count]);
        Ok(())
    };
    zoom(&mut ui, Key::ArrowDown, 24)?;
    ui.dispatch_pointer(view, PointerInput::Scroll(point, delta(0.0, -1.0)))?;
    zoom(&mut ui, Key::ArrowDown, 47)?;
    zoom(&mut ui, Key::ArrowUp, 24)?;
    Ok(())
}

#[test]
fn resized_market_keeps_the_inspection_marker_under_a_stationary_mouse() -> Result<()> {
    use solor::Draw;

    let (mut ui, view) = market_view()?;
    submit_labels(&mut ui, view)?;
    let pause = mouse_at(750.0, 85.0);
    ui.dispatch_pointer(view, PointerInput::Down(pause, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(pause, PointerButton::Primary))?;
    let mouse = mouse_at(550.0, 330.0);
    ui.dispatch_pointer(view, PointerInput::Move(mouse))?;
    submit_labels(&mut ui, view)?;

    let resized = Size {
        width: px(1000.0),
        height: px(560.0),
    };
    ui.layout(view, resized)?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    ui.flush()?;
    ui.layout(view, resized)?;
    let frame = ui.record_frame(view)?;
    let expected = frame
        .draws()
        .iter()
        .find_map(|draw| {
            let Draw::Polyline {
                origin, contours, ..
            } = draw
            else {
                return None;
            };
            contours
                .first()?
                .iter()
                .map(|p| origin.x + p.x)
                .min_by(|a, b| {
                    (a.get() - mouse.position.x.get())
                        .abs()
                        .total_cmp(&(b.get() - mouse.position.x.get()).abs())
                })
        })
        .expect("nearest market sample");
    let marker = frame
        .draws()
        .iter()
        .find_map(|draw| match draw {
            Draw::Fill { origin, size, .. } if size.width == px(5.0) && size.height == px(5.0) => {
                Some(origin.x + px(2.5))
            }
            _ => None,
        })
        .expect("inspection marker");
    assert_eq!(marker, expected);
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    assert!(ui.next_redraw(view).is_none());
    Ok(())
}

#[test]
fn inspected_price_and_average_follow_the_sample_as_it_moves_through_history() -> Result<()> {
    let (mut ui, view) = market_view()?;
    submit_labels(&mut ui, view)?;
    let frame = ui.record_frame(view)?;
    let (left, right) = frame
        .draws()
        .iter()
        .find_map(|draw| {
            let solor::Draw::Polyline {
                origin, contours, ..
            } = draw
            else {
                return None;
            };
            let points = contours.first()?;
            Some((origin.x + points.first()?.x, origin.x + points.last()?.x))
        })
        .expect("market price line");
    let right = mouse_at(right.get(), 330.0);
    let left = mouse_at(left.get(), 330.0);
    let readout = |ui: &mut solor::Ui| -> Result<_> {
        submit_labels(ui, view)?
            .into_iter()
            .find(|text| text.starts_with("Price ") && text.contains("MA "))
            .ok_or_else(|| anyhow::anyhow!("missing inspected price and moving average"))
    };
    ui.dispatch_pointer(view, PointerInput::Move(right))?;
    let initial = readout(&mut ui)?;
    for tick in 1..=11 {
        ui.dispatch_frame(view, Duration::from_millis(tick * 8))?;
        submit_labels(&mut ui, view)?;
    }
    let latest = readout(&mut ui)?;
    assert_ne!(initial, latest);
    ui.dispatch_pointer(view, PointerInput::Move(left))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            left,
            solor::pointer::ScrollDelta {
                x: px(0.0),
                y: px(-200.0),
            },
        ),
    )?;
    assert_eq!(initial, readout(&mut ui)?);
    ui.dispatch_pointer(view, PointerInput::Down(left, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(left, PointerButton::Primary))?;
    let key = |ui: &mut solor::Ui, key| -> Result<()> {
        assert!(ui.dispatch_key(
            view,
            &KeyEvent {
                key,
                state: KeyState::Down,
                repeat: false,
                modifiers: Default::default(),
            }
        )?);
        Ok(())
    };
    key(&mut ui, Key::ArrowRight)?;
    let adjacent = readout(&mut ui)?;
    let next = mouse_at(
        left.position.x.get() + (right.position.x - left.position.x).get() / 11.,
        330.,
    );
    ui.dispatch_pointer(view, PointerInput::Move(next))?;
    assert_eq!(readout(&mut ui)?, adjacent);
    key(&mut ui, Key::ArrowLeft)?;
    assert_eq!(readout(&mut ui)?, initial);
    key(&mut ui, Key::ArrowDown)?;
    key(&mut ui, Key::Home)?;
    key(&mut ui, Key::ArrowUp)?;
    assert_eq!(readout(&mut ui)?, initial);
    key(&mut ui, Key::End)?;
    assert_eq!(readout(&mut ui)?, latest);
    key(&mut ui, Key::Escape)?;
    assert!(
        submit_labels(&mut ui, view)?
            .iter()
            .any(|label| label.as_str() == "Hover or Left/Right to inspect")
    );
    Ok(())
}

#[test]
fn fps_readout_uses_elapsed_callback_intervals() -> Result<()> {
    let (mut ui, view) = market_view()?;
    assert!(
        submit_labels(&mut ui, view)?
            .iter()
            .any(|label| label.as_str() == "--")
    );
    for millis in [1000, 1050, 1600, 1900, 2250] {
        ui.dispatch_frame(view, Duration::from_millis(millis))?;
        let labels = submit_labels(&mut ui, view)?;
        let expected = if millis < 2250 { "--" } else { "3.2" };
        assert!(
            labels
                .windows(2)
                .any(|pair| pair[0] == "Callback FPS" && pair[1] == expected)
        );
    }
    Ok(())
}

#[test]
fn sparse_market_repairs_match_full_redraw_at_fractional_scale() -> Result<()> {
    let scale = RasterScale(1.5);
    let (mut cached, size) = market_window(scale)?;
    let (mut full, _) = market_window(scale)?;
    let mut saw_sparse_damage = false;
    for tick in 1..=24 {
        let time = Duration::from_millis(tick * 8);
        cached.event(WindowEvent::FrameReady(time))?;
        full.event(WindowEvent::FrameReady(time))?;
        let repaired = cached.frame(size, scale)?;
        saw_sparse_damage |= repaired.damage.rects().len() > 1;
        // Discard the prepared reference frame to force a fresh surface at the same tick.
        full.frame(size, scale)?;
        let reference = full.frame(size, scale)?;
        assert!(
            repaired.rgba == reference.rgba,
            "pixel mismatch at tick {tick}"
        );
        cached.frame_submitted()?;
        full.frame_submitted()?;
    }
    assert!(saw_sparse_damage);
    Ok(())
}

#[test]
fn compact_market_scrolls_the_watchlist_below_its_header() -> Result<()> {
    let (mut ui, view) = market_view()?;
    let viewport = Size {
        width: px(800.0),
        height: px(320.0),
    };
    let submit = |ui: &mut solor::Ui, detail: &str| -> Result<_> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        let label = |name, watchlist| {
            frame.draws().iter().find_map(|draw| match draw {
                solor::Draw::Text {
                    origin, paragraph, ..
                } if paragraph.text.as_str() == name && (origin.x < px(374.)) == watchlist => {
                    Some(*origin)
                }
                _ => None,
            })
        };
        assert!(
            label(detail, false).is_some(),
            "detail should show {detail}"
        );
        let positions = (
            label("Watchlist", true).expect("fixed header"),
            label("QBFG", true),
        );
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok(positions)
    };
    let (header, last) = submit(&mut ui, "ORBX")?;
    assert!(last.is_none());
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_at(header.x.get(), header.y.get() + 60.0),
            solor::pointer::ScrollDelta {
                x: px(0.0),
                y: px(400.0),
            },
        ),
    )?;
    let (scrolled_header, scrolled_last) = submit(&mut ui, "ORBX")?;
    let scrolled_last = scrolled_last.expect("last quote enters the viewport");
    assert_eq!(scrolled_header, header);
    assert!(scrolled_last.y < viewport.height && scrolled_last.y > header.y);
    let target = mouse_at(scrolled_last.x.get() + 2.0, scrolled_last.y.get() + 4.0);
    for input in [
        PointerInput::Down(target, PointerButton::Primary),
        PointerInput::Up(target, PointerButton::Primary),
    ] {
        ui.dispatch_pointer(view, input)?;
    }
    submit(&mut ui, "QBFG")?;
    let press = |ui: &mut solor::Ui, key| -> Result<()> {
        assert!(ui.dispatch_key(
            view,
            &KeyEvent {
                key,
                state: KeyState::Down,
                repeat: false,
                modifiers: Default::default(),
            }
        )?);
        Ok(())
    };
    press(&mut ui, Key::Home)?;
    let (current_header, last) = submit(&mut ui, "ORBX")?;
    assert_eq!(current_header, header);
    assert!(last.is_none());
    press(&mut ui, Key::ArrowDown)?;
    submit(&mut ui, "KLPW")?;
    press(&mut ui, Key::ArrowUp)?;
    submit(&mut ui, "ORBX")?;
    press(&mut ui, Key::End)?;
    let (_, last) = submit(&mut ui, "QBFG")?;
    let last = last.expect("keyboard selection reveals the final watchlist row");
    assert!(last.y < viewport.height && last.y > header.y);
    Ok(())
}

fn open_tone_sheet(ui: &mut solor::Ui, view: solor::ViewId) -> Result<[PointerSample; 2]> {
    submit_labels(ui, view)?;
    let lists = click_label(ui, view, "Lists")?;
    submit_labels(ui, view)?;
    let sheet = click_label(ui, view, "Tone sheet")?;
    Ok([lists, sheet])
}

#[test]
fn tone_sheet_arrow_keys_pan_a_tile_at_a_time_and_keep_the_selection() -> Result<()> {
    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    open_tone_sheet(&mut ui, view)?;
    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "Clay 200")?;
    submit_labels(&mut ui, view)?;
    let anchor = |ui: &solor::Ui| -> Result<Origin> {
        Ok(label_target(&ui.record_frame(view)?, "Amber 200")
            .expect("visible swatch")
            .position)
    };
    let before = anchor(&ui)?;
    let press = |ui: &mut solor::Ui, key| {
        ui.dispatch_key(
            view,
            &KeyEvent {
                key,
                state: KeyState::Down,
                repeat: false,
                modifiers: Default::default(),
            },
        )
    };
    assert!(press(&mut ui, Key::ArrowRight)?);
    assert!(press(&mut ui, Key::ArrowDown)?);
    let labels = submit_labels(&mut ui, view)?;
    let after = anchor(&ui)?;
    assert_eq!(before.x - after.x, px(128.0));
    assert_eq!(before.y - after.y, px(68.0));
    assert!(labels.iter().any(|s| s.starts_with("Clay 200  /  ")));
    assert!(press(&mut ui, Key::ArrowUp)?);
    assert!(press(&mut ui, Key::ArrowLeft)?);
    submit_labels(&mut ui, view)?;
    assert_eq!(anchor(&ui)?, before);
    Ok(())
}

#[test]
fn tone_sheet_keyboard_selection_follows_the_pointer_and_reveals_the_selected_tile() -> Result<()> {
    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    open_tone_sheet(&mut ui, view)?;
    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "Amber 200")?;
    let press = |ui: &mut solor::Ui, key, shift| {
        ui.dispatch_key(
            view,
            &KeyEvent {
                key,
                state: KeyState::Down,
                repeat: false,
                modifiers: solor::keyboard::Modifiers {
                    shift,
                    ..Default::default()
                },
            },
        )
    };
    assert!(press(&mut ui, Key::ArrowRight, true)?);
    assert!(press(&mut ui, Key::ArrowDown, true)?);
    assert!(
        submit_labels(&mut ui, view)?
            .iter()
            .any(|s| s.starts_with("Olive 300  /  "))
    );

    for _ in 0..9 {
        assert!(press(&mut ui, Key::ArrowDown, true)?);
        assert!(press(&mut ui, Key::ArrowRight, true)?);
    }
    let labels = submit_labels(&mut ui, view)?;
    assert!(labels.iter().any(|s| s.as_str() == "Rose 900  /  #503D3F"));
    let frame = ui.record_frame(view)?;
    let label = label_target(&frame, "Rose 900").expect("selected swatch is visible");
    let surface = solor_render_cpu::pixels::Surface::draw_view(
        &frame,
        solor_render_cpu::pixels::DeviceSize {
            width: 800,
            height: 560,
        },
        RasterScale::ONE,
    )?;
    // Sample the label's left padding, clear of the glyphs.
    let pixel = (label.position.y.get() as usize * 800 + label.position.x.get() as usize - 7) * 4;
    assert_eq!(&surface.rgba[pixel..pixel + 4], &[0xde, 0xde, 0xe8, 255]);
    for _ in 0..9 {
        assert!(press(&mut ui, Key::ArrowLeft, false)?);
        assert!(press(&mut ui, Key::ArrowUp, false)?);
    }
    submit_labels(&mut ui, view)?;
    assert!(label_target(&ui.record_frame(view)?, "Rose 900").is_none());
    assert!(press(&mut ui, Key::Tab, true)?);
    assert!(press(&mut ui, Key::Enter, false)?);
    submit_labels(&mut ui, view)?;
    assert!(label_target(&ui.record_frame(view)?, "Rose 900").is_some());
    Ok(())
}

#[test]
fn tone_sheet_selects_the_last_swatch_after_scrolling_both_axes() -> Result<()> {
    use solor::{Draw, pointer::ScrollDelta};
    use solor_render_cpu::pixels::{DeviceSize, Surface};
    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    open_tone_sheet(&mut ui, view)?;
    let labels = submit_labels(&mut ui, view)?;
    assert!(labels.iter().any(|s| s.as_str() == "Clay 100"));
    assert!(label_target(&ui.record_frame(view)?, "Rose 900").is_none());
    let chip = |ui: &solor::Ui| -> Result<Origin> {
        ui.record_frame(view)?
            .draws()
            .iter()
            .find_map(|d| match d {
                Draw::Fill { origin, size, .. }
                    if size.width == px(20.0) && size.height == px(20.0) =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .ok_or_else(|| anyhow::anyhow!("missing selection chip"))
    };
    let fixed = chip(&ui)?;
    let pan = |ui: &mut solor::Ui, distance| -> Result<()> {
        ui.dispatch_pointer(
            view,
            PointerInput::Scroll(
                mouse_at(240.0, 250.0),
                ScrollDelta {
                    x: px(distance),
                    y: px(distance),
                },
            ),
        )?;
        Ok(())
    };
    pan(&mut ui, 2000.0)?;
    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "Rose 900")?;
    let labels = submit_labels(&mut ui, view)?;
    assert!(labels.iter().any(|s| s.as_str() == "Rose 900  /  #503D3F"));
    pan(&mut ui, -2000.0)?;
    let labels = submit_labels(&mut ui, view)?;
    assert!(labels.iter().any(|s| s.as_str() == "Clay 100"));
    assert!(label_target(&ui.record_frame(view)?, "Rose 900").is_none());
    click_label(&mut ui, view, "Show selection")?;
    assert!(ui.next_redraw(view).is_some());
    submit_labels(&mut ui, view)?;
    assert!(label_target(&ui.record_frame(view)?, "Rose 900").is_some());
    assert_eq!(chip(&ui)?, fixed);
    let surface = Surface::draw_view(
        &ui.record_frame(view)?,
        DeviceSize {
            width: 800,
            height: 560,
        },
        RasterScale::ONE,
    )?;
    let at =
        ((fixed.y.get() as usize + 10) * surface.size.width as usize + fixed.x.get() as usize + 10)
            * 4;
    assert_eq!(&surface.rgba[at..at + 4], &[0x50, 0x3d, 0x3f, 255]);
    assert!(ui.next_redraw(view).is_none());
    Ok(())
}

#[test]
#[ignore = "release frame recording measurement"]
fn tone_sheet_recording_cost() -> Result<()> {
    use solor::Draw;
    use std::{hint::black_box, time::Instant};

    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    open_tone_sheet(&mut ui, view)?;
    submit_labels(&mut ui, view)?;
    for (width, height, scrolling) in [
        (800.0, 560.0, true),
        (800.0, 560.0, false),
        (1440.0, 900.0, false),
    ] {
        let size = Size {
            width: px(width),
            height: px(height),
        };
        let mut geometry = Vec::new();
        let mut painting = Vec::new();
        let mut recording = Vec::new();
        let mut total = Vec::new();
        let mut text_commands = 0;
        for i in 0..832 {
            let start = Instant::now();
            if scrolling {
                ui.dispatch_pointer(view, tone_sheet_pan(i))?;
            }
            ui.flush()?;
            ui.layout(view, size)?;
            let record = Instant::now();
            drop(black_box(ui.prepare_pointer_frame(view)?));
            let prepared = Instant::now();
            let frame = black_box(ui.record_frame(view)?);
            let recorded = Instant::now();
            let (draws, pointer) = frame.into_parts();
            ui.accept_pointer_frame(pointer)?;
            let through_accept = start.elapsed();
            if i >= 64 {
                total.push(through_accept);
                geometry.push(prepared - record);
                painting.push(recorded - prepared);
                recording.push(recorded - record);
                text_commands += draws
                    .iter()
                    .filter(|d| matches!(d, Draw::Text { .. }))
                    .count();
            }
        }
        geometry.sort_unstable();
        painting.sort_unstable();
        recording.sort_unstable();
        total.sort_unstable();
        let mid = recording.len() / 2;
        eprintln!(
            "{width}x{height} scrolling={scrolling} text/frame={:.1} geometry_p50_ns={} paint_p50_ns={} record_p50_ns={} input_to_accept_p50_ns={}",
            text_commands as f64 / recording.len() as f64,
            geometry[mid].as_nanos(),
            painting[mid].as_nanos(),
            recording[mid].as_nanos(),
            total[mid].as_nanos()
        );
    }
    Ok(())
}

fn tone_sheet_pan(frame: usize) -> PointerInput {
    let sign = if frame % 128 < 64 { 1.0 } else { -1.0 };
    PointerInput::Scroll(
        mouse_at(320.0, 280.0),
        solor::pointer::ScrollDelta {
            x: px(3.25 * sign),
            y: px(2.75 * sign),
        },
    )
}

#[test]
#[ignore = "release CPU scroll measurement"]
fn tone_sheet_cpu_frame_cost() -> Result<()> {
    use std::{hint::black_box, time::Instant};

    let size = Size {
        width: px(800.0),
        height: px(560.0),
    };
    let navigation = {
        let (mut ui, root) = gallery()?;
        let view = ui.mount(root)?;
        open_tone_sheet(&mut ui, view)?
    };
    for scale in [RasterScale::ONE, RasterScale(1.5)] {
        let (ui, root) = gallery()?;
        let mut window = CpuWindow::mount(ui, root)?;
        window.frame(size, scale)?;
        window.frame_submitted()?;
        for target in navigation {
            click(
                &mut window,
                target.position.x.get(),
                target.position.y.get(),
            )?;
            window.frame(size, scale)?;
            window.frame_submitted()?;
        }
        let mut times = Vec::with_capacity(256);
        for i in 0..320 {
            let start = Instant::now();
            window.event(WindowEvent::Pointer(tone_sheet_pan(i)))?;
            let frame = window.frame(size, scale)?;
            assert!(!frame.damage.is_empty());
            black_box(frame.rgba);
            window.frame_submitted()?;
            if i >= 64 {
                times.push(start.elapsed());
            }
        }
        times.sort_unstable();
        let over_budget = times
            .iter()
            .filter(|t| **t > Duration::from_secs_f64(1.0 / 120.0))
            .count();
        eprintln!(
            "800x560 scale={} scroll CPU frame p50_us={} p95_us={} over_budget={over_budget}/{}",
            scale.0,
            times[127].as_micros(),
            times[243].as_micros(),
            times.len(),
        );
    }
    Ok(())
}

#[test]
fn phone_gallery_opens_the_market_from_the_section_picker() -> Result<()> {
    use solor::platform::{PlatformWindow, WindowHandle};
    struct Phone;
    impl PlatformWindow for Phone {
        fn set_close_guard(&self, _: Rc<dyn Fn() -> bool>) {}
        fn close(&self) {}
        fn is_open(&self) -> bool {
            true
        }
    }
    let host: Rc<dyn PlatformWindow> = Rc::new(Phone);
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let (mut ui, gallery) = solor_gallery::Gallery::prepare(solor::Ui::with_font(font.to_vec())?)?;
    let view = ui.mount(gallery.into_root(Some(WindowHandle::new(Rc::downgrade(&host)))))?;
    let size = Size {
        width: px(360.),
        height: px(640.),
    };
    let present = |ui: &mut solor::Ui, size| -> Result<()> {
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok(())
    };
    let short = Size {
        height: px(350.),
        ..size
    };
    present(&mut ui, short)?;
    assert!(label_target(&ui.record_frame(view)?, "Format the spare memory card").is_none());
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_at(180., 310.),
            solor::pointer::ScrollDelta {
                x: px(0.),
                y: px(400.),
            },
        ),
    )?;
    present(&mut ui, short)?;
    assert!(label_target(&ui.record_frame(view)?, "Format the spare memory card").is_some());
    present(&mut ui, size)?;
    click_label(&mut ui, view, "Notebook")?;
    present(&mut ui, size)?;
    let tree = ui.semantic_tree(view)?;
    let option = tree
        .nodes
        .values()
        .find(|node| {
            node.role == solor::semantics::Role::ListBoxOption
                && node.label.as_deref() == Some("Markets")
        })
        .and_then(|node| node.bounds)
        .expect("market option in the open picker");
    let target = mouse_at(
        (option.origin.x + option.size.width / 2.).get(),
        (option.origin.y + option.size.height / 2.).get(),
    );
    assert!(target.position.x < size.width && target.position.y < size.height);
    for input in [
        PointerInput::Down(target, PointerButton::Primary),
        PointerInput::Up(target, PointerButton::Primary),
    ] {
        ui.dispatch_pointer(view, input)?;
    }
    present(&mut ui, size)?;
    assert!(label_target(&ui.record_frame(view)?, "Price history").is_some());
    Ok(())
}

#[test]
fn design_page_switches_between_neutral_and_material_packs() -> Result<()> {
    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "Design systems")?;
    let neutral = submit_labels(&mut ui, view)?;
    assert!(
        neutral
            .iter()
            .any(|label| label.as_str() == "primary_subtle")
    );
    assert!(
        !neutral
            .iter()
            .any(|label| label.as_str() == "m3_primary_container")
    );
    let fills = |ui: &mut solor::Ui| -> Result<Vec<solor::Fill>> {
        let frame = ui.record_frame(view)?;
        let mut out = Vec::new();
        visit_live_draws(frame.draws(), &mut |draw| {
            if let solor::Draw::Fill { fill, .. } = draw {
                out.push(fill.clone());
            }
        });
        Ok(out)
    };
    let neutral_fills = fills(&mut ui)?;

    // The header switch and the page switch share one selection; click the first visible one.
    click_label(&mut ui, view, "Material 3")?;
    let material = submit_labels(&mut ui, view)?;
    assert!(
        material
            .iter()
            .any(|label| label.as_str() == "m3_primary_container")
    );
    assert_ne!(fills(&mut ui)?, neutral_fills);

    click_label(&mut ui, view, "Dark")?;
    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "Neutral")?;
    let back = submit_labels(&mut ui, view)?;
    assert!(
        !back
            .iter()
            .any(|label| label.as_str() == "m3_primary_container")
    );
    Ok(())
}

#[test]
fn theme_switch_runs_snapshot_transition_and_respects_instant_preset() -> Result<()> {
    let (mut ui, root) = gallery()?;
    let view = ui.mount(root)?;
    let size = Size {
        width: px(960.0),
        height: px(640.0),
    };
    let step_frame = |ui: &mut solor::Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        ui.accept_pointer_frame(frame.pointer_frame().clone())?;
        Ok(frame)
    };
    let has_snapshot_pair = |frame: &solor::ViewFrame| {
        frame.draws().iter().any(|draw| {
            matches!(
                draw,
                solor::Draw::LayerPair {
                    snapshot_key: Some(_),
                    ..
                }
            )
        })
    };

    let idle = step_frame(&mut ui)?;
    assert!(!has_snapshot_pair(&idle));

    // Open Design systems page and switch Neutral -> Material 3 with default Circular reveal.
    click_label(&mut ui, view, "Design systems")?;
    step_frame(&mut ui)?;
    click_label(&mut ui, view, "Material 3")?;
    let active = step_frame(&mut ui)?;
    assert!(
        has_snapshot_pair(&active),
        "default theme switch should emit a snapshot LayerPair"
    );

    // Advance past the 420ms duration so the transition completes and returns to zero-overhead idle.
    ui.dispatch_frame(view, Duration::ZERO)?;
    step_frame(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(500))?;
    let finished = step_frame(&mut ui)?;
    assert!(
        !has_snapshot_pair(&finished),
        "completed transition should drop back to direct rendering"
    );

    // Select Instant preset and switch to Dark mode -> no snapshot LayerPair emitted.
    click_label(&mut ui, view, "Circular reveal")?;
    step_frame(&mut ui)?;
    click_label(&mut ui, view, "Instant")?;
    step_frame(&mut ui)?;
    click_label(&mut ui, view, "Dark")?;
    let instant = step_frame(&mut ui)?;
    assert!(
        !has_snapshot_pair(&instant),
        "Instant preset should switch immediately without snapshot compositing"
    );
    Ok(())
}

#[test]
fn phone_dark_mode_keeps_all_pages_visible_within_narrow_width() -> Result<()> {
    use solor::platform::{ColorScheme, PlatformWindow, WindowHandle};
    use solor_render_cpu::pixels::{DeviceSize, Surface};

    struct DarkPhone;
    impl PlatformWindow for DarkPhone {
        fn set_close_guard(&self, _: Rc<dyn Fn() -> bool>) {}
        fn close(&self) {}
        fn is_open(&self) -> bool {
            true
        }
        fn color_scheme(&self) -> Option<ColorScheme> {
            Some(ColorScheme::Dark)
        }
    }

    let host: Rc<dyn PlatformWindow> = Rc::new(DarkPhone);
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let (mut ui, gallery) = solor_gallery::Gallery::prepare(solor::Ui::with_font(font.to_vec())?)?;
    let view = ui.mount(gallery.into_root(Some(WindowHandle::new(Rc::downgrade(&host)))))?;
    let size = Size {
        width: px(360.),
        height: px(640.),
    };
    let present = |ui: &mut solor::Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        let (draws, pointer) = frame.into_parts();
        ui.accept_pointer_frame(pointer)?;
        let _ = draws;
        ui.record_frame(view)
    };
    let pick_section = |ui: &mut solor::Ui, current: &str, target: &str| -> Result<()> {
        present(ui)?;
        click_label(ui, view, current)?;
        present(ui)?;
        let tree = ui.semantic_tree(view)?;
        let option = tree
            .nodes
            .values()
            .find(|node| {
                node.role == solor::semantics::Role::ListBoxOption
                    && node.label.as_deref() == Some(target)
            })
            .and_then(|node| node.bounds)
            .unwrap_or_else(|| panic!("missing section option {target}"));
        let point = mouse_at(
            (option.origin.x + option.size.width / 2.).get(),
            (option.origin.y + option.size.height / 2.).get(),
        );
        for input in [
            PointerInput::Down(point, PointerButton::Primary),
            PointerInput::Up(point, PointerButton::Primary),
        ] {
            ui.dispatch_pointer(view, input)?;
        }
        present(ui)?;
        Ok(())
    };
    let assert_visible_in_width = |frame: &solor::ViewFrame, text: &str| {
        let target = label_target(frame, text)
            .unwrap_or_else(|| panic!("expected visible label `{text}` on 360px phone"));
        assert!(
            target.position.x < size.width,
            "label `{text}` overflowed 360px phone width at x={}",
            target.position.x.get()
        );
    };

    // Initial dark Notebook: verify dark surface pixels (not white light header).
    let notebook_frame = present(&mut ui)?;
    let surface = Surface::draw_view(
        &notebook_frame,
        DeviceSize {
            width: 360,
            height: 640,
        },
        RasterScale::ONE,
    )?;
    let header_px = &surface.rgba[(10 * 360 + 180) * 4..(10 * 360 + 180) * 4 + 3];
    assert!(
        header_px.iter().all(|&c| c < 80),
        "expected dark header surface in dark mode, got {header_px:?}"
    );
    assert_visible_in_width(&notebook_frame, "Copy Markdown");

    // Files
    pick_section(&mut ui, "Notebook", "Files")?;
    let files_frame = present(&mut ui)?;
    assert_visible_in_width(&files_frame, "Choose folder");
    assert_visible_in_width(&files_frame, "Drop files here");

    // Lists + Tone sheet ("Show selection" must remain inside 360px viewport!)
    pick_section(&mut ui, "Files", "Lists")?;
    let lists_frame = present(&mut ui)?;
    assert_visible_in_width(&lists_frame, "Tone sheet");
    click_label(&mut ui, view, "Tone sheet")?;
    let sheet_frame = present(&mut ui)?;
    assert_visible_in_width(&sheet_frame, "Show selection");

    // Markets
    pick_section(&mut ui, "Lists", "Markets")?;
    let markets_frame = present(&mut ui)?;
    assert_visible_in_width(&markets_frame, "Price history");

    // Typography
    pick_section(&mut ui, "Markets", "Typography")?;
    let typo_frame = present(&mut ui)?;
    assert_visible_in_width(&typo_frame, "Typography");

    // Paint
    pick_section(&mut ui, "Typography", "Paint")?;
    let paint_frame = present(&mut ui)?;
    assert_visible_in_width(&paint_frame, "Paint");

    // Layout + Transitions (stacked vertically on compact phone)
    pick_section(&mut ui, "Paint", "Layout")?;
    let layout_frame = present(&mut ui)?;
    assert_visible_in_width(&layout_frame, "Transitions");
    click_label(&mut ui, view, "Transitions")?;
    let transitions_frame = present(&mut ui)?;
    assert_visible_in_width(&transitions_frame, "Size & radius");
    assert_visible_in_width(&transitions_frame, "Spacing");

    // Design systems
    pick_section(&mut ui, "Layout", "Design systems")?;
    let design_frame = present(&mut ui)?;
    assert_visible_in_width(&design_frame, "Design systems");
    Ok(())
}

#[test]
#[ignore = "debug/release frame cost measurement for Design systems page"]
fn design_systems_frame_cost() -> Result<()> {
    use std::{hint::black_box, time::Instant};

    let size = Size {
        width: px(800.0),
        height: px(560.0),
    };

    let (design_pt, m3_pt) = {
        let (mut ui, root) = gallery()?;
        let view = ui.mount(root)?;
        submit_labels(&mut ui, view)?;
        let d = click_label(&mut ui, view, "Design systems")?;
        submit_labels(&mut ui, view)?;
        let m = click_label(&mut ui, view, "Material 3")?;
        submit_labels(&mut ui, view)?;

        let mut rec_times = Vec::with_capacity(40);
        for i in 0..45 {
            let t0 = Instant::now();
            ui.flush()?;
            ui.layout(view, size)?;
            let f = ui.record_frame(view)?;
            black_box(f.draws().len());
            if i >= 5 {
                rec_times.push(t0.elapsed());
            }
        }
        rec_times.sort_unstable();
        eprintln!(
            "UI-only (flush+layout+record): p50_us={} p95_us={} draws={}",
            rec_times[rec_times.len() / 2].as_micros(),
            rec_times[(rec_times.len() * 95) / 100].as_micros(),
            ui.record_frame(view)?.draws().len(),
        );
        (d.position, m.position)
    };

    let (ui, root) = gallery()?;
    let mut window = CpuWindow::mount(ui, root)?;
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    click(&mut window, design_pt.x.get(), design_pt.y.get())?;
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    click(&mut window, m3_pt.x.get(), m3_pt.y.get())?;
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;

    let mut times = Vec::with_capacity(40);
    let mut damage_rects = 0usize;
    let mut damage_area = 0u64;
    let mut raf_count = 0usize;
    for i in 0..75 {
        let start = Instant::now();
        window.event(WindowEvent::FrameReady(Duration::from_millis(16 * (i + 1))))?;
        let frame = window.frame(size, RasterScale::ONE)?;
        let elapsed = start.elapsed();
        black_box(frame.rgba);
        if i >= 35 {
            times.push(elapsed);
            let rects = frame.damage.rects();
            damage_rects += rects.len();
            damage_area += rects
                .iter()
                .map(|r| (r.right - r.left).max(0) as u64 * (r.bottom - r.top).max(0) as u64)
                .sum::<u64>();
            if frame.request_callback {
                raf_count += 1;
            }
        }
        window.frame_submitted()?;
    }
    times.sort_unstable();
    let n = times.len();
    eprintln!(
        "CpuWindow idle/wavy frame (800x560, scale=1): p50_us={} p95_us={} avg_damage_rects={:.1} avg_damage_px={} raf={}/{}",
        times[n / 2].as_micros(),
        times[(n * 95) / 100].as_micros(),
        damage_rects as f64 / n as f64,
        damage_area / n as u64,
        raf_count,
        n,
    );

    // Measure scroll frame cost on Design systems (Material 3) in debug mode.
    let mut scroll_times = Vec::with_capacity(20);
    for i in 0..25 {
        let start = Instant::now();
        let sample = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin {
                x: px(400.0),
                y: px(320.0),
            },
            modifiers: solor::keyboard::Modifiers::default(),
        };
        let dy = if i < 12 { -40.0 } else { 40.0 };
        window.event(WindowEvent::Pointer(PointerInput::Scroll(
            sample,
            solor::pointer::ScrollDelta {
                x: px(0.0),
                y: px(dy),
            },
        )))?;
        let frame = window.frame(size, RasterScale::ONE)?;
        let elapsed = start.elapsed();
        black_box(frame.rgba);
        if i >= 5 {
            scroll_times.push(elapsed);
        }
        window.frame_submitted()?;
    }
    scroll_times.sort_unstable();
    let sn = scroll_times.len();
    eprintln!(
        "CpuWindow scroll frame (800x560, scale=1): p50_us={} p95_us={}",
        scroll_times[sn / 2].as_micros(),
        scroll_times[(sn * 95) / 100].as_micros(),
    );
    Ok(())
}

#[test]
fn design_systems_text_view_supports_cross_frame_drag_and_copy() -> Result<()> {
    #[derive(Default)]
    struct TestClipboard(RefCell<String>);

    impl PlatformClipboard for TestClipboard {
        fn write_text(&self, text: String) -> Result<()> {
            self.0.replace(text);
            Ok(())
        }

        fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
            let text = self.0.borrow().clone();
            Ok(Box::pin(std::future::ready(Ok(Some(text)))))
        }
    }

    let size = Size {
        width: px(800.0),
        height: px(560.0),
    };
    let (mut ui, root) = gallery()?;
    let clipboard = Rc::new(TestClipboard::default());
    ui.set_clipboard(clipboard.clone());
    let view = ui.mount(root)?;
    ui.set_window_keyboard_focus(view, true)?;

    submit_labels(&mut ui, view)?;
    click_label(&mut ui, view, "Design systems")?;
    submit_labels(&mut ui, view)?;

    // Scroll down until the Text view passage sits comfortably inside the viewport.
    let mut passage_origin = None;
    for _ in 0..30 {
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        let mut found = None;
        visit_live_draws(frame.draws(), &mut |draw| {
            if let solor::Draw::Text {
                paragraph, origin, ..
            } = draw
                && paragraph
                    .text
                    .starts_with("The observatory opens before sunrise.")
            {
                found = Some(*origin);
            }
        });
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        if let Some(origin) = found
            && origin.y.get() > 140.0
            && origin.y.get() < 420.0
        {
            passage_origin = Some(origin);
            break;
        }
        ui.dispatch_pointer(
            view,
            PointerInput::Scroll(
                mouse_at(460.0, 320.0),
                solor::pointer::ScrollDelta {
                    x: px(0.0),
                    y: px(120.0),
                },
            ),
        )?;
    }
    let origin = passage_origin.expect("Text view passage scrolled into viewport");
    let start_x = origin.x.get() + 4.0;
    let mid_x = origin.x.get() + 70.0;
    let end_x = origin.x.get() + 140.0;
    let y = origin.y.get() + 10.0;

    // Cross-frame drag: present and accept a frame after Down and every Move.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_at(start_x, y), PointerButton::Primary),
    )?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_at(mid_x, y)))?;
    assert!(
        ui.next_redraw(view).is_some(),
        "drag move on gallery TextView must schedule redraw"
    );
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_at(end_x, y)))?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_at(end_x, y), PointerButton::Primary),
    )?;
    let labels = submit_labels(&mut ui, view)?;
    assert!(
        labels.iter().any(|l| l.starts_with("Selected ")),
        "expected gallery TextView status to report active selection after cross-frame drag"
    );

    let modifiers = if cfg!(target_os = "macos") {
        solor::keyboard::Modifiers {
            meta: true,
            ..Default::default()
        }
    } else {
        solor::keyboard::Modifiers {
            control: true,
            ..Default::default()
        }
    };
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers,
        },
    )?;
    let copied = clipboard.0.borrow().clone();
    assert!(
        copied.starts_with("The observ"),
        "expected copied drag selection, got {copied:?}"
    );
    Ok(())
}

#[test]
fn notebook_preview_supports_text_selection_and_copy() -> Result<()> {
    #[derive(Default)]
    struct TestClipboard(RefCell<String>);

    impl PlatformClipboard for TestClipboard {
        fn write_text(&self, text: String) -> Result<()> {
            self.0.replace(text);
            Ok(())
        }

        fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
            let text = self.0.borrow().clone();
            Ok(Box::pin(std::future::ready(Ok(Some(text)))))
        }
    }

    let size = Size {
        width: px(800.0),
        height: px(560.0),
    };
    let (mut ui, root) = gallery()?;
    let clipboard = Rc::new(TestClipboard::default());
    ui.set_clipboard(clipboard.clone());
    let view = ui.mount(root)?;
    ui.set_window_keyboard_focus(view, true)?;

    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    let mut para_origin = None;
    visit_live_draws(frame.draws(), &mut |draw| {
        if let solor::Draw::Text {
            paragraph, origin, ..
        } = draw
            && paragraph.text.starts_with("Friday morning at the harbor.")
        {
            para_origin = Some(*origin);
        }
    });
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    let origin = para_origin.expect("Notebook preview paragraph visible by default");

    let start_x = origin.x.get() + 4.0;
    let end_x = origin.x.get() + 120.0;
    let y = origin.y.get() + 10.0;

    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_at(start_x, y), PointerButton::Primary),
    )?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_at(end_x, y)))?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_at(end_x, y), PointerButton::Primary),
    )?;
    submit_labels(&mut ui, view)?;

    let modifiers = if cfg!(target_os = "macos") {
        solor::keyboard::Modifiers {
            meta: true,
            ..Default::default()
        }
    } else {
        solor::keyboard::Modifiers {
            control: true,
            ..Default::default()
        }
    };
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers,
        },
    )?;
    let copied = clipboard.0.borrow().clone();
    assert!(
        copied.starts_with("Friday mor"),
        "expected copied notebook preview selection, got {copied:?}"
    );

    // Clicking or dragging a checklist item's text must select text without toggling its checkbox.
    let mut item_origin = None;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    visit_live_draws(frame.draws(), &mut |draw| {
        if let solor::Draw::Text {
            paragraph, origin, ..
        } = draw
            && paragraph.text.as_str() == "Charge the recorder"
        {
            item_origin = Some(*origin);
        }
    });
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    let item = item_origin.expect("checklist item text visible");
    let ix = item.x.get() + 6.0;
    let iy = item.y.get() + 10.0;
    let before_click = ui.semantic_tree(view)?;
    let was_checked = before_click
        .nodes
        .values()
        .find(|n| {
            n.role == solor::semantics::Role::CheckBox
                && n.label.as_deref() == Some("Charge the recorder")
        })
        .and_then(|n| n.checked);
    assert_eq!(was_checked, Some(solor::semantics::Checked::from(true)));

    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_at(ix, iy), PointerButton::Primary),
    )?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_at(ix, iy), PointerButton::Primary),
    )?;
    submit_labels(&mut ui, view)?;

    let after_click = ui.semantic_tree(view)?;
    let still_checked = after_click
        .nodes
        .values()
        .find(|n| {
            n.role == solor::semantics::Role::CheckBox
                && n.label.as_deref() == Some("Charge the recorder")
        })
        .and_then(|n| n.checked);
    assert_eq!(
        still_checked,
        Some(solor::semantics::Checked::from(true)),
        "clicking checklist text must not toggle its checkbox"
    );

    // Drag across checklist text and copy.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_at(ix, iy), PointerButton::Primary),
    )?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_at(ix + 70.0, iy)))?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_at(ix + 70.0, iy), PointerButton::Primary),
    )?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers,
        },
    )?;
    let item_copied = clipboard.0.borrow().clone();
    assert!(
        item_copied.starts_with("harge") || item_copied.starts_with("Charge"),
        "expected copied checklist text selection, got {item_copied:?}"
    );

    // Cross-block drag from the heading ("Field recording session") down into the paragraph.
    let mut heading_origin = None;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    visit_live_draws(frame.draws(), &mut |draw| {
        if let solor::Draw::Text {
            paragraph, origin, ..
        } = draw
            && paragraph.text.as_str() == "Field recording session"
        {
            heading_origin = Some(*origin);
        }
    });
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    let heading = heading_origin.expect("Notebook heading visible");
    ui.dispatch_pointer(
        view,
        PointerInput::Down(
            mouse_at(heading.x.get() + 4.0, heading.y.get() + 14.0),
            PointerButton::Primary,
        ),
    )?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_at(end_x, y)))?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_at(end_x, y), PointerButton::Primary),
    )?;
    submit_labels(&mut ui, view)?;
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers,
        },
    )?;
    let cross_copied = clipboard.0.borrow().clone();
    assert!(
        cross_copied.contains("Field recording session\nFriday"),
        "expected cross-block Notebook selection spanning heading and paragraph, got {cross_copied:?}"
    );

    // Ctrl/Cmd+A + Ctrl/Cmd+C copies all participating Notebook preview blocks without "•".
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('a'),
            state: KeyState::Down,
            repeat: false,
            modifiers,
        },
    )?;
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers,
        },
    )?;
    let all_copied = clipboard.0.borrow().clone();
    assert!(all_copied.starts_with("Field recording session\nFriday morning"));
    assert!(all_copied.contains("Recording plan\nCapture one minute"));
    assert!(all_copied.ends_with("Format the spare memory card"));
    assert!(
        !all_copied.contains('•'),
        "decorative bullets must not be copied, got {all_copied:?}"
    );
    Ok(())
}
