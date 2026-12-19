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
    assert!(view.next_redraw().is_none());
    Ok(())
}
