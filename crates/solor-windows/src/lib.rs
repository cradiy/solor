//! Win32 desktop windows with CPU presentation.
#![cfg(target_os = "windows")]

mod clipboard;
mod file_drag;
mod file_drop;
mod file_picker;
mod ime;
mod input;
mod keyboard;
mod native;
mod ownership;
mod shell;

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    task::Waker,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use solor::{
    Instant, Rgba,
    platform::{
        ApplicationSender, ColorScheme, FrameSchedule, PlatformWindow, WindowBackground,
        WindowControl, WindowEvent, WindowHandle, WindowHandler, WindowListeners, WindowOptions,
        WindowState, WindowSubscription, channel,
    },
    raster::Rgba8,
};

pub use file_picker::{select_directories, select_files, select_save_path};
use native::{Event, NativeWindow};
use ownership::Ownership;
pub use shell::{open_file_with_system, open_url};

type ErrorHandler = Rc<dyn Fn(WindowHandle, &anyhow::Error)>;

struct Runtime {
    windows: RefCell<Vec<file_drop::RegisteredWindow>>,
    inboxes: RefCell<Vec<channel::Inbox<WindowsApplication>>>,
    error_handler: RefCell<Option<ErrorHandler>>,
    waker: Waker,
}

/// UI-thread handle to the running Win32 message loop.
#[derive(Clone)]
pub struct WindowsApplication(Weak<Runtime>);

