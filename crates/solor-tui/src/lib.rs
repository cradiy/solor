//! Terminal presentation of retained Solor views.

mod area;
mod canvas;
mod caret;
mod cell_canvas;
mod cells;
mod clipboard;
mod color;
mod frame;
mod grid;
mod inline;
mod input;
/// Kitty graphics commands for applications managing their own terminal stream.
pub mod kitty;
mod passthrough;
mod text;
mod update;

use anyhow::{Result, ensure};
pub use area::TerminalArea;
pub use caret::Cursor;
pub use cell_canvas::{CellCanvas, CellStyle, cell_canvas, pointer_cell};
pub use cells::{CellMetrics, CellSpan, CellViewport, ClippedLine, IndexedLine};
pub use color::ColorMode;
use crossterm::{cursor, execute, style, terminal};
pub use crossterm::{event, terminal::WindowSize};
pub use frame::CellFrame;
use futures_core::Stream;
pub use grid::Cell;
use inline::Inline;
pub use inline::InlineOutput;
pub use input::KeyboardMode;
pub use passthrough::Passthrough;
use solor::{
    Instant, Pixels, Render, Ui, ViewFrame,
    layout::Size,
    platform::{
        EventResponse, FramePacing, FrameSchedule, PlatformWindow, Presentation, UiWindow,
        ViewRenderer, WindowControl, WindowEvent, WindowHandle, WindowHandler,
    },
    px,
    raster::RasterScale,
};
use std::{
    cell,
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

/// Logical width of `count` columns in the native terminal grid.
pub const fn cols(count: u16) -> Pixels {
    px(count as f32 * COL)
}

/// Logical height of `count` rows in the native terminal grid.
pub const fn rows(count: u16) -> Pixels {
    px(count as f32 * ROW)
}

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

#[derive(Clone, Copy, Default)]
enum QuitKey {
    #[default]
    CtrlCIfUnselected,
    Shortcut(event::KeyCode, event::KeyModifiers),
    Disabled,
}

impl QuitKey {
    fn matches(self, key: event::KeyEvent) -> bool {
        matches!(self, Self::Shortcut(code, modifiers) if (code, modifiers) == (key.code, key.modifiers))
    }
}

type InputHandler = Box<dyn FnMut(&WindowEvent, &mut solor::Context<'_>) -> Result<bool>>;

/// Terminal host options. The default uses native cells for text, backgrounds and
/// borders, and [`GraphicsProtocol::detect`] for embedded images.
#[derive(Default)]
pub struct Tui {
    metrics: CellMetrics,
    color: Option<ColorMode>,
    passthrough: Passthrough,
    pacing: FramePacing,
    canvas: bool,
    native_scroll: Option<bool>,
    synchronized_updates: Option<bool>,
    inline_rows: Option<u16>,
    skip_cursor_query: bool,
    inline_inbox: Option<inline::Inbox>,
    modes: input::Modes,
    keyboard: KeyboardMode,
    separate_keys: Option<Box<dyn Fn(char) -> bool>>,
    on_input: Option<InputHandler>,
    quit_key: QuitKey,
    detect: Option<Box<dyn FnOnce() -> GraphicsProtocol>>,
}

impl Tui {
    /// Sets the initial frame pacing. Terminals have no display callbacks, so
    /// `Vsync` uses a 60 Hz animation timer and allows immediate input redraws.
    pub fn frame_pacing(mut self, pacing: FramePacing) -> Self {
        self.pacing = pacing;
        self
    }

    /// Runs in the main terminal buffer for up to `rows` lines, starting on a
    /// fresh line. After a cursor query timeout the view stays at the bottom
    /// for the rest of the session. [`Self::run`] clears the view on exit.
    pub fn inline(mut self, rows: u16) -> Self {
        self.inline_rows = Some(rows);
        self
    }

    /// Disable cursor position queries to place an inline view at the bottom immediately.
    pub fn cursor_reports(mut self, enabled: bool) -> Self {
        self.skip_cursor_query = !enabled;
        self
    }

    /// Creates a bounded queue for plain text above the inline view in [`Self::run`].
    /// Clone the returned handle to share it with other producers.
    pub fn inline_output(&mut self, capacity: usize) -> Result<InlineOutput> {
        ensure!(
            self.inline_rows.is_some_and(|rows| rows > 0),
            "inline output requires an inline viewport"
        );
        ensure!(capacity > 0, "inline output needs a positive capacity");
        ensure!(
            self.inline_inbox.is_none(),
            "inline output already configured"
        );
        let (output, inbox) = inline::channel(capacity);
        self.inline_inbox = Some(inbox);
        Ok(output)
    }

    /// Uses these metrics for native cell layout and output, including deferred rows.
    pub fn cell_metrics(mut self, metrics: CellMetrics) -> Self {
        self.metrics = metrics;
        self
    }

    /// Sets the ANSI color encoding. The built-in runner detects it from the environment.
    /// Mounted views default to true color. Borrowed cell frames always retain RGB values.
    pub fn color_mode(mut self, mode: ColorMode) -> Self {
        self.color = Some(mode);
        self
    }

    /// Selects keyboard event reporting and Escape handling.
    pub fn keyboard_mode(mut self, mode: KeyboardMode) -> Self {
        self.keyboard = mode;
        self
    }

    /// Captures mouse input in [`Self::run`] by default. Disable it to let
    /// the terminal handle selection and scrolling.
    pub fn mouse_capture(self, enabled: bool) -> Self {
        self.modes.mouse_capture.set(enabled);
        self
    }

    /// Requests focus gain and loss reports in [`Self::run`]. Enabled by default.
    pub fn focus_reporting(mut self, enabled: bool) -> Self {
        self.modes.focus_reporting = enabled;
        self
    }

    /// Requests a single event per paste in [`Self::run`]. Enabled by default.
    pub fn bracketed_paste(mut self, enabled: bool) -> Self {
        self.modes.bracketed_paste = enabled;
        self
    }

    /// Keeps matching printable keys separate before [`Self::on_input`] runs.
    /// For example, `separate_keys(|ch| ch.is_ascii())` preserves individual
    /// commands while allowing adjacent Chinese input to merge. Paste stays intact.
    pub fn separate_keys(mut self, predicate: impl Fn(char) -> bool + 'static) -> Self {
        self.separate_keys = Some(Box::new(predicate));
        self
    }

    /// Intercepts terminal keys, pointer events and paste before shortcuts and view dispatch.
    /// Return `Ok(true)` to consume the input. Paste arrives as a text commit even
    /// without a focused editor. Legacy editor input may arrive as a single text key.
    pub fn on_input(
        mut self,
        handler: impl FnMut(&WindowEvent, &mut solor::Context<'_>) -> Result<bool> + 'static,
    ) -> Self {
        self.on_input = Some(Box::new(handler));
        self
    }

    /// Replaces the default Ctrl+C exit rule in [`Self::run`]. Mounted loops own all shortcuts.
    pub fn quit_key(mut self, code: event::KeyCode, modifiers: event::KeyModifiers) -> Self {
        self.quit_key = QuitKey::Shortcut(code, modifiers);
        self
    }

    /// Lets the view handle all keyboard shortcuts in [`Self::run`], including Ctrl+C.
    pub fn without_quit_key(mut self) -> Self {
        self.quit_key = QuitKey::Disabled;
        self
    }

    /// Uses terminal line insertion and deletion for scrolling text. Requires
    /// full-screen output with standard scrolling margins. Enabled by default
    /// for [`Self::run`] on Unix and opt-in for [`Self::mount`].
    pub fn native_scroll(mut self, enabled: bool) -> Self {
        self.native_scroll = Some(enabled);
        self
    }

    /// Groups each frame with terminal synchronized updates (DEC mode 2026).
    /// Enabled by default for [`Self::run`] on Unix. Mounted views opt in so
    /// the host can group multiple views in one update.
    pub fn synchronized_updates(mut self, enabled: bool) -> Self {
        self.synchronized_updates = Some(enabled);
        self
    }

    /// Rasterizes the entire view when the selected terminal protocol supports graphics.
    pub fn canvas_mode(mut self) -> Self {
        self.canvas = true;
        self
    }

    /// Routes OSC 52 and Kitty commands through a multiplexer. Graphics selection
    /// and pane-relative placement remain under application control.
    pub fn passthrough(mut self, mode: Passthrough) -> Self {
        self.passthrough = mode;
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
    pub fn mount(self, ui: Ui, root: impl Render) -> Result<TuiView> {
        self.mount_with(ui, |_| root)
    }

    /// Builds the root with a window handle. The host checks [`TuiView::is_open`]
    /// before waiting for more input and calls [`TuiView::finish`] on exit.
    pub fn mount_with<R: Render>(
        self,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<TuiView> {
        self.mount_inner(ui, root, false)
    }

    fn mount_inner<R: Render>(
        self,
        mut ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
        managed: bool,
    ) -> Result<TuiView> {
        ensure!(
            self.inline_inbox.is_none(),
            "inline output requires Tui::run"
        );
        let graphics = self
            .detect
            .map_or_else(GraphicsProtocol::detect, |detect| detect());
        let output = if graphics == GraphicsProtocol::Kitty && self.canvas {
            Output::Canvas(Box::new(canvas::Canvas::new(self.passthrough)))
        } else {
            ui.set_default_platform_text(Rc::new(text::CellText(self.metrics)));
            Output::Cells(
                Box::new(grid::Grid::new(
                    self.native_scroll.unwrap_or(false),
                    self.metrics,
                    self.color.unwrap_or_default(),
                    self.passthrough,
                )),
                graphics == GraphicsProtocol::Kitty,
            )
        };
        ui.set_host_draws_caret(true);
        let clipboard = clipboard::TerminalClipboards::attach(&mut ui, self.passthrough);
        let life = Rc::new(TerminalWindow {
            managed,
            modes: self.modes,
            text_shaper: Some(ui.text_shaper()),
            ..Default::default()
        });
        life.schedule.set(self.pacing);
        let target = Rc::downgrade(&life);
        let handle = WindowHandle::new(target);
        let mut window = UiWindow::with_renderer(ui, root(handle), Recorder)?;
        window.event(WindowEvent::KeyboardFocus(true))?;
        Ok(TuiView {
            life,
            clock: FrameClock::default(),
            window,
            clipboard,
            output,
            synchronized_updates: self.synchronized_updates.unwrap_or(false),
            changes: None,
            area: None,
            cell: [COL, ROW],
            caret: caret::Caret::default(),
            keyboard: self.keyboard,
            separate_keys: self.separate_keys,
            on_input: self.on_input,
            keyboard_active: None,
            mouse_active: false,
            quit_key: self.quit_key,
            reset: true,
        })
    }

    /// Uses the controlling terminal for input and standard output for presentation.
    pub fn run(self, ui: Ui, root: impl Render) -> Result<()> {
        self.run_with(ui, |_| root)
    }

    /// Runs with a window handle. The quit key and close buttons consult the
    /// close guard. [`WindowHandle::close`] bypasses the guard.
    pub fn run_with<R: Render>(
        mut self,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<()> {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "TUI requires an interactive terminal"
        );
        ensure!(self.inline_rows != Some(0), "empty inline viewport");
        let inline = Inline::take_from(&mut self);
        self.native_scroll
            .get_or_insert(cfg!(unix) && inline.is_none());
        self.synchronized_updates.get_or_insert(cfg!(unix));
        self.color.get_or_insert_with(ColorMode::detect);
        let mut view = self.mount_inner(ui, root, true)?;
        view.caret.park_hidden = inline.is_some();
        let mut screen = Screen {
            view,
            inline,
            active: false,
        };
        let mut out = io::BufWriter::new(io::stdout());
        let mut state = RunState::new();
        loop {
            let size = screen.enter(&mut out)?;
            let result = screen.view.run_events(
                &mut out,
                event::EventStream::new(),
                size,
                screen.inline.as_mut(),
                &mut state,
            );
            let callback = screen.view.life.handoff.take();
            let result = result.and_then(|()| {
                if callback.is_some() && screen.view.is_open() {
                    state.drain_ready()?;
                }
                Ok(())
            });
            let leave = screen.leave(&mut out);
            result?;
            leave?;
            let Some(callback) = callback.filter(|_| screen.view.is_open()) else {
                return Ok(());
            };
            callback();
            if !screen.view.is_open() {
                return Ok(());
            }
            screen.view.event(event::Event::FocusGained)?;
        }
    }
}

/// Terminal operations for windows created by [`Tui::run_with`].
pub trait TuiWindowExt {
    /// Changes mouse capture on the next event-loop turn. Releasing it cancels active drags.
    fn set_mouse_capture(&self, enabled: bool) -> Result<()>;

    /// Runs a callback on the UI thread with the terminal restored, then redraws the view.
    /// Wait for any interactive child process to exit before returning.
    fn suspend_tui(&self, callback: impl FnOnce() + 'static) -> Result<()>;
}

impl TuiWindowExt for WindowHandle {
    fn set_mouse_capture(&self, enabled: bool) -> Result<()> {
        self.with_platform_window(|window: &TerminalWindow| {
            ensure!(window.managed, "the caller owns this terminal session");
            window.modes.mouse_capture.set(enabled);
            Ok(())
        })
        .unwrap_or_else(|| anyhow::bail!("no open terminal window"))
    }

    fn suspend_tui(&self, callback: impl FnOnce() + 'static) -> Result<()> {
        self.with_platform_window(|window: &TerminalWindow| {
            ensure!(window.managed, "the caller owns this terminal session");
            let mut pending = window.handoff.borrow_mut();
            ensure!(pending.is_none(), "a terminal handoff is already pending");
            *pending = Some(Box::new(callback));
            Ok(())
        })
        .unwrap_or_else(|| anyhow::bail!("no open terminal window"))
    }
}

type NextEvent = Poll<Option<io::Result<event::Event>>>;

struct RunState {
    start: Instant,
    queued: std::collections::VecDeque<event::Event>,
    lookahead: NextEvent,
}

impl RunState {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            queued: Default::default(),
            lookahead: Poll::Pending,
        }
    }

    fn next_text(lookahead: &mut NextEvent, next: NextEvent, view: &TuiView) -> Option<char> {
        if let Poll::Ready(Some(Ok(event::Event::Key(k)))) = &next
            && !view.quit_key.matches(*k)
            && let Some(ch) = view.batch_char(*k)
        {
            return Some(ch);
        }
        *lookahead = next;
        None
    }

    // Dropping EventStream wakes the shared reader. Drain up to that wake so
    // it cannot interrupt the next cursor query or the resumed event stream.
    fn drain_ready(&mut self) -> io::Result<()> {
        while event::poll(Duration::ZERO)? {
            self.queued.push_back(event::read()?);
        }
        Ok(())
    }
}

struct Screen {
    view: TuiView,
    inline: Option<Inline>,
    active: bool,
}

impl Screen {
    fn enter(&mut self, out: &mut impl Write) -> io::Result<WindowSize> {
        terminal::enable_raw_mode()?;
        self.active = true;
        if self.inline.is_none() {
            crossterm::queue!(out, terminal::EnterAlternateScreen)?;
        }
        crossterm::queue!(out, cursor::Hide)?;
        self.view
            .sync_mouse(out, self.view.life.modes.mouse_capture.get())?;
        if self.view.life.modes.focus_reporting {
            crossterm::queue!(out, event::EnableFocusChange)?;
        }
        if self.view.life.modes.bracketed_paste {
            crossterm::queue!(out, event::EnableBracketedPaste)?;
        }
        out.flush()?;
        let (cols, rows) = terminal::size()?;
        let size = window_size(cols, rows);
        if let Some(inline) = &mut self.inline {
            inline.area = None;
            inline.reserve(out, &size, 0)?;
        }
        Ok(size)
    }

    fn leave(&mut self, out: &mut impl Write) -> io::Result<()> {
        let cleanup = self.view.suspend(out);
        crossterm::queue!(out, style::ResetColor)?;
        if self.view.life.modes.bracketed_paste {
            crossterm::queue!(out, event::DisableBracketedPaste)?;
        }
        if self.view.life.modes.focus_reporting {
            crossterm::queue!(out, event::DisableFocusChange)?;
        }
        self.view.sync_mouse(out, false)?;
        if let Some(inline) = &self.inline {
            inline.clear(out)?;
        } else {
            crossterm::queue!(out, terminal::LeaveAlternateScreen)?;
        }
        execute!(out, cursor::Show)?;
        terminal::disable_raw_mode()?;
        self.active = false;
        cleanup
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if self.active {
            let mut out = io::stdout();
            if self.leave(&mut out).is_err() {
                let _ = terminal::disable_raw_mode();
            }
        }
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
    life: Rc<TerminalWindow>,
    clock: FrameClock,
    window: UiWindow<Recorder>,
    clipboard: clipboard::TerminalClipboards,
    output: Output,
    synchronized_updates: bool,
    changes: Option<Vec<std::ops::Range<usize>>>,
    area: Option<TerminalArea>,
    cell: [f32; 2],
    caret: caret::Caret,
    keyboard: KeyboardMode,
    separate_keys: Option<Box<dyn Fn(char) -> bool>>,
    on_input: Option<InputHandler>,
    keyboard_active: Option<event::KeyboardEnhancementFlags>,
    mouse_active: bool,
    quit_key: QuitKey,
    reset: bool,
}

#[derive(Default)]
struct FrameClock {
    last_frame: Option<Instant>,
    animation_since: Option<Instant>,
}

impl FrameClock {
    fn submitted(&mut self, start: Instant, animate: bool) {
        self.last_frame = Some(start);
        if animate {
            // Input redraws between ticks must not postpone a pending animation.
            self.animation_since.get_or_insert(start);
        } else {
            self.animation_since = None;
        }
    }
}

#[derive(Default)]
struct TerminalWindow {
    managed: bool,
    modes: input::Modes,
    text_shaper: Option<solor::TextShaper>,
    handoff: cell::RefCell<Option<Box<dyn FnOnce()>>>,
    schedule: FrameSchedule,
    closed: cell::Cell<bool>,
    redraw: cell::Cell<bool>,
    close_guard: cell::RefCell<Option<Rc<dyn Fn() -> bool>>>,
}

impl PlatformWindow for TerminalWindow {
    fn frame_schedule(&self) -> Option<&FrameSchedule> {
        Some(&self.schedule)
    }

    fn text_shaper(&self) -> Option<solor::TextShaper> {
        self.text_shaper.clone()
    }

    fn is_open(&self) -> bool {
        !self.closed.get()
    }

    fn request_redraw(&self) {
        self.redraw.set(true);
    }

    fn set_close_guard(&self, handler: Rc<dyn Fn() -> bool>) {
        self.close_guard.replace(Some(handler));
    }

    fn close(&self) {
        self.closed.set(true);
    }
}

struct MainThread(thread::Thread);
impl Wake for MainThread {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn caret_position(
    frame: &ViewFrame,
    cell: [f32; 2],
    columns: u16,
    rows: u16,
) -> Option<(u16, u16)> {
    frame.caret_bounds().map(|caret| {
        let x = caret.origin.x.get() / cell[0];
        let y = (caret.origin.y.get() + caret.size.height.get() * 0.5) / cell[1];
        (
            (x.round() as u16).min(columns - 1),
            (y.floor() as u16).min(rows - 1),
        )
    })
}

impl TuiView {
    /// Whether the view still accepts input and requests frames.
    pub fn is_open(&self) -> bool {
        self.life.is_open()
    }

    /// Submits a user-initiated close request to the application's close guard.
    pub fn request_close(&self) {
        let guard = self.life.close_guard.borrow().clone();
        if self.is_open() && guard.is_none_or(|allow| allow()) {
            self.life.close();
        }
    }

    /// Opens application state for updating signals or spawning tasks from host events.
    pub fn context(&mut self) -> solor::Context<'_> {
        self.window.context()
    }

    /// Runs ready foreground tasks once. Poll before checking deadlines and use
    /// a waker that interrupts the host's wait even when no input arrives.
    pub fn poll_tasks(&mut self, waker: &Waker) -> Result<()> {
        self.window.poll_tasks(waker)
    }

    /// Earliest time the host should draw, including initial output and pending copies.
    /// Recheck after events, task polling and drawing. Animation ticks have a
    /// separate deadline in [`Self::next_animation_frame`].
    pub fn next_redraw(&self) -> Option<Instant> {
        if !self.is_open() {
            return None;
        }
        let requested = if self.reset || self.life.redraw.get() || self.clipboard.pending() {
            Instant::now()
        } else {
            self.window.next_redraw()?
        };
        Some(self.frame_limit().map_or(requested, |at| at.max(requested)))
    }

    /// When to send [`WindowEvent::FrameReady`] if the host follows the terminal
    /// animation clock. A caller-owned loop can supply its own ticks instead.
    pub fn next_animation_frame(&self) -> Option<Instant> {
        let since = self.clock.animation_since?;
        self.is_open().then(|| {
            self.frame_limit()
                .unwrap_or_else(|| since + Duration::from_secs_f64(1. / 60.))
        })
    }

    fn frame_limit(&self) -> Option<Instant> {
        Some(self.clock.last_frame? + self.life.schedule.get().interval()?)
    }

    /// Schedules a frame using the retained terminal contents for comparison.
    pub fn request_redraw(&self) {
        self.life.request_redraw();
    }

    /// Restores the entire view, including Kitty image data, after external output.
    pub fn invalidate(&mut self) {
        self.reset = true;
    }

    /// Size of a terminal cell in Solor layout coordinates for custom pointer input.
    pub fn cell_size(&self) -> Size {
        Size {
            width: px(self.cell[0]),
            height: px(self.cell[1]),
        }
    }

    /// Delivers a Solor event directly, bypassing [`Tui::on_input`].
    /// When drawing requests animation, send [`WindowEvent::FrameReady`] at
    /// the next host tick with elapsed time from a fixed monotonic origin.
    pub fn window_event(&mut self, event: WindowEvent) -> Result<EventResponse> {
        if !self.is_open() {
            return Ok(EventResponse::default());
        }
        if matches!(event, WindowEvent::FrameReady(_)) {
            self.clock.animation_since = None;
        }
        let mut response = match event {
            WindowEvent::Key(_) => {
                solor::keyboard::with_command_modifier(false, || self.window.event(event))?
            }
            _ => self.window.event(event)?,
        };
        if response.window_control == Some(WindowControl::Close) {
            response.window_control = None;
            self.request_close();
        }
        if response.redraw {
            self.request_redraw();
        }
        Ok(response)
    }

    /// Routes a terminal event using the last presented layout. Legacy Unix
    /// presses include a matching release. Use ReportEvents for terminals
    /// that provide their own key releases.
    /// Returns whether the input was consumed. After a resize, pass the new
    /// dimensions to the next draw.
    pub fn event(&mut self, event: event::Event) -> Result<bool> {
        self.events([event])
    }

    /// Routes a batch of ready events. On legacy Unix terminals adjacent printable
    /// presses in a focused editor are delivered together. The host owns quit shortcuts.
    /// Returns whether any input in the batch was consumed.
    pub fn events(&mut self, events: impl IntoIterator<Item = event::Event>) -> Result<bool> {
        let mut consumed = false;
        let mut events = events.into_iter().peekable();
        while let Some(event) = events.next() {
            for event in self.keyboard.decode(event) {
                consumed |= input::dispatch(self, event, false, |view| {
                    let event::Event::Key(key) = events.peek()? else {
                        return None;
                    };
                    let ch = view.batch_char(*key)?;
                    events.next();
                    Some(ch)
                })?;
                if !self.is_open() {
                    return Ok(consumed);
                }
            }
        }
        Ok(consumed)
    }

    /// Changes input handling without remounting the view. Terminal settings
    /// take effect immediately on an active terminal, or at the next terminal draw.
    pub fn set_keyboard_mode(
        &mut self,
        out: &mut impl Write,
        mode: KeyboardMode,
    ) -> io::Result<()> {
        let flags = mode.enhancements();
        if self.area.is_some() && self.keyboard_active != flags {
            self.sync_keyboard(out, flags)?;
            out.flush()?;
        }
        self.keyboard = mode;
        Ok(())
    }

    fn sync_mouse(&mut self, out: &mut impl Write, enabled: bool) -> io::Result<()> {
        if self.mouse_active != enabled {
            if enabled {
                crossterm::queue!(out, event::EnableMouseCapture)?;
            } else {
                crossterm::queue!(out, event::DisableMouseCapture)?;
            }
            self.mouse_active = enabled;
        }
        Ok(())
    }

    fn sync_keyboard(
        &mut self,
        out: &mut impl Write,
        flags: Option<event::KeyboardEnhancementFlags>,
    ) -> io::Result<()> {
        if self.keyboard_active == flags {
            return Ok(());
        }
        if self.keyboard_active.is_some() {
            crossterm::queue!(out, event::PopKeyboardEnhancementFlags)?;
            self.keyboard_active = None;
        }
        if let Some(flags) = flags {
            crossterm::queue!(out, event::PushKeyboardEnhancementFlags(flags))?;
            self.keyboard_active = Some(flags);
        }
        Ok(())
    }

    /// Updates only the terminal cursor. Before the first draw the position is deferred.
    /// The override persists across frames until replaced with [`Cursor::default()`].
    pub fn set_cursor(&mut self, out: &mut impl Write, cursor: Cursor) -> io::Result<()> {
        self.caret.requested = cursor;
        if self.reset {
            return Ok(());
        }
        if let Some(area) = self.area {
            let mut update = update::Update::new(out, self.synchronized_updates);
            self.caret.present(&mut update, area, false, false)?;
            update.finish().inspect_err(|_| self.reset = true)?;
        }
        Ok(())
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
        self.draw_in(
            out,
            window,
            TerminalArea::new(0, 0, window.columns, window.rows),
        )
    }

    /// Lays out the view in the visible part of `area` and returns whether animation is active.
    /// At least one cell must be visible. The host repaints cells vacated by a move or resize.
    /// Cursor overrides are local to the area. Pass terminal mouse coordinates to [`Self::event`].
    pub fn draw_in(
        &mut self,
        out: &mut impl Write,
        window: &WindowSize,
        area: TerminalArea,
    ) -> Result<bool> {
        self.draw_frame(out, window, area, None)
    }

    fn draw_frame(
        &mut self,
        out: &mut impl Write,
        window: &WindowSize,
        area: TerminalArea,
        inline: Option<&mut Inline>,
    ) -> Result<bool> {
        let mut area = area.clipped(window);
        let TerminalArea { columns, rows, .. } = area;
        ensure!(columns > 0 && rows > 0, "empty terminal viewport");
        let fullscreen = columns == window.columns && rows == window.rows;
        self.sync_keyboard(out, self.keyboard.enhancements())?;
        let mut scale = RasterScale::ONE;
        let mut cell = [COL, ROW];
        if matches!(self.output, Output::Canvas(_))
            && window.width >= window.columns
            && window.height >= window.rows
        {
            scale =
                RasterScale(f64::from(window.height) / (f64::from(window.rows) * f64::from(ROW)));
            cell[0] = f32::from(window.width) / f32::from(window.columns) / scale.0 as f32;
        }
        let size = Size {
            width: px(f32::from(columns) * cell[0]),
            height: px(f32::from(rows) * cell[1]),
        };
        let start = Instant::now();
        let mut reset = std::mem::replace(&mut self.reset, true) || self.changes.is_some();
        self.life.redraw.set(false);
        let frame = self.window.frame(size, scale)?;
        self.clipboard.flush(out)?;
        let out = &mut update::Update::new(out, self.synchronized_updates);
        if let Some(inline) = inline
            && let Some(moved) = inline.write_pending(out, window, self)?
        {
            area = moved;
            reset = true;
        }
        let animate = frame.requests_animation_frame();
        self.changes = None;
        let moved = self
            .area
            .is_some_and(|old| old.column != area.column || old.row != area.row);
        let cursor = caret_position(&frame, cell, columns, rows);
        let changed = match &mut self.output {
            Output::Cells(grid, kitty) => {
                if reset && *kitty {
                    grid.clear_images(out)?;
                }
                grid.present(out, frame, area, fullscreen, *kitty, reset || moved)?
            }
            Output::Canvas(canvas) => {
                canvas.present(out, frame, size, scale, area, reset || moved)?
            }
        };
        self.caret.automatic = cursor;
        self.caret.present(out, area, changed, reset)?;
        out.finish()?;
        self.window.frame_submitted()?;
        self.clock.submitted(start, animate);
        self.reset = false;
        self.area = Some(area);
        self.cell = cell;
        Ok(animate)
    }

    fn restore_modes(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.sync_keyboard(out, None)?;
        self.caret.restore(out)
    }

    /// Releases view-owned modes and images while retaining the mounted tree.
    /// The host owns raw mode and the screen buffer. The next draw restores the view.
    pub fn suspend(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.invalidate();
        self.area = None;
        self.clock = FrameClock::default();
        self.restore_modes(out)?;
        self.clipboard.flush(out)?;
        self.clear_images(out)?;
        out.flush()
    }

    /// Restores terminal keyboard and cursor shape settings and removes the view's images.
    pub fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        self.suspend(out)
    }

    fn clear_images(&mut self, out: &mut impl Write) -> io::Result<()> {
        match &mut self.output {
            Output::Cells(grid, _) => grid.clear_images(out),
            Output::Canvas(canvas) => canvas.clear(out),
        }
    }

    fn should_quit(&mut self, key: event::KeyEvent) -> Result<bool> {
        if key.kind != event::KeyEventKind::Press {
            return Ok(false);
        }
        Ok(match self.quit_key {
            QuitKey::CtrlCIfUnselected => {
                key.code == event::KeyCode::Char('c')
                    && key.modifiers == event::KeyModifiers::CONTROL
                    && !input::has_selection(&mut self.window)?
            }
            QuitKey::Shortcut(..) => self.quit_key.matches(key),
            QuitKey::Disabled => false,
        })
    }

    fn run_events(
        &mut self,
        out: &mut impl Write,
        mut events: impl Stream<Item = io::Result<event::Event>> + Unpin,
        mut size: WindowSize,
        mut inline: Option<&mut Inline>,
        state: &mut RunState,
    ) -> Result<()> {
        let waker = Waker::from(Arc::new(MainThread(thread::current())));
        let mut cx = Context::from_waker(&waker);

        while self.is_open() {
            self.poll_tasks(&waker)?;
            if self.life.handoff.borrow().is_some() {
                self.event(event::Event::FocusLost)?;
                break;
            }
            self.clipboard.flush(out)?;
            if inline.as_deref_mut().is_some_and(Inline::has_pending) {
                self.request_redraw();
            }
            let visible = size.columns > 0 && size.rows > 0;
            let redraw = self.next_redraw();
            let now = Instant::now();
            let tick = self.next_animation_frame().is_some_and(|at| at <= now);
            if visible && tick {
                self.window_event(WindowEvent::FrameReady(now.duration_since(state.start)))?;
            }
            if visible && self.is_open() && (tick || redraw.is_some_and(|at| at <= now)) {
                let area = inline
                    .as_ref()
                    .and_then(|v| v.area)
                    .unwrap_or(TerminalArea::new(0, 0, size.columns, size.rows));
                self.draw_frame(out, &size, area, inline.as_deref_mut())?;
            }
            if !self.is_open() {
                break;
            }
            if self.life.handoff.borrow().is_some() {
                continue;
            }
            let capture = self.life.modes.mouse_capture.get();
            if self.life.managed && self.mouse_active != capture {
                self.sync_mouse(out, capture)?;
                out.flush()?;
                if !capture {
                    input::cancel_mouse(self)?;
                    continue;
                }
            }
            let mut poll = || match state.queued.pop_front() {
                Some(event) => Poll::Ready(Some(Ok(event))),
                None => Pin::new(&mut events).poll_next(&mut cx),
            };
            let next = match std::mem::replace(&mut state.lookahead, Poll::Pending) {
                Poll::Pending => poll(),
                ready => ready,
            };
            match next {
                Poll::Ready(None) => break,
                Poll::Ready(Some(event)) => {
                    for event in self.keyboard.decode(event?) {
                        match event {
                            event::Event::Mouse(_) if self.life.managed && !self.mouse_active => {
                                continue;
                            }
                            event::Event::Resize(cols, rows) => {
                                size = window_size(cols, rows);
                                if let Some(inline) = &mut inline {
                                    inline.reserve(out, &size, self.caret.sent_row())?;
                                    self.invalidate();
                                } else {
                                    self.request_redraw();
                                }
                            }
                            _ => {
                                input::dispatch(self, event, true, |view| {
                                    RunState::next_text(&mut state.lookahead, poll(), view)
                                })?;
                            }
                        }
                        if !self.is_open() {
                            break;
                        }
                    }
                }
                Poll::Pending => {
                    let deadline = self
                        .next_animation_frame()
                        .into_iter()
                        .chain(self.next_redraw())
                        .min();
                    match deadline {
                        Some(at) if visible => {
                            if let Some(wait) = at.checked_duration_since(Instant::now()) {
                                thread::park_timeout(wait);
                            }
                        }
                        _ => thread::park(),
                    }
                }
            }
        }
        if let Some(inline) = inline {
            inline.write_pending(out, &size, self)?;
        }
        Ok(())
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
