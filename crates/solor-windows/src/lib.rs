//! Win32 desktop windows with CPU and optional DX12 presentation.
#![cfg(target_os = "windows")]

mod accessibility;
mod clipboard;
mod drag;
mod file_drag;
mod file_drop;
mod file_picker;
#[cfg(feature = "gpu")]
mod gpu;
mod ime;
mod input;
mod jump_list;
mod keyboard;
mod lifecycle;
mod native;
#[cfg(feature = "notifications")]
mod notifications;
mod ownership;
mod pointer;
mod popup;
pub use pointer::{WindowsBackdrop, WindowsWindowExt};
mod shell;

use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
    task::Waker,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use solor::{
    Instant, Rgba,
    platform::{
        AppMenu, AppMenuPresentation, ApplicationSender, ColorScheme, DisplayInfo, FrameSchedule,
        FrameStats, PlatformWindow, Presentation, TaskbarOverlay, TaskbarProgress, ThumbnailButton,
        TitleBarControls, WindowControl, WindowEvent, WindowHandle, WindowHandler, WindowListeners,
        WindowOptions, WindowPlacement, WindowState, WindowSubscription, channel,
    },
    raster::{DeviceSize, Rgba8},
};

pub use file_picker::{select_directories, select_files, select_save_path};
pub use jump_list::{add_recent_document, set_jump_list};
pub use lifecycle::{app_lifecycle, observe_app_lifecycle};
#[cfg(feature = "tray")]
pub use native::StatusNotifier;
pub use native::system_ui_font;
use native::{Event, NativeWindow, Repaint};
#[cfg(feature = "notifications")]
pub use notifications::{NotificationCenter, WindowsNotificationRegistration};
use ownership::Ownership;
pub use shell::{open_file_with_system, open_url, reveal_path};

type ErrorHandler = Rc<dyn Fn(WindowHandle, &anyhow::Error)>;

enum Role {
    Window,
    Popup(Box<popup::Popup>),
    DragIcon,
}

