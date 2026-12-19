//! Caller-owned event loop scheduling.
use anyhow::Result;
use solor::{Instant, SharedString, Ui, component, div, platform::WindowEvent, text};
use solor_tui::{GraphicsProtocol, Tui};
use std::{
    sync::{Arc, mpsc},
    task::{Wake, Waker},
    time::Duration,
};

#[test]
fn ansi_palette_reduction_preserves_cell_colors_for_custom_hosts() -> Result<()> {
    use solor::{Styled, rgb};
    use solor_tui::{CellStyle, ColorMode, cell_canvas};

    let style = CellStyle {
        fg: Some(rgb(0xff0000)),
        bg: Some(rgb(0x808080)),
        bold: true,
        ..Default::default()
    };
    for (mode, expected) in [
        (ColorMode::Ansi256, "\x1b[0;1;38;5;196;48;5;244mX"),
        (ColorMode::Ansi16, "\x1b[0;1;91;100mX"),
        (ColorMode::Monochrome, "\x1b[0;1mX"),
    ] {
        let mut view = Tui::default().color_mode(mode).mount(
            Ui::new(),
            component(move |_| {
                cell_canvas(move |canvas, _| {
                    canvas.put_styled(0, 0, "X", style);
                    Ok(())
                })
                .w_full()
                .h_full()
            }),
        )?;
        let mut out = Vec::new();
        view.draw(&mut out, 1, 1)?;
        assert!(String::from_utf8(out)?.contains(expected));
        assert_eq!(
            view.draw_cells(1, 1)?.rows().next().unwrap()[0].style(),
            style
        );
    }
    Ok(())
}

#[test]
fn cell_backend_replaces_wide_glyphs_and_refreshes_after_switching_outputs() -> Result<()> {
    use solor::{Styled, rgb};
    use solor_tui::{CellStyle, cell_canvas};

    let mut ui = Ui::new();
    let label = ui.context().signal("中");
    let style = CellStyle {
        fg: Some(rgb(0x93b1d4)),
        bold: true,
        ..Default::default()
    };
    let mut view = Tui::default().mount(
        ui,
        component(move |_| {
            cell_canvas(move |canvas, cx| {
                canvas.put_styled(1, 1, cx.read(label)?, style);
                Ok(())
            })
            .w_full()
            .h_full()
        }),
    )?;
    let first = view.draw_cells(8, 3)?;
    assert_eq!(
        first
            .changes()
            .map(|(_, _, cells)| cells.len())
            .sum::<usize>(),
        24
    );
    for (value, wide) in [("文", true), ("\u{3000}", true), ("a", false)] {
        view.context().set(label, value)?;
        let frame = view.draw_cells(8, 3)?;
        let mut changes = frame.changes();
        assert_eq!(changes.len(), 1);
        let (x, y, span) = changes.next().unwrap();
        assert_eq!((x, y, span.len()), (1, 1, 2));
        assert_eq!(span[0].text(), value);
        assert_eq!(span[0].style(), style);
        assert_eq!(span[1].is_continuation(), wide);
    }
    view.context().clipboard().write_text("copy")?;
    let frame = view.draw_cells(8, 3)?;
    assert_eq!(frame.clipboard.as_deref(), Some("copy"));
    assert_eq!(frame.changes().len(), 0);
    assert!(view.next_redraw().is_none());
    assert_eq!(view.draw_cells(10, 4)?.changes().len(), 4);
    let mut ansi = Vec::new();
    view.draw(&mut ansi, 10, 4)?;
    assert!(ansi.contains(&b'a'));
    assert_eq!(view.draw_cells(10, 4)?.changes().len(), 4);
    Ok(())
}

