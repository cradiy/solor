//! Full-screen terminal presentation of retained Solor views.

mod canvas;
mod clipboard;
mod grid;
mod input;
/// Kitty graphics commands for applications managing their own terminal stream.
pub mod kitty;
mod text;

use anyhow::{Result, ensure};
use crossterm::{cursor, execute, style, terminal};
pub use crossterm::{event, terminal::WindowSize};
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

/// Runs a Solor view on the alternate screen. Ctrl+C copies a selection or quits if empty.
pub fn run_tui(ui: Ui, root: impl Render) -> Result<()> {
    Tui::default().run(ui, root)
}

/// Graphics output for a terminal session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GraphicsProtocol {
    /// Render text and cell backgrounds only.
    None,
    /// Use Kitty for embedded images or for the whole view in canvas mode.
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

/// Terminal host options. The default uses native cells for text, backgrounds and
/// borders, and [`GraphicsProtocol::detect`] for embedded images.
#[derive(Default)]
pub struct Tui {
    canvas: bool,
    detect: Option<Box<dyn FnOnce() -> GraphicsProtocol>>,
}

impl Tui {
    /// Rasterizes the entire view when the selected terminal protocol supports graphics.
    pub fn canvas_mode(mut self) -> Self {
        self.canvas = true;
        self
    }

    /// Selects the graphics protocol explicitly, bypassing detection.
    pub fn graphics(self, protocol: GraphicsProtocol) -> Self {
        self.detect_graphics(move || protocol)
    }

    /// Runs the application's detector once before mounting the view and taking over input.
    pub fn detect_graphics(mut self, detect: impl FnOnce() -> GraphicsProtocol + 'static) -> Self {
        self.detect = Some(Box::new(detect));
        self
    }