struct Runtime {
    displays: OnceCell<native::display::Watcher>,
    lifecycle: Rc<lifecycle::Lifecycle>,
    drags: drag::Drags,
    #[cfg(feature = "gpu")]
    gpu: Rc<gpu::Shared>,
    input_window: RefCell<Option<WindowHandle>>,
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
        Self::run_inner(
            #[cfg(feature = "gpu")]
            gpu::Shared::default(),
            setup,
        )
    }

    fn run_inner(
        #[cfg(feature = "gpu")] gpu: gpu::Shared,
        setup: impl FnOnce(Self) -> Result<()>,
    ) -> Result<()> {
        let pump = native::Pump::new()?;
        let _ole = file_drop::Ole::initialize()?;
        let runtime = Rc::new(Runtime {
            displays: OnceCell::new(),
            lifecycle: lifecycle::Lifecycle::start()?,
            drags: Default::default(),
            #[cfg(feature = "gpu")]
            gpu: Rc::new(gpu),
            input_window: RefCell::default(),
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
                if let Some(next) = mounted.window().native.update_touchpad() {
                    deadline = Some(deadline.map_or(next, |d| d.min(next)));
                }
                match mounted.update(&runtime.waker) {
                    Ok(Some(next)) => deadline = Some(deadline.map_or(next, |d| d.min(next))),
                    Ok(None) => {}
                    Err(error) => {
                        mounted.window().close();
                        let callback = runtime.error_handler.borrow().clone();
                        if let Some(callback) = callback {
                            callback(mounted.window().handle(), &error);
                        }
                        failure.get_or_insert(error);
                    }
                }
                // Native drag loops can hit-test and repaint this same window.
                let source = mounted.window();
                let resize = source.move_resize.take();
                let drag = source.file_drag.take();
                if resize.is_some() || drag.is_some() {
                    let source = source.clone();
                    drop(mounted);
                    if let Some(control) = resize.filter(|_| source.is_open()) {
                        source.native.control(control);
                    }
                    if let Some(drag) = drag {
                        drag.run(&source);
                    }
                }
            }
            runtime.drags.update(&windows);
            windows.retain(|w| w.mounted.borrow().window().is_open());
            if let Some(displays) = runtime.displays.get() {
                displays.dispatch();
            }
            runtime.lifecycle.dispatch();
            if !runtime.windows.borrow().is_empty() || !runtime.inboxes.borrow().is_empty() {
                continue;
            }
            if windows.is_empty() && inboxes.is_empty() {
                break;
            }
            // Native calls on one window can synchronously enqueue events on another.
            if !windows
                .iter()
                .any(|w| w.mounted.borrow().window().native.pending())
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

    /// Enumerates the current desktop in physical pixels.
    pub fn displays(&self) -> Result<Vec<DisplayInfo>> {
        self.0.upgrade().context("application has exited")?;
        Ok(native::display::displays()?)
    }

    /// Observes display topology, scale and work area changes on the UI thread.
    pub fn observe_displays(
        &self,
        listener: impl FnMut(Vec<DisplayInfo>) + 'static,
    ) -> Result<WindowSubscription> {
        let runtime = self.0.upgrade().context("application has exited")?;
        let watcher = match runtime.displays.get() {
            Some(existing) => existing,
            None => {
                let watcher = native::display::Watcher::new()?;
                runtime.displays.get_or_init(|| watcher)
            }
        };
        Ok(watcher.observe(listener))
    }

    /// Creates a hidden window and shows it once the handler is ready.
    pub fn build_window(
        &self,
        options: WindowOptions<'_>,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<WindowHandle> {
        self.open::<Rgba8>(options, Role::Window, |window, _| build(window.handle()))
    }

    fn open<T: Target + 'static>(
        &self,
        options: WindowOptions<'_>,
        role: Role,
        build: impl FnOnce(&Rc<Window>, &Runtime) -> Result<Box<dyn WindowHandler<T>>>,
    ) -> Result<WindowHandle> {
        let runtime = self.0.upgrade().context("application has exited")?;
        let icon = matches!(role, Role::DragIcon);
        let app_window = matches!(role, Role::Window);
        let window = Rc::new(Window {
            text_shaper: OnceCell::new(),
            #[cfg(feature = "gpu")]
            gpu_hooks: Default::default(),
            #[cfg(feature = "gpu")]
            video_listeners: Default::default(),
            ownership: Ownership::new(&self.0, &options)?,
            native: NativeWindow::new(&options, T::DIRECT_COMPOSITION, &role, &runtime.waker)?,
            popup: match role {
                Role::Popup(p) => Some(p),
                _ => None,
            },
            drag_pointer: Cell::default(),
            drag_target: Default::default(),
            lock_listeners: Default::default(),
            relative_listeners: Default::default(),
            open: Cell::new(true),
            dirty: Cell::new(true),
            surface_limit: Cell::new(if app_window {
                options.cpu_pixel_budget.map(SurfaceLimit::Pixels)
            } else {
                None
            }),
            guard: RefCell::default(),
            move_resize: Cell::default(),
            file_drag: RefCell::default(),
            client_decorations: Cell::new(!options.native_decorations),
            decoration_listeners: WindowListeners::default(),
            state: Cell::default(),
            listeners: WindowListeners::default(),
            scheme_listeners: WindowListeners::default(),
            accent_listeners: WindowListeners::default(),
            motion_listeners: WindowListeners::default(),
            menu_actions: WindowListeners::default(),
            menu_presentations: WindowListeners::default(),
            menu_presentation: Cell::default(),
            thumbnail_actions: WindowListeners::default(),
            schedule: FrameSchedule::default(),
            rendered: Cell::new(0),
            submitted: Cell::new(0),
            waker: runtime.waker.clone(),
        });
        if let Some(popup) = &window.popup {
            window.position_popup(popup, options.size)?;
        }
        window.schedule.set(options.frame_pacing);
        let handle = window.handle();
        let mut handler = build(&window, &runtime)?;
        if window.text_shaper.get().is_none()
            && let Some(shaper) = handler.text_shaper()
        {
            window.attach_text_shaper(shaper);
        }
        handler.set_clipboard(Rc::new(clipboard::WindowClipboard(Rc::downgrade(&window))));
        handler.set_window_resizable(window.native.resizable())?;
        if window.is_open() {
            let registered = file_drop::RegisteredWindow::new(
                View {
                    window: window.clone(),
                    handler,
                    started: Instant::now(),
                    last_frame: None,
                    semantics: Default::default(),
                    callback_pending: false,
                    idle_trim_at: None,
                    hidden_trimmed: false,
                },
                !icon,
            )?;
            window
                .native
                .attach_view(Rc::downgrade(&registered.mounted));
            window.attach_owner()?;
            window.try_show()?;
            if app_window {
                runtime.lifecycle.register(&window);
            }
            runtime.windows.borrow_mut().push(registered);
        }
        Ok(handle)
    }
}

