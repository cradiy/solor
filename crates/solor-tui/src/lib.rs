//! Full-screen terminal presentation of retained Solor views.

mod grid;
mod input;
mod kitty;
mod text;

use anyhow::{Result, ensure};
pub use crossterm::event;
use crossterm::{cursor, execute, style, terminal};
use futures_core::Stream;
use solor::{
    Instant, Render, Ui, ViewFrame,
    layout::Size,
    platform::{Presentation, UiWindow, ViewRenderer, WindowEvent, WindowHandler},
    px,
    raster::RasterScale,
};
use std::{
    io::{self, IsTerminal, Write},
    pin::Pin,
    rc::Rc,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
    thread,
    time::Duration,
};

const COL: f32 = 8.;
const ROW: f32 = 16.;

/// Runs a Solor view on the alternate screen until Ctrl+C.
pub fn run_tui(ui: Ui, root: impl Render) -> Result<()> {
    Tui::default().run(ui, root)
}

/// Image transport for a terminal session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GraphicsProtocol {
    /// Render text and cell backgrounds only.
    None,
    /// Transmit RGBA images using Kitty direct transfers.
    Kitty,
}

impl GraphicsProtocol {
    /// Infers support from the environment without sending a terminal query.
    pub fn detect() -> Self {
        if kitty::detected() {
            Self::Kitty
        } else {
            Self::None
        }
    }
}

/// Terminal host options. By default the host uses [`GraphicsProtocol::detect`].
#[derive(Default)]
pub struct Tui {
    detect: Option<Box<dyn FnOnce() -> GraphicsProtocol>>,
}

impl Tui {
    /// Selects the image transport explicitly, bypassing detection.
    pub fn graphics(self, protocol: GraphicsProtocol) -> Self {
        self.detect_graphics(move || protocol)
    }

    /// Runs the application's detector once before mounting the view and taking over input.
    pub fn detect_graphics(mut self, detect: impl FnOnce() -> GraphicsProtocol + 'static) -> Self {
        self.detect = Some(Box::new(detect));
        self
    }

    /// Mounts a view for a caller-owned event loop and output stream.
    pub fn mount(self, mut ui: Ui, root: impl Render) -> Result<TuiView> {
        let graphics = self
            .detect
            .map_or_else(GraphicsProtocol::detect, |detect| detect());
        ui.set_default_platform_text(Rc::new(text::CellText));
        let mut window = UiWindow::with_renderer(ui, root, Recorder)?;
        window.event(WindowEvent::KeyboardFocus(true))?;
        Ok(TuiView {
            window,
            grid: Default::default(),
            kitty: graphics == GraphicsProtocol::Kitty,
            reset: true,
        })
    }

    /// Uses the controlling terminal for input and standard output for presentation.
    pub fn run(self, ui: Ui, root: impl Render) -> Result<()> {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "TUI requires an interactive terminal"
        );
        let mut view = self.mount(ui, root)?;
        terminal::enable_raw_mode()?;
        let _screen = Screen;
        let mut out = io::BufWriter::new(io::stdout());
        execute!(
            out,
            terminal::EnterAlternateScreen,
            cursor::Hide,
            event::EnableMouseCapture,
            event::EnableFocusChange,
            event::EnableBracketedPaste
        )?;
        let result = view.run(&mut out);
        let cleanup = view.finish(&mut out);
        result?;
        Ok(cleanup?)
    }
}

struct Screen;

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            style::ResetColor,
            event::DisableBracketedPaste,
            event::DisableFocusChange,
            event::DisableMouseCapture,
            cursor::Show,
            terminal::LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

struct Recorder;
impl Presentation for Recorder {
    type Frame<'a> = ViewFrame;
}
impl ViewRenderer for Recorder {
    type Target = Self;
    fn render(&mut self, frame: ViewFrame, _: Size, _: RasterScale, _: bool) -> Result<ViewFrame> {
        Ok(frame)
    }
}

/// A mounted Solor tree and its last successfully submitted terminal grid.
pub struct TuiView {
    window: UiWindow<Recorder>,
    grid: grid::Grid,
    kitty: bool,
    reset: bool,
}

struct MainThread(thread::Thread);
impl Wake for MainThread {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

impl TuiView {
    /// Routes a host event using the last presented layout.
    pub fn event(&mut self, event: event::Event) -> Result<()> {
        input::dispatch(&mut self.window, event)
    }

    /// Writes changes since the previous frame. Returns whether animation is active.
    pub fn draw(&mut self, out: &mut impl Write, columns: u16, rows: u16) -> Result<bool> {
        ensure!(columns > 0 && rows > 0, "empty terminal viewport");
        let size = Size {
            width: px(f32::from(columns) * COL),
            height: px(f32::from(rows) * ROW),
        };
        let frame = self.window.frame(size, RasterScale(1.))?;
        let reset = std::mem::replace(&mut self.reset, true);
        self.grid
            .present(out, &frame, columns, rows, self.kitty, reset)?;
        self.window.frame_submitted()?;
        self.reset = false;
        Ok(frame.requests_animation_frame())
    }

    /// Removes the images owned by this view from the terminal.
    pub fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        self.grid.clear_images(out)
    }

    fn run(&mut self, out: &mut impl Write) -> Result<()> {
        let start = Instant::now();
        let mut events = event::EventStream::new();
        let waker = Waker::from(Arc::new(MainThread(thread::current())));
        let mut cx = Context::from_waker(&waker);
        let mut size = terminal::size()?;
        let mut dirty = true;
        let mut animation = None;
        loop {
            self.window.poll_tasks(&waker)?;
            let now = Instant::now();
            if animation.is_some_and(|at| now >= at) {
                self.window
                    .event(WindowEvent::FrameReady(start.elapsed()))?;
                dirty = true;
                animation = None;
            }
            if dirty
                || self
                    .window
                    .next_redraw()
                    .is_some_and(|at| at <= Instant::now())
            {
                if size.0 != 0 && size.1 != 0 && self.draw(out, size.0, size.1)? {
                    animation.get_or_insert(now + Duration::from_secs_f64(1. / 60.));
                } else {
                    animation = None;
                }
                dirty = false;
            }
            match Pin::new(&mut events).poll_next(&mut cx) {
                Poll::Ready(None) => return Ok(()),
                Poll::Ready(Some(event)) => {
                    let event = event?;
                    match event {
                        event::Event::Key(k)
                            if k.code == event::KeyCode::Char('c')
                                && k.modifiers == event::KeyModifiers::CONTROL =>
                        {
                            return Ok(());
                        }
                        event::Event::Resize(cols, rows) => {
                            size = (cols, rows);
                            self.reset = true;
                            dirty = true;
                        }
                        // Standard Unix terminal input reports a keystroke as one event.
                        #[cfg(unix)]
                        event::Event::Key(mut k) if k.kind == event::KeyEventKind::Press => {
                            self.event(event)?;
                            k.kind = event::KeyEventKind::Release;
                            self.event(event::Event::Key(k))?;
                        }
                        _ => self.event(event)?,
                    }
                }
                Poll::Pending => {
                    let deadline = animation.into_iter().chain(self.window.next_redraw()).min();
                    match deadline {
                        Some(at) if size.0 > 0 && size.1 > 0 => {
                            thread::park_timeout(at.saturating_duration_since(Instant::now()))
                        }
                        _ => thread::park(),
                    }
                }
            }
        }
    }
}