    /// Mounts a view for a caller-owned event loop and output stream.
    /// Without an application clipboard, copies go to the terminal via OSC 52
    /// and Ctrl+V pastes the last local copy. Terminal paste uses bracketed paste.
    pub fn mount(self, mut ui: Ui, root: impl Render) -> Result<TuiView> {
        let graphics = self
            .detect
            .map_or_else(GraphicsProtocol::detect, |detect| detect());
        let output = if graphics == GraphicsProtocol::Kitty && self.canvas {
            Output::Canvas(Box::new(canvas::Canvas::new()))
        } else {
            ui.set_default_platform_text(Rc::new(text::CellText));
            Output::Cells(Box::default(), graphics == GraphicsProtocol::Kitty)
        };
        ui.set_host_draws_caret(true);
        let clipboard = Rc::new(clipboard::TerminalClipboard::default());
        if !ui.clipboard().is_available() {
            ui.set_clipboard(clipboard.clone());
        }
        let mut window = UiWindow::with_renderer(ui, root, Recorder)?;
        window.event(WindowEvent::KeyboardFocus(true))?;
        Ok(TuiView {
            window,
            clipboard,
            output,
            cell: [COL, ROW],
            cursor: None,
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

enum Output {
    Cells(Box<grid::Grid>, bool),
    Canvas(Box<canvas::Canvas>),
}

/// A mounted Solor tree and its last successfully submitted terminal frame.
pub struct TuiView {
    window: UiWindow<Recorder>,
    clipboard: Rc<clipboard::TerminalClipboard>,
    output: Output,
    cell: [f32; 2],
    cursor: Option<(u16, u16)>,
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
        input::dispatch(
            &mut self.window,
            event,
            self.cell,
            matches!(self.output, Output::Cells(..)),
        )
    }

    /// Writes changes since the previous frame. Returns whether animation is active.
    pub fn draw(&mut self, out: &mut impl Write, columns: u16, rows: u16) -> Result<bool> {
        self.draw_sized(
            out,
            &WindowSize {
                columns,
                rows,
                width: 0,
                height: 0,
            },
        )
    }

    /// Draws using the reported terminal pixel extent. Zero pixel dimensions use 8 × 16 cells.
    pub fn draw_sized(&mut self, out: &mut impl Write, window: &WindowSize) -> Result<bool> {
        let WindowSize {
            columns,
            rows,
            width,
            height,
        } = *window;
        ensure!(columns > 0 && rows > 0, "empty terminal viewport");
        let mut scale = RasterScale::ONE;
        let mut cell = [COL, ROW];
        if matches!(self.output, Output::Canvas(_)) && width >= columns && height >= rows {
            scale = RasterScale(f64::from(height) / (f64::from(rows) * f64::from(ROW)));
            cell[0] = f32::from(width) / f32::from(columns) / scale.0 as f32;
        }
        let size = Size {
            width: px(f32::from(columns) * cell[0]),
            height: px(f32::from(rows) * cell[1]),
        };
        let frame = self.window.frame(size, scale)?;
        self.clipboard.flush(out)?;
        let animate = frame.requests_animation_frame();
        let reset = std::mem::replace(&mut self.reset, true);
        let cursor = frame.caret_bounds().map(|caret| {
            let x = caret.origin.x.get() / cell[0];
            let y = (caret.origin.y.get() + caret.size.height.get() * 0.5) / cell[1];
            (
                (x.round() as u16).min(columns - 1),
                (y.floor() as u16).min(rows - 1),
            )
        });
        let changed = match &mut self.output {
            Output::Cells(grid, kitty) => {
                grid.present(out, &frame, columns, rows, *kitty, reset)?
            }
            Output::Canvas(canvas) => canvas.present(out, frame, size, scale, window, reset)?,
        };
        // Terminals anchor IME composition to the cursor even when it is hidden.
        if reset || changed || cursor != self.cursor {
            if let Some((x, y)) = cursor {
                write!(out, "\x1b[{};{}H", y + 1, x + 1)?;
            }
            if reset || cursor.is_some() != self.cursor.is_some() {
                out.write_all(if cursor.is_some() {
                    b"\x1b[?25h"
                } else {
                    b"\x1b[?25l"
                })?;
            }
            out.flush()?;
        }
        self.window.frame_submitted()?;
        self.cursor = cursor;
        self.cell = cell;
        self.reset = false;
        Ok(animate)
    }

    /// Removes the images owned by this view from the terminal.
    pub fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        self.clipboard.flush(out)?;
        match &mut self.output {
            Output::Cells(grid, _) => grid.clear_images(out),
            Output::Canvas(canvas) => canvas.clear(out),
        }?;
        out.flush()
    }

    fn run(&mut self, out: &mut impl Write) -> Result<()> {
        let events = event::EventStream::new();
        let (cols, rows) = terminal::size()?;
        self.run_events(out, events, window_size(cols, rows))
    }

    fn run_events(
        &mut self,
        out: &mut impl Write,
        mut events: impl Stream<Item = io::Result<event::Event>> + Unpin,
        mut size: WindowSize,
    ) -> Result<()> {
        let start = Instant::now();
        #[cfg(unix)]
        let mut queued = None;
        let waker = Waker::from(Arc::new(MainThread(thread::current())));
        let mut cx = Context::from_waker(&waker);

        let mut dirty = true;
        let mut animation = None;
        loop {
            self.window.poll_tasks(&waker)?;
            self.clipboard.flush(out)?;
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
                if size.columns != 0 && size.rows != 0 && self.draw_sized(out, &size)? {
                    animation.get_or_insert(now + Duration::from_secs_f64(1. / 60.));
                } else {
                    animation = None;
                }
                dirty = false;
            }
            let mut poll = || Pin::new(&mut events).poll_next(&mut cx);
            #[cfg(unix)]
            let next = queued.take().unwrap_or_else(&mut poll);
            #[cfg(not(unix))]
            let next = poll();
            match next {
                Poll::Ready(None) => return Ok(()),
                Poll::Ready(Some(event)) => {
                    let event = event?;
                    match event {
                        event::Event::Key(k)
                            if k.code == event::KeyCode::Char('c')
                                && k.modifiers == event::KeyModifiers::CONTROL
                                && k.kind == event::KeyEventKind::Press
                                && !input::has_selection(&mut self.window)? =>
                        {
                            return Ok(());
                        }
                        event::Event::Resize(cols, rows) => {
                            size = window_size(cols, rows);
                            self.reset = true;
                            dirty = true;
                        }
                        #[cfg(unix)]
                        event::Event::Key(k) if k.kind == event::KeyEventKind::Press => {
                            queued = input::press(&mut self.window, k, poll)?;
                        }
                        _ => self.event(event)?,
                    }
                }
                Poll::Pending => {
                    let deadline = animation.into_iter().chain(self.window.next_redraw()).min();
                    match deadline {
                        Some(at) if size.columns > 0 && size.rows > 0 => {
                            thread::park_timeout(at.saturating_duration_since(Instant::now()))
                        }
                        _ => thread::park(),
                    }
                }
            }
        }
    }
}

fn window_size(columns: u16, rows: u16) -> WindowSize {
    terminal::window_size()
        .ok()
        .filter(|s| (s.columns, s.rows) == (columns, rows))
        .unwrap_or(WindowSize {
            columns,
            rows,
            width: 0,
            height: 0,
        })
}

#[cfg(all(test, unix))]
#[path = "../tests/unit/input.rs"]
mod input_tests;