#[derive(Clone, Copy)]
enum SurfaceLimit {
    Pixels(u64),
    #[cfg(feature = "gpu")]
    Dimension(u32),
}

struct Window {
    text_shaper: OnceCell<solor::TextShaper>,
    #[cfg(feature = "gpu")]
    gpu_hooks: OnceCell<Weak<solor_render_gpu::GpuRenderHooks>>,
    #[cfg(feature = "gpu")]
    video_listeners: RefCell<Vec<std::sync::Weak<solor::platform::VideoOutputListener>>>,
    native: NativeWindow,
    ownership: Ownership,
    drag_pointer: Cell<Option<solor::pointer::PointerSample>>,
    drag_target: drag::TargetHandler,
    lock_listeners: WindowListeners<bool>,
    relative_listeners: WindowListeners<[f64; 2]>,
    popup: Option<Box<popup::Popup>>,
    open: Cell<bool>,
    dirty: Cell<bool>,
    surface_limit: Cell<Option<SurfaceLimit>>,
    guard: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    move_resize: Cell<Option<WindowControl>>,
    file_drag: RefCell<Option<file_drag::Request>>,
    client_decorations: Cell<bool>,
    decoration_listeners: WindowListeners<bool>,
    state: Cell<WindowState>,
    listeners: WindowListeners<WindowState>,
    scheme_listeners: WindowListeners<Option<ColorScheme>>,
    accent_listeners: WindowListeners<Option<Rgba>>,
    motion_listeners: WindowListeners<bool>,
    menu_actions: WindowListeners<String>,
    menu_presentations: WindowListeners<AppMenuPresentation>,
    menu_presentation: Cell<AppMenuPresentation>,
    thumbnail_actions: WindowListeners<String>,
    schedule: FrameSchedule,
    rendered: Cell<u64>,
    submitted: Cell<u64>,
    waker: Waker,
}

impl Window {
    fn fits_surface(&self, size: DeviceSize) -> bool {
        match self.surface_limit.get() {
            Some(SurfaceLimit::Pixels(max)) => {
                u64::from(size.width) * u64::from(size.height) <= max
            }
            #[cfg(feature = "gpu")]
            Some(SurfaceLimit::Dimension(max)) => size.width.max(size.height) <= max,
            None => true,
        }
    }

    fn handle(self: &Rc<Self>) -> WindowHandle {
        WindowHandle::new(Rc::downgrade(self) as Weak<dyn PlatformWindow>)
    }

    fn interval(&self) -> Duration {
        self.schedule
            .get()
            .interval()
            .unwrap_or_else(|| self.native.refresh_interval())
    }