#[test]
fn worker_completion_redraws_an_idle_terminal_without_input() -> Result<()> {
    struct Host(mpsc::Sender<()>);
    impl Wake for Host {
        fn wake(self: Arc<Self>) {
            let _ = self.0.send(());
        }
    }
    let (notify, wakes) = mpsc::channel();
    let waker = Waker::from(Arc::new(Host(notify)));
    let (release, gate) = mpsc::channel();
    let mut ui = Ui::new();
    let label = ui.context().signal(SharedString::from("waiting"));
    let mut view = Tui::default()
        .graphics(GraphicsProtocol::None)
        .mount(ui, component(move |_| text(label)))?;
    let mut out = Vec::new();
    assert!(view.next_redraw().is_some_and(|at| at <= Instant::now()));
    view.draw(&mut out, 20, 4)?;
    out.clear();
    view.context().spawn(async move |cx| {
        let value = cx
            .spawn_blocking(move || Ok(gate.recv_timeout(Duration::from_secs(5))?))
            .await?;
        cx.set(label, value)
    });
    view.poll_tasks(&waker)?;
    assert!(view.next_redraw().is_none());
    release.send("ready".into())?;
    wakes.recv_timeout(Duration::from_secs(5))?;
    view.poll_tasks(&waker)?;
    assert!(view.next_redraw().is_some_and(|at| at <= Instant::now()));
    view.draw(&mut out, 20, 4)?;
    assert!(std::str::from_utf8(&out)?.contains("ready"));
    assert!(view.next_redraw().is_none());
    Ok(())
}

#[test]
fn pacing_changes_reschedule_pending_ticks_and_coalesce_input_redraws() -> Result<()> {
    use solor::platform::FramePacing;

    let mut handle = None;
    let mut view = Tui::default()
        .frame_pacing(FramePacing::Limit(1))
        .mount_with(Ui::new(), |window| {
            handle = Some(window);
            component(|_| div().on_frame(|_, _| Ok(())))
        })?;
    let window = handle.unwrap();
    view.draw_cells(10, 2)?;
    let tick = view.next_animation_frame().unwrap();
    window.request_redraw();
    window.request_redraw();
    assert_eq!(view.next_redraw(), Some(tick));
    window.set_frame_pacing(FramePacing::Uncapped);
    let immediate = view.next_animation_frame().unwrap();
    assert_eq!(tick - immediate, Duration::from_secs(1));
    assert!(view.next_redraw().unwrap() <= Instant::now());

    window.set_frame_pacing(FramePacing::Vsync);
    let pending = view.next_animation_frame();
    view.draw(&mut Vec::new(), 10, 2)?;
    assert_eq!(view.next_animation_frame(), pending);
    assert!(view.next_redraw().is_none());
    Ok(())
}

#[test]
fn host_clock_delivers_one_tick_per_submitted_frame() -> Result<()> {
    let mut ui = Ui::new();
    let running = ui.context().signal(true);
    let time = ui.context().signal(Duration::ZERO);
    let mut view = Tui::default().mount(
        ui,
        component(move |_| div().on_frame_when(running, move |t, cx| cx.set(time, t))),
    )?;
    let mut out = Vec::new();
    assert!(view.draw(&mut out, 20, 4)?);
    assert!(view.next_redraw().is_none());
    let tick = Duration::from_millis(45);
    view.window_event(WindowEvent::FrameReady(tick))?;
    view.window_event(WindowEvent::FrameReady(tick * 2))?;
    assert_eq!(*view.context().read(time)?, tick);
    assert!(view.next_redraw().is_some_and(|at| at <= Instant::now()));
    view.context().set(running, false)?;
    assert!(!view.draw(&mut out, 20, 4)?);
    assert!(view.next_animation_frame().is_none());
    assert!(view.next_redraw().is_none());
    Ok(())
}