impl WindowsApplication {
    /// Runs until all windows and application channels have closed.
    pub fn run(setup: impl FnOnce(Self) -> Result<()>) -> Result<()> {
        let pump = native::Pump::new()?;
        let _ole = file_drop::Ole::initialize()?;
        let runtime = Rc::new(Runtime {
            windows: RefCell::default(),
            inboxes: RefCell::default(),
            error_handler: RefCell::default(),
            waker: pump.waker(),
        });
        let app = Self(Rc::downgrade(&runtime));
        setup(app.clone())?;
        let mut failure = None;
        let mut windows = Vec::new();
        let mut inboxes = Vec::new();
        while pump.dispatch() {
            let mut deadline = None;
            inboxes.append(&mut runtime.inboxes.borrow_mut());
            inboxes.retain_mut(|receive| match receive(&app) {
                channel::Poll::Closed => false,
                channel::Poll::Idle => true,
                channel::Poll::More => {
                    deadline = Some(Instant::now());
                    true
                }
            });
            windows.append(&mut runtime.windows.borrow_mut());
            for registered in &windows {
                let mut mounted = registered.mounted.borrow_mut();
                match mounted.update(&runtime.waker) {
                    Ok(Some(next)) => deadline = Some(deadline.map_or(next, |d| d.min(next))),
                    Ok(None) => {}
                    Err(error) => {
                        mounted.window.close();
                        let callback = runtime.error_handler.borrow().clone();
                        if let Some(callback) = callback {
                            callback(mounted.window.handle(), &error);
                        }
                        failure.get_or_insert(error);
                    }
                }
                let drag = mounted.window.file_drag.take();
                if let Some(drag) = drag {
                    // The Shell runs a nested loop and can hit-test this same window.
                    let source = mounted.window.clone();
                    drop(mounted);
                    drag.run(&source);
                }
            }
            windows.retain(|w| w.mounted.borrow().window.is_open());
            if !runtime.windows.borrow().is_empty() || !runtime.inboxes.borrow().is_empty() {
                continue;
            }
            if windows.is_empty() && inboxes.is_empty() {
                break;
            }
            // Native calls on one window can synchronously enqueue events on another.
            if !windows
                .iter()
                .any(|w| w.mounted.borrow().window.native.pending())
            {
                pump.wait(deadline)?;
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Sets the callback for failures isolated to one window.
    pub fn on_window_error(
        &self,
        handler: impl Fn(WindowHandle, &anyhow::Error) + 'static,
    ) -> Result<()> {
        let runtime = self.0.upgrade().context("application has exited")?;
        runtime.error_handler.replace(Some(Rc::new(handler)));
        Ok(())
    }

    /// Delivers background messages on the window thread, including while windowless.
    pub fn channel<T: Send + 'static>(
        &self,
        capacity: usize,
        receive: impl FnMut(&Self, T) + 'static,
    ) -> Result<ApplicationSender<T>> {
        ensure!(
            capacity > 0,
            "application channel requires a positive capacity"
        );
        let runtime = self.0.upgrade().context("application has exited")?;
        let (sender, inbox) = channel::channel(capacity, runtime.waker.clone(), receive);
        runtime.inboxes.borrow_mut().push(inbox);
        Ok(sender)
    }

    /// Creates a hidden window and shows it once the handler is ready.
    pub fn build_window(
        &self,
        options: WindowOptions<'_>,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<WindowHandle> {
        let runtime = self.0.upgrade().context("application has exited")?;
        ensure!(
            options.background == WindowBackground::Opaque,
            "Windows CPU presentation requires an opaque window"
        );
        ensure!(
            options.content_pixels.is_none(),
            "automatic content sizing is unavailable on Windows"
        );
        let window = Rc::new(Window {
            ownership: Ownership::new(&self.0, &options)?,
            native: NativeWindow::new(&options)?,
            open: Cell::new(true),
            dirty: Cell::new(true),
            guard: RefCell::default(),
            file_drag: RefCell::default(),
            state: Cell::default(),
            listeners: WindowListeners::default(),
            scheme_listeners: WindowListeners::default(),
            accent_listeners: WindowListeners::default(),
            motion_listeners: WindowListeners::default(),
            schedule: FrameSchedule::default(),
            waker: runtime.waker.clone(),
        });
        window.schedule.set(options.frame_pacing);
        let handle = window.handle();
        let mut handler = build(handle.clone())?;
        handler.set_clipboard(Rc::new(clipboard::WindowClipboard(Rc::downgrade(&window))));
        handler.set_window_resizable(options.resizable)?;
        if window.is_open() {
            let registered = file_drop::RegisteredWindow::new(Mounted {
                window: window.clone(),
                handler,
                started: Instant::now(),
                last_frame: None,
            })?;
            window.native.sync_fullscreen()?;
            window.attach_owner()?;
            window.native.show();
            if window.blocked() {
                window.activate();
            }
            runtime.windows.borrow_mut().push(registered);
        }
        Ok(handle)
    }
}

struct Window {
    native: NativeWindow,
    ownership: Ownership,
    open: Cell<bool>,
    dirty: Cell<bool>,
    guard: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    file_drag: RefCell<Option<file_drag::Request>>,
    state: Cell<WindowState>,
    listeners: WindowListeners<WindowState>,
    scheme_listeners: WindowListeners<Option<ColorScheme>>,
    accent_listeners: WindowListeners<Option<Rgba>>,
    motion_listeners: WindowListeners<bool>,
    schedule: FrameSchedule,
    waker: Waker,
}

impl Window {
    fn handle(self: &Rc<Self>) -> WindowHandle {
        WindowHandle::new(Rc::downgrade(self) as Weak<dyn PlatformWindow>)
    }

    fn interval(&self) -> Duration {
        self.schedule
            .get()
            .interval()
            .unwrap_or_else(|| self.native.refresh_interval())
    }

    fn request_close(&self) {
        if self.blocked() {
            self.activate();
            return;
        }
        let guard = self.guard.borrow().clone();
        if guard.is_none_or(|allow| allow()) {
            self.close();
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.close();
    }
}

impl PlatformWindow for Window {
    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn close(&self) {
        self.close_tree();
    }

    fn request_redraw(&self) {
        if !self.dirty.replace(true) {
            self.waker.wake_by_ref();
        }
    }

    fn set_close_guard(&self, handler: Rc<dyn Fn() -> bool>) {
        self.guard.replace(Some(handler));
    }

    fn state(&self) -> Option<WindowState> {
        Some(self.state.get())
    }

    fn observe_state(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        self.listeners.observe(listener)
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        self.native.appearance.get().scheme
    }

    fn observe_color_scheme(
        &self,
        listener: Box<dyn FnMut(Option<ColorScheme>)>,
    ) -> WindowSubscription {
        self.scheme_listeners.observe(listener)
    }

    fn accent_color(&self) -> Option<Rgba> {
        self.native.appearance.get().accent
    }

    fn observe_accent_color(&self, listener: Box<dyn FnMut(Option<Rgba>)>) -> WindowSubscription {
        self.accent_listeners.observe(listener)
    }

    fn prefers_reduced_motion(&self) -> bool {
        self.native.appearance.get().reduced_motion
    }

    fn observe_reduced_motion(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        self.motion_listeners.observe(listener)
    }

    fn frame_schedule(&self) -> Option<&FrameSchedule> {
        Some(&self.schedule)
    }

    fn set_title(&self, title: &str) -> std::io::Result<()> {
        self.native.set_title(title)
    }

    fn set_fullscreen(&self, fullscreen: bool) -> std::io::Result<()> {
        if self.native.request_fullscreen(fullscreen) {
            self.waker.wake_by_ref();
        }
        Ok(())
    }

    fn drag_files(&self, paths: Vec<std::path::PathBuf>) -> solor::platform::FileDrag {
        file_drag::request(self, paths)
    }

    fn activate(&self) {
        if let Some(dialog) = self.active_dialog() {
            dialog.activate();
        } else {
            self.native.activate();
        }
    }
}

struct Mounted {
    window: Rc<Window>,
    handler: Box<dyn WindowHandler<Rgba8>>,
    started: Instant,
    last_frame: Option<Instant>,
}

impl Mounted {
    fn ime_session(&self) -> Option<u64> {
        self.handler
            .text_input_session()
            .filter(|_| self.handler.text_input_ime_enabled())
    }

    fn dispatch(&mut self, event: WindowEvent) -> Result<()> {
        let w = &self.window;
        let is_frame = matches!(event, WindowEvent::FrameReady(_));
        let response = self.handler.event(event)?;
        if response.redraw && !is_frame {
            w.dirty.set(true);
        }
        match response.window_control {
            Some(WindowControl::Close) => w.request_close(),
            Some(control) => w.native.control(control),
            None => {}
        }
        Ok(())
    }

    fn update(&mut self, waker: &Waker) -> Result<Option<Instant>> {
        let w = self.window.clone();
        while w.is_open()
            && let Some(event) = w.native.next_event()
        {
            match event {
                Event::Close => w.request_close(),
                Event::Input(event) => self.dispatch(event)?,
                Event::Files(target, paths) => {
                    if self.handler.drop_files(target, &paths)? {
                        w.dirty.set(true);
                    }
                }
                Event::Ime(session, edit) => {
                    if self.ime_session() == Some(session) {
                        self.dispatch(WindowEvent::TextInput(edit))?;
                    }
                }
            }
        }
        if !w.is_open() {
            return Ok(None);
        }
        if let Some(old) = w.native.refresh_appearance() {
            let new = w.native.appearance.get();
            if old.scheme != new.scheme {
                w.scheme_listeners.notify(new.scheme);
            }
            if old.accent != new.accent {
                w.accent_listeners.notify(new.accent);
            }
            if old.reduced_motion != new.reduced_motion {
                w.motion_listeners.notify(new.reduced_motion);
            }
        }
        if let Err(error) = w.native.sync_fullscreen() {
            log::error!("Failed to update window fullscreen mode: {error}");
        }
        let state = w.native.state();
        if w.state.replace(state) != state {
            w.listeners.notify(state);
            self.dispatch(WindowEvent::StateChanged(state))?;
        }
        self.handler.poll_tasks(waker)?;
        if !w.is_open() || w.native.minimized() {
            return Ok(None);
        }
        if let Some(previous) = w.native.ime_session(self.ime_session())
            && self.handler.text_input_session() == Some(previous)
        {
            self.dispatch(WindowEvent::TextInput(ime::cancel_preedit()))?;
        }
        w.native.cursor(self.handler.pointer_cursor(input::MOUSE));
        let now = Instant::now();
        let repaint = w.native.repaint();
        let deadline = self.handler.next_redraw();
        if !repaint && !w.dirty.get() && deadline.is_none_or(|next| next > now) {
            return Ok(deadline);
        }
        if !repaint && let Some(last) = self.last_frame {
            let earliest = last + w.interval();
            if now < earliest {
                return Ok(Some(earliest));
            }
        }
        let Some((size, scale)) = w.native.dimensions()? else {
            return Ok(None);
        };
        w.dirty.set(false);
        self.dispatch(WindowEvent::FrameReady(now - self.started))?;
        if !w.is_open() {
            return Ok(None);
        }
        let expected = scale.buffer_size(size)?;
        let frame = self.handler.frame(size, scale)?;
        let animate = frame.request_callback;
        w.native.present(frame, expected, repaint)?;
        self.handler.frame_submitted()?;
        w.native.ime_caret(self.handler.caret_bounds());
        w.native.cursor(self.handler.pointer_cursor(input::MOUSE));
        self.last_frame = Some(now);
        if animate || w.dirty.get() {
            w.dirty.set(true);
            return Ok(Some(now + w.interval()));
        }
        Ok(self.handler.next_redraw())
    }
}