    fn sync_decorations(&self) {
        let enabled = self.native.client_decorations();
        if self.client_decorations.replace(enabled) != enabled {
            self.decoration_listeners.notify(enabled);
        }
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
    fn text_shaper(&self) -> Option<solor::TextShaper> {
        self.text_shaper.get().cloned()
    }

    fn attach_text_shaper(&self, shaper: solor::TextShaper) {
        let _ = self.text_shaper.set(shaper);
    }

    #[cfg(feature = "gpu")]
    fn video_output(&self) -> Option<std::sync::Arc<dyn solor::platform::VideoOutput>> {
        self.gpu_hooks.get()?.upgrade()?.video_output()
    }

    #[cfg(feature = "gpu")]
    fn observe_video_output(
        &self,
        listener: std::sync::Weak<solor::platform::VideoOutputListener>,
    ) {
        if self.gpu_hooks.get().is_none() {
            return;
        }
        let mut listeners = self.video_listeners.borrow_mut();
        listeners.retain(|entry| entry.strong_count() != 0);
        listeners.push(listener);
    }

    #[cfg(feature = "gpu")]
    fn renderer_context(&self) -> Option<Rc<dyn std::any::Any>> {
        Some(self.gpu_hooks.get()?.upgrade()?)
    }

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

    fn title_bar_controls(&self) -> TitleBarControls {
        TitleBarControls::Application
    }

    fn window_control_enabled(&self, control: WindowControl) -> bool {
        self.native.control_enabled(control)
    }

    fn client_decorations(&self) -> bool {
        self.client_decorations.get()
    }

    fn observe_client_decorations(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        self.decoration_listeners.observe(listener)
    }

    fn state(&self) -> Option<WindowState> {
        Some(self.state.get())
    }

    fn frame_stats(&self) -> Option<FrameStats> {
        Some(FrameStats {
            sampled_at: Instant::now(),
            rendered: self.rendered.get(),
            submitted: self.submitted.get(),
            presented: None,
        })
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

    fn display(&self) -> std::io::Result<DisplayInfo> {
        self.native.display()
    }

    fn placement(&self) -> std::io::Result<WindowPlacement> {
        self.native.placement()
    }

    fn set_placement(&self, placement: &WindowPlacement) -> std::io::Result<()> {
        self.native.set_placement(placement)?;
        self.waker.wake_by_ref();
        Ok(())
    }

    fn set_title(&self, title: &str) -> std::io::Result<()> {
        self.native.set_title(title)
    }

    fn set_icon(&self, icon: Option<&solor::ImageAsset>) -> std::io::Result<()> {
        self.native.set_icon(icon)
    }

    fn minimize(&self) -> std::io::Result<()> {
        if !self.window_control_enabled(WindowControl::Minimize) {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        self.native.minimize();
        Ok(())
    }

    fn set_maximized(&self, maximized: bool) -> std::io::Result<()> {
        if !self.window_control_enabled(WindowControl::ToggleMaximize) {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        self.native.set_maximized(maximized);
        Ok(())
    }

    fn set_fullscreen(&self, fullscreen: bool) -> std::io::Result<()> {
        if self.native.request_fullscreen(fullscreen) {
            self.waker.wake_by_ref();
        }
        Ok(())
    }

    fn is_always_on_top(&self) -> Option<bool> {
        Some(self.native.is_always_on_top())
    }

    fn set_always_on_top(&self, enabled: bool) -> std::io::Result<()> {
        self.native.set_always_on_top(enabled)
    }

    fn drag_files(&self, paths: Vec<std::path::PathBuf>) -> solor::platform::FileDrag {
        if self.application().is_some_and(|app| app.drags.active()) {
            return Box::pin(std::future::ready(Err(
                std::io::ErrorKind::WouldBlock.into()
            )));
        }
        file_drag::request(self, paths)
    }

    fn set_system_drag_handler(
        &self,
        handler: Box<
            dyn FnMut(solor::platform::SystemDragEvent) -> solor::platform::SystemDragResponse,
        >,
    ) -> WindowSubscription {
        self.drag_target.set(handler)
    }

    fn set_visible(&self, visible: bool) -> std::io::Result<()> {
        self.request_visibility(visible);
        Ok(())
    }

    fn skips_taskbar(&self) -> Option<bool> {
        Some(self.native.skips_taskbar())
    }

    fn set_skip_taskbar(&self, skip: bool) -> std::io::Result<()> {
        self.native.set_skip_taskbar(skip)
    }

    fn set_taskbar_progress(&self, progress: TaskbarProgress) -> std::io::Result<()> {
        self.native.set_taskbar_progress(progress)
    }

    fn set_taskbar_overlay(&self, overlay: Option<TaskbarOverlay>) -> std::io::Result<()> {
        self.native.set_taskbar_overlay(overlay)
    }

    fn set_thumbnail_buttons(&self, buttons: Vec<ThumbnailButton>) -> std::io::Result<()> {
        self.native.set_thumbnail_buttons(buttons)
    }

    fn set_app_menu(&self, menu: Option<AppMenu>) -> std::io::Result<()> {
        self.native.set_app_menu(menu)?;
        self.waker.wake_by_ref();
        Ok(())
    }

    fn app_menu_presentation(&self) -> AppMenuPresentation {
        if self.native.has_menu_bar() {
            AppMenuPresentation::Window
        } else {
            AppMenuPresentation::Local
        }
    }

    fn observe_app_menu_presentation(
        &self,
        listener: Box<dyn FnMut(AppMenuPresentation)>,
    ) -> WindowSubscription {
        self.menu_presentations.observe(listener)
    }

    fn observe_app_menu_actions(&self, listener: Box<dyn FnMut(String)>) -> WindowSubscription {
        self.menu_actions.observe(listener)
    }

    fn observe_thumbnail_actions(&self, listener: Box<dyn FnMut(String)>) -> WindowSubscription {
        self.thumbnail_actions.observe(listener)
    }

    fn activate(&self) {
        if let Some(dialog) = self.active_dialog() {
            dialog.activate();
        } else if self.native.mapped() {
            self.restore_owners();
            self.native.activate();
        }
    }
}

enum Submission {
    Complete {
        callback: bool,
        submitted: bool,
    },
    #[cfg(feature = "gpu")]
    Retry,
    #[cfg(feature = "gpu")]
    Deferred,
}

trait Target: Presentation {
    const DIRECT_COMPOSITION: bool;

    fn submit(
        window: &Window,
        frame: Self::Frame<'_>,
        size: DeviceSize,
        repaint: Option<Repaint>,
    ) -> Result<Submission>;
}

impl Target for Rgba8 {
    const DIRECT_COMPOSITION: bool = false;

    fn submit(
        window: &Window,
        frame: Self::Frame<'_>,
        size: DeviceSize,
        repaint: Option<Repaint>,
    ) -> Result<Submission> {
        let callback = frame.request_callback;
        let submitted = window.native.present(frame, size, repaint)?;
        Ok(Submission::Complete {
            callback,
            submitted,
        })
    }
}

trait Mounted {
    fn window(&self) -> &Rc<Window>;
    fn window_control_at(&self, position: solor::layout::Origin) -> Option<WindowControl>;
    fn file_drop_target(&self, position: solor::layout::Origin) -> Option<solor::NodeId>;
    fn update(&mut self, waker: &Waker) -> Result<Option<Instant>>;
}

struct View<T: Target> {
    window: Rc<Window>,
    handler: Box<dyn WindowHandler<T>>,
    started: Instant,
    last_frame: Option<Instant>,
    semantics: accessibility::Tree,
    callback_pending: bool,
    idle_trim_at: Option<Instant>,
    hidden_trimmed: bool,
}

impl<T: Target> View<T> {
    fn ime_session(&self) -> Option<u64> {
        self.handler
            .text_input_session()
            .filter(|_| self.handler.text_input_ime_enabled())
    }

    fn dispatch_input(&mut self, event: WindowEvent, double_click: bool) -> Result<()> {
        if self.dispatch(event, double_click)? {
            self.window.dirty.set(true);
        }
        Ok(())
    }

    fn dispatch(&mut self, event: WindowEvent, double_click: bool) -> Result<bool> {
        let w = &self.window;
        let app = self.window.application();
        let input = app
            .as_ref()
            .filter(|_| matches!(event, WindowEvent::Pointer(_) | WindowEvent::Key(_)));
        let previous = input.and_then(|runtime| runtime.input_window.replace(Some(w.handle())));
        let pointer = w.drag_pointer.replace(match &event {
            WindowEvent::Pointer(
                solor::pointer::PointerInput::Down(s, _) | solor::pointer::PointerInput::Move(s),
            ) => Some(*s),
            _ => None,
        });
        let response = self.handler.event(event);
        w.drag_pointer.set(pointer);
        if let Some(runtime) = input {
            runtime.input_window.replace(previous);
        }
        let response = response?;
        match response.window_control {
            Some(WindowControl::Close) => w.request_close(),
            Some(WindowControl::Drag) if double_click => {
                w.native.control(WindowControl::ToggleMaximize)
            }
            Some(control @ (WindowControl::Drag | WindowControl::Resize(_))) => {
                w.move_resize.set(Some(control));
            }
            Some(control) => {
                w.native.control(control);
                if control == WindowControl::ToggleDecorations {
                    w.sync_decorations();
                }
            }
            None => {}
        }
        Ok(response.redraw)
    }
}

impl<T: Target> Mounted for View<T> {
    fn window(&self) -> &Rc<Window> {
        &self.window
    }

    fn window_control_at(&self, position: solor::layout::Origin) -> Option<WindowControl> {
        self.handler.window_control_at(position)
    }

    fn file_drop_target(&self, position: solor::layout::Origin) -> Option<solor::NodeId> {
        self.handler.file_drop_target(position)
    }

    fn update(&mut self, waker: &Waker) -> Result<Option<Instant>> {
        let w = self.window.clone();
        w.sync_popup();
        if w.native.geometry_changed() {
            if w.native.pointer_locked()
                && let Err(e) = w.native.sync_lock()
            {
                log::warn!("Failed to reposition pointer lock: {e}");
            }
            w.reposition_child();
        }
        while w.is_open()
            && let Some(event) = w.native.next_event()
        {
            match event {
                Event::RenderError(error) => return Err(error),
                Event::Close => w.request_close(),
                Event::MenuAction(id) => w.menu_actions.notify(id),
                Event::ThumbnailAction(id) => w.thumbnail_actions.notify(id),
                Event::PointerLock(active) => w.lock_listeners.notify(active),
                Event::Relative(delta) => w.relative_listeners.notify(delta),
                Event::BeginDrag(id) => self.dispatch_input(
                    WindowEvent::Pointer(solor::pointer::PointerInput::Cancel(id)),
                    false,
                )?,
                Event::Input(event) => {
                    if let WindowEvent::KeyboardFocus(focused) = &event
                        && let Some(provider) = w.native.accessibility()
                    {
                        provider.focus(*focused);
                    }
                    if matches!(event, WindowEvent::KeyboardFocus(true))
                        && let Err(e) = w.native.sync_lock()
                    {
                        log::warn!("Failed to restore pointer lock: {e}");
                    }
                    if !w
                        .application()
                        .is_some_and(|app| app.drags.consume(&w, &event))
                    {
                        self.dispatch_input(event, false)?;
                    }
                }
                Event::DoubleClick(event) => self.dispatch_input(event, true)?,
                Event::Files(target, paths) => {
                    if self.handler.drop_files(target, &paths)? {
                        w.dirty.set(true);
                    }
                }
                Event::Ime(session, edit) => {
                    if self.ime_session() == Some(session) {
                        self.dispatch_input(WindowEvent::TextInput(edit), false)?;
                    }
                }
            }
        }
        if self.semantics.dispatch(&w, self.handler.as_mut())? {
            w.dirty.set(true);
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
        if w.native.mapped() {
            if let Err(error) = w.native.sync_fullscreen() {
                log::error!("Failed to update window fullscreen mode: {error}");
            }
            w.native.sync_maximized();
            w.native.sync_content(waker)?;
        }
        let state = w.native.state();
        let previous = w.state.replace(state);
        if previous.fullscreen != state.fullscreen {
            w.sync_decorations();
        }
        let presentation = w.app_menu_presentation();
        if w.menu_presentation.replace(presentation) != presentation {
            w.menu_presentations.notify(presentation);
        }
        if previous != state {
            w.listeners.notify(state);
            self.dispatch_input(WindowEvent::StateChanged(state), false)?;
        }
        self.handler.poll_tasks(waker)?;
        if !w.is_open() || (w.native.awaiting_first_show() && !w.try_show()?) {
            return Ok(None);
        }
        if !w.native.can_present() {
            if !self.hidden_trimmed {
                self.handler.trim_hidden();
                self.hidden_trimmed = true;
                self.idle_trim_at = None;
            }
            return Ok(None);
        }
        if let Some(previous) = w.native.ime_session(self.ime_session())
            && self.handler.text_input_session() == Some(previous)
        {
            self.dispatch_input(WindowEvent::TextInput(ime::cancel_preedit()), false)?;
        }
        w.native.cursor(self.handler.pointer_cursor(input::MOUSE));
        #[cfg(feature = "gpu")]
        if let Some(hooks) = w.gpu_hooks.get().and_then(Weak::upgrade)
            && hooks.detach_lost()
        {
            w.surface_limit.set(None);
            w.dirty.set(true);
        }
        let repaint = w.native.take_repaint();
        let deadline = self.handler.next_redraw();
        // A dirty view can return Instant::now() on every query.
        let now = Instant::now();
        let redraw = repaint.is_some() || w.dirty.get() || deadline.is_some_and(|next| next <= now);
        if !redraw && let Some(provider) = w.native.accessibility() {
            self.semantics.sync(provider, self.handler.as_mut(), None)?;
        }
        if !redraw && !self.callback_pending {
            if let Some(trim_at) = self.idle_trim_at {
                if now >= trim_at {
                    self.idle_trim_at = None;
                    self.handler.trim_idle();
                } else {
                    return Ok(Some(deadline.map_or(trim_at, |d| d.min(trim_at))));
                }
            }
            return Ok(deadline);
        }
        if repaint.is_none()
            && let Some(last) = self.last_frame
        {
            let earliest = last + w.interval();
            if now < earliest {
                return Ok(Some(earliest));
            }
        }
        let Some((size, scale)) = w.native.dimensions()? else {
            return Ok(None);
        };
        let expected = scale.buffer_size(size)?;
        if !w.fits_surface(expected) {
            // WM_SIZE requests a full repaint. Keep pending work without
            // scheduling animation ticks while the surface cannot be drawn.
            self.last_frame = None;
            w.dirty.set(true);
            return Ok(None);
        }
        w.dirty.set(false);
        self.callback_pending = false;
        let requested = self.dispatch(WindowEvent::FrameReady(now - self.started), false)?;
        if !w.is_open() {
            return Ok(None);
        }
        if !redraw && !requested && !w.dirty.get() {
            return Ok(self.handler.next_redraw());
        }
        let frame = self.handler.frame(size, scale)?;
        match T::submit(&w, frame, expected, repaint)? {
            Submission::Complete {
                callback,
                submitted,
            } => {
                w.rendered.set(w.rendered.get() + 1);
                if submitted {
                    w.submitted.set(w.submitted.get() + 1);
                }
                self.handler.frame_submitted()?;
                if let Some(provider) = w.native.accessibility() {
                    self.semantics
                        .sync(provider, self.handler.as_mut(), Some(scale.0))?;
                }
                w.native.ime_caret(self.handler.caret_bounds());
                w.native.cursor(self.handler.pointer_cursor(input::MOUSE));
                self.last_frame = Some(now);
                self.callback_pending = callback;
                self.hidden_trimmed = false;
                if submitted {
                    self.idle_trim_at = Some(now + std::time::Duration::from_secs(3));
                }
            }
            #[cfg(feature = "gpu")]
            Submission::Retry => {
                w.dirty.set(true);
                return Ok(Some(now + w.native.refresh_interval()));
            }
            #[cfg(feature = "gpu")]
            Submission::Deferred => return Ok(None),
        }
        if w.dirty.get() || self.callback_pending {
            return Ok(Some(now + w.interval()));
        }
        let next = self.handler.next_redraw();
        Ok(match (next, self.idle_trim_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        })
    }
}