#[test]
fn clipboard_and_primary_survive_the_same_output_flush() -> Result<()> {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll},
    };

    let ui = Ui::new();
    let primary = ui.primary_selection();
    let mut view = Tui::default()
        .graphics(GraphicsProtocol::None)
        .mount(ui, component(|_| div()))?;
    let clipboard = view.context().clipboard();
    view.draw(&mut Vec::new(), 10, 2)?;
    clipboard.write_text("copy")?;
    primary.write_text("mark")?;
    let mut out = Vec::new();
    view.draw(&mut out, 10, 2)?;
    let out = String::from_utf8(out)?;
    assert!(out.contains("\x1b]52;c;Y29weQ==\x1b\\"));
    assert!(out.contains("\x1b]52;p;bWFyaw==\x1b\\"));
    let mut cx = Context::from_waker(Waker::noop());
    for (handle, expected) in [
        (clipboard, "copy"),
        (view.context().primary_selection(), "mark"),
    ] {
        let Poll::Ready(value) = pin!(handle.read_text()).poll(&mut cx) else {
            anyhow::bail!("local selection read was pending");
        };
        assert_eq!(value?.as_deref(), Some(expected));
    }
    Ok(())
}

#[test]
fn hyperlink_diffs_follow_the_target_and_visible_graphemes() -> Result<()> {
    use solor::Styled;
    use solor_tui::{CellStyle, cell_canvas};

    let mut ui = Ui::new();
    let target = ui.context().signal("https://example.org/a");
    let mut view = Tui::default().mount(
        ui,
        component(move |_| {
            cell_canvas(move |canvas, cx| {
                assert!(
                    canvas
                        .put_link(0, 0, "x", "x\x1b\\injected", CellStyle::default())
                        .is_err()
                );
                canvas.put_link(0, 0, "文A界", cx.read(target)?, CellStyle::default())
            })
            .w_full()
            .h_full()
        }),
    )?;
    let mut out = Vec::new();
    view.draw(&mut out, 4, 1)?;
    assert!(std::str::from_utf8(&out)?.contains("文A\x1b]8;;\x1b\\"));
    out.clear();
    let url = "https://example.org/b";
    view.context().set(target, url)?;
    view.draw(&mut out, 4, 1)?;
    assert!(
        std::str::from_utf8(&out)?.contains("\x1b]8;;https://example.org/b\x1b\\文A\x1b]8;;\x1b\\")
    );
    let frame = view.draw_cells(4, 1)?;
    let row = frame.rows().next().unwrap();
    assert_eq!(row[1].link(), Some(url));
    assert_eq!(row[3].link(), None);
    Ok(())
}

#[test]
fn group_opacity_combines_overlaps_before_fading_nested_text() -> Result<()> {
    use solor::{Styled, rgb};
    use solor_tui::{CellStyle, cell_canvas, cols, rows};

    let mut ui = Ui::new();
    let alpha = ui.context().signal(0.5f32);
    let mut view = Tui::default().mount(
        ui,
        component(move |_| {
            div().w_full().h_full().bg(rgb(0)).child(
                div()
                    .absolute()
                    .top(rows(1))
                    .left(cols(1))
                    .w(cols(4))
                    .h(rows(1))
                    .bg(rgb(0xff0000))
                    .opacity(alpha)
                    .child(
                        cell_canvas(|canvas, _| {
                            canvas.fill(0..4, 0..1, rgb(0x0000ff));
                            canvas.put_link(
                                1,
                                0,
                                "界",
                                "https://example.org",
                                CellStyle {
                                    fg: Some(rgb(0xffffff)),
                                    ..Default::default()
                                },
                            )
                        })
                        .w_full()
                        .h_full()
                        .opacity(0.5),
                    ),
            )
        }),
    )?;
    for (opacity, background, foreground) in [(0.5, 0x400040, 0x804040), (1.0, 0x7f0080, 0xff8080)]
    {
        view.context().set(alpha, opacity)?;
        let frame = view.draw_cells(6, 3)?;
        let row = frame.rows().nth(1).unwrap();
        assert_eq!(row[0].style().bg, Some(rgb(0)));
        assert_eq!(row[1].style().bg, Some(rgb(background)));
        assert_eq!(row[2].text(), "界");
        assert_eq!(row[2].style().fg, Some(rgb(foreground)));
        assert!(row[3].is_continuation());
        assert_eq!(row[3].link(), Some("https://example.org"));
        assert_eq!(row[4].style().bg, row[1].style().bg);
        if opacity == 1.0 {
            assert!(frame.changes().all(|(_, y, _)| y == 1));
        }
    }
    Ok(())
}
