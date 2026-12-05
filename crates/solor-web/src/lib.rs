//! Hosts Solor views in a browser canvas with CPU or WebGPU rendering.

#![cfg(all(target_arch = "wasm32", target_os = "unknown"))]

mod clipboard;
mod cursor;
mod drop_files;
mod font;
#[cfg(feature = "gpu")]
mod gpu;
mod ime;
mod input;
mod lifecycle;
mod logging;
mod navigation;
mod open_url;
mod presentation;
mod sharing;
mod text;
mod window_state;

pub use font::register_web_font;
pub use lifecycle::{app_lifecycle, observe_app_lifecycle};
pub use logging::init_web_logging;
pub use open_url::open_url;
pub use sharing::share;

use presentation::{CanvasRenderer, Frame};
use solor::{
    Instant, Render, Ui,
    layout::{Origin, Size},
    platform::{
        ColorScheme, PlatformWindow, Renderer, UiWindow, WindowBackground, WindowEvent,
        WindowHandle, WindowHandler, WindowOptions, WindowState, WindowSubscription,
    },
    px,
    raster::RasterScale,
};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::{Rc, Weak},
    sync::Arc,
    task::{Wake, Waker},
};
use wasm_bindgen::{JsCast, JsError, JsValue, closure::Closure};
use web_sys::{
    Event, EventTarget, HtmlCanvasElement, MediaQueryList, MessageChannel, MessagePort,
    ResizeObserver,
};

type BrowserResult<T> = Result<T, JsValue>;

thread_local! {
    static PAGE_VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

/// Mounts and retains the application's view on the canvas provided by `cargo solor run`.
/// Call this from the application's entry point.
pub fn run_web(ui: Ui, root: impl Render) -> BrowserResult<()> {
    mount_page(None, WindowBackground::Opaque, Renderer::Cpu, ui, |_| root)
}

/// Builds the root with its browser window handle, then mounts the page view.
/// A WebGPU request starts asynchronous initialization and falls back to CPU
/// if initialization fails before the visible canvas binds a GPU context.
pub fn run_web_with_options<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> BrowserResult<()> {
    mount_page(
        Some(options.title),
        options.background,
        options.renderer.unwrap_or(Renderer::Cpu),
        ui,
        root,
    )
}

fn mount_page<R: Render>(
    title: Option<&str>,
    background: WindowBackground,
    renderer: Renderer,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> BrowserResult<()> {
    PAGE_VIEW.with(|view| {
        let mut view = view
            .try_borrow_mut()
            .map_err(|_| JsError::new("a Solor page view is already mounting"))?;
        if view.is_some() {
            return Err(JsError::new("a Solor page view is already mounted").into());
        }
        let document = web_sys::window()
            .and_then(|window| window.document())
            .ok_or_else(|| JsError::new("no browser document for the Solor page view"))?;
        let canvas = document
            .get_element_by_id("solor-canvas")
            .and_then(|element| element.dyn_into::<HtmlCanvasElement>().ok())
            .ok_or_else(|| JsError::new("the page requires a canvas with id solor-canvas"))?;
        let renderer = match canvas.get_attribute("data-solor-renderer").as_deref() {
            Some("cpu") => Renderer::Cpu,
            Some("gpu") => Renderer::Gpu,
            None => renderer,
            Some(_) => {
                return Err(JsError::new("expected cpu or gpu for data-solor-renderer").into());
            }
        };
        let mounted = WebView::mount_with_renderer(canvas, ui, root, title, background, renderer)?;
        *view = Some(mounted);
        Ok(())
    })
}

struct WindowLife {
    window: web_sys::Window,
    // Window operations can run while an input or frame callback borrows the view.
    open: Cell<bool>,
    pending_title: Cell<Option<String>>,
    state: window_state::State,
    reduced_motion: Option<MediaQueryList>,
    color_scheme: Option<MediaQueryList>,
    wake: async_channel::Sender<()>,
}

impl WindowLife {
    fn apply_title(&self, document: &web_sys::Document) {
        if let Some(title) = self.pending_title.take() {
            document.set_title(&title);
        }
    }

    fn observe_query(
        &self,
        query: Option<&MediaQueryList>,
        mut listener: impl FnMut(bool) + 'static,
    ) -> WindowSubscription {
        let Some(query) = query else {
            return WindowSubscription::default();
        };
        let observed = query.clone();
        let wake = self.wake.downgrade();
        let mut last = query.matches();
        let callback = Closure::new(move |_: Event| {
            let next = observed.matches();
            if next != last && wake.upgrade().is_some() {
                last = next;
                listener(next);
            }
        });
        match Listener::new(query.as_ref(), "change", callback) {
            Ok(listener) => WindowSubscription::new(move || drop(listener)),
            Err(error) => {
                log::warn!("observe browser media query {}: {error:?}", query.media());
                WindowSubscription::default()
            }
        }
    }
}

fn color_scheme(dark: bool) -> ColorScheme {
    if dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

impl PlatformWindow for WindowLife {
    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn set_title(&self, title: &str) -> io::Result<()> {
        self.pending_title.set(Some(title.to_owned()));
        let _ = self.wake.try_send(());
        Ok(())
    }

    fn current_route(&self) -> io::Result<Option<String>> {
        navigation::current(&self.window)
    }

    fn push_route(&self, route: &str) -> io::Result<()> {
        navigation::push(&self.window, route)
    }

    fn observe_route(&self, changed: Box<dyn FnMut()>) -> io::Result<Option<WindowSubscription>> {
        navigation::observe(&self.window, changed).map(Some)
    }

    fn state(&self) -> Option<WindowState> {
        self.open.get().then(|| self.state.get())
    }

    fn observe_state(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        if self.open.get() {
            self.state.observe(listener)
        } else {
            WindowSubscription::default()
        }
    }

    fn prefers_reduced_motion(&self) -> bool {
        self.reduced_motion
            .as_ref()
            .is_some_and(MediaQueryList::matches)
    }

    fn observe_reduced_motion(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        self.observe_query(self.reduced_motion.as_ref(), listener)
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        self.color_scheme
            .as_ref()
            .map(|query| color_scheme(query.matches()))
    }

    fn observe_color_scheme(
        &self,
        mut listener: Box<dyn FnMut(Option<ColorScheme>)>,
    ) -> WindowSubscription {
        self.observe_query(self.color_scheme.as_ref(), move |dark| {
            listener(Some(color_scheme(dark)))
        })
    }

    fn set_close_guard(&self, _handler: Rc<dyn Fn() -> bool>) {}

    fn close(&self) {
        self.open.set(false);
        self.wake.close();
    }
}

/// A mounted view and its browser event loop. Dropping it detaches the view.
pub struct WebView {
    state: Rc<RefCell<State>>,
    task_port: MessagePort,
    observer: ResizeObserver,
    _resize_callback: Closure<dyn FnMut()>,
    listeners: Vec<Listener>,
    added_tab_index: bool,
}

impl WebView {
    /// Mounts `root` in an existing canvas. Set the canvas size through CSS.
    /// Retain the returned value for as long as the view should receive events.
    pub fn mount(canvas: HtmlCanvasElement, ui: Ui, root: impl Render) -> BrowserResult<Self> {
        Self::mount_with_renderer(
            canvas,
            ui,
            |_| root,
            None,
            WindowBackground::Opaque,
            Renderer::Cpu,
        )
    }

    fn mount_with_renderer<R: Render>(
        canvas: HtmlCanvasElement,
        mut ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
        title: Option<&str>,
        background: WindowBackground,
        renderer: Renderer,
    ) -> BrowserResult<Self> {
        logging::install_default_logger();
        let (document, window) = canvas
            .owner_document()
            .and_then(|document| document.default_view().map(|window| (document, window)))
            .ok_or_else(|| JsError::new("canvas has no browser window"))?;
        let presenter = match renderer {
            Renderer::Cpu => {
                let cpu = CanvasRenderer::cpu(canvas.clone(), background)?;
                log::info!("Web renderer: CPU");
                cpu
            }
            #[cfg(feature = "gpu")]
            Renderer::Gpu => CanvasRenderer::Starting,
            #[cfg(not(feature = "gpu"))]
            Renderer::Gpu => return Err(JsError::new("WebGPU requires the `gpu` feature").into()),
        };
        ui.use_missing_glyph_placeholders();
        ui.set_default_platform_text(Rc::new(text::BrowserText::new(&canvas)?));
        ui.set_clipboard(Rc::new(clipboard::BrowserClipboard(window.clone())));
        let (wake, wakes) = async_channel::bounded(1);
        let waker = Waker::from(Arc::new(BrowserWake(wake.clone())));
        let life = Rc::new(WindowLife {
            window: window.clone(),
            open: Cell::new(true),
            pending_title: Cell::new(title.map(str::to_owned)),
            state: window_state::State::new(&document),
            reduced_motion: window
                .match_media("(prefers-reduced-motion: reduce)")
                .ok()
                .flatten(),
            color_scheme: window
                .match_media("(prefers-color-scheme: dark)")
                .ok()
                .flatten(),
            wake,
        });
        let target = Rc::downgrade(&life);
        let handle = WindowHandle::new(target);
        let mounted = UiWindow::with_renderer(ui, root(handle), presenter).map_err(js_error)?;
        let ime = ime::Ime::new(&canvas)?;
        let state = Rc::new_cyclic(|state: &Weak<RefCell<State>>| {
            let frame_state = state.clone();
            let frame_callback = Closure::new(move || dispatch(&frame_state, State::on_frame));
            let timer_state = state.clone();
            let timer_callback = Closure::new(move || {
                dispatch(&timer_state, |state| {
                    state.timer = None;
                    state.request_frame()
                })
            });
            RefCell::new(State {
                window,
                canvas: canvas.clone(),
                life: life.clone(),
                mounted,
                ime,
                cursor: cursor::MouseCursor::new(canvas.style()),
                keyboard_focused: false,
                waker,
                frame_callback,
                timer_callback,
                frame: None,
                timer: None,
                start: Instant::now(),
                dirty: true,
                file_drag: None,
                file_drop_hover: None,
            })
        });

        let mut listeners = input::listen(&canvas, &state)?;
        ime::listen(&state, &mut listeners)?;
        clipboard::listen(&canvas, &state, &mut listeners)?;
        drop_files::listen(&canvas, &state, &mut listeners)?;
        window_state::listen(&document, &life, &mut listeners)?;

        let channel = MessageChannel::new()?;
        let task_port = channel.port1();
        let task_sender = channel.port2();
        let task_pending = Rc::new(Cell::new(false));
        let task_state = Rc::downgrade(&state);
        let pending = task_pending.clone();
        let poll_tasks = Closure::new(move |_: Event| {
            pending.set(false);
            dispatch(&task_state, State::poll_tasks);
        });
        listeners.push(Listener::new(task_port.as_ref(), "message", poll_tasks)?);
        task_port.start();

        let resize_state = Rc::downgrade(&state);
        let window_resize = Closure::new(move |_: Event| dispatch(&resize_state, State::redraw));
        listeners.push(Listener::new(
            state.borrow().window.as_ref(),
            "resize",
            window_resize,
        )?);

        let resize_state = Rc::downgrade(&state);
        let resize_callback = Closure::new(move || dispatch(&resize_state, State::redraw));
        let observer = ResizeObserver::new(resize_callback.as_ref().unchecked_ref())?;
        observer.observe(&canvas);
        let mut view = Self {
            state,
            task_port,
            observer,
            _resize_callback: resize_callback,
            listeners,
            added_tab_index: false,
        };
        if !canvas.has_attribute("tabindex") {
            canvas.set_tab_index(0);
            view.added_tab_index = true;
        }
        if life.is_open() {
            let focus = {
                let mut state = view.state.borrow_mut();
                state.sync_keyboard_focus()?;
                state.request_frame()?;
                state.sync_ime()?
            };
            if let Some(focus) = focus {
                focus.apply();
            }
            life.apply_title(&document);
            // The mounted root may already have tasks, before its waker is installed.
            let _ = life.wake.try_send(());
        }
        #[cfg(feature = "gpu")]
        if life.is_open() && renderer == Renderer::Gpu {
            let weak = Rc::downgrade(&view.state);
            wasm_bindgen_futures::spawn_local(async move {
                let startup = gpu::Startup::new().await;
                dispatch(&weak, |state| state.finish_gpu_startup(startup, background));
            });
        }
        let state = Rc::downgrade(&view.state);
        let life = Rc::downgrade(&life);
        wasm_bindgen_futures::spawn_local(async move {
            while wakes.recv().await.is_ok() {
                let Some(life) = life.upgrade().filter(|life| life.is_open()) else {
                    break;
                };
                life.apply_title(&document);
                // Each batch gets a browser task turn, even if a future wakes itself.
                if !task_pending.replace(true)
                    && let Err(error) = task_sender.post_message(&JsValue::UNDEFINED)
                {
                    dispatch(&state, |_| Err(error));
                }
            }
            task_sender.close();
            PAGE_VIEW.with(|page| {
                let closed = {
                    let mut page = page.borrow_mut();
                    page.take_if(|view| std::ptr::eq(state.as_ptr(), Rc::as_ptr(&view.state)))
                };
                drop(closed);
            });
        });
        Ok(view)
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.task_port.close();
        self.observer.disconnect();
        self.listeners.clear();
        let mut state = self.state.borrow_mut();
        state.stop();
        if self.added_tab_index && state.canvas.get_attribute("tabindex").as_deref() == Some("0") {
            let _ = state.canvas.remove_attribute("tabindex");
        }
    }
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsError::new(&format!("{error:#}")).into()
}

struct BrowserWake(async_channel::Sender<()>);

impl Wake for BrowserWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

struct Listener {
    target: EventTarget,
    name: &'static str,
    callback: Closure<dyn FnMut(Event)>,
}

impl Listener {
    fn new(
        target: &EventTarget,
        name: &'static str,
        callback: Closure<dyn FnMut(Event)>,
    ) -> BrowserResult<Self> {
        target.add_event_listener_with_callback(name, callback.as_ref().unchecked_ref())?;
        Ok(Self {
            target: target.clone(),
            name,
            callback,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self
            .target
            .remove_event_listener_with_callback(self.name, self.callback.as_ref().unchecked_ref());
    }
}

fn dispatch(state: &Weak<RefCell<State>>, action: impl FnOnce(&mut State) -> BrowserResult<()>) {
    let Some(state) = state.upgrade() else {
        return;
    };
    let focus = {
        let mut state = state.borrow_mut();
        if !state.life.is_open() {
            return;
        }
        match action(&mut state).and_then(|()| {
            if state.life.is_open() {
                state.sync_ime()
            } else {
                Ok(None)
            }
        }) {
            Ok(focus) => focus,
            Err(error) => {
                state.stop();
                web_sys::console::error_1(&error);
                return;
            }
        }
    };
    if let Some(focus) = focus {
        focus.apply();
    }
}

struct State {
    window: web_sys::Window,
    canvas: HtmlCanvasElement,
    life: Rc<WindowLife>,
    mounted: UiWindow<CanvasRenderer>,
    ime: ime::Ime,
    cursor: cursor::MouseCursor,
    keyboard_focused: bool,
    waker: Waker,
    frame_callback: Closure<dyn FnMut()>,
    timer_callback: Closure<dyn FnMut()>,
    frame: Option<i32>,
    timer: Option<(Instant, i32)>,
    start: Instant,
    dirty: bool,
    file_drag: Option<Origin>,
    file_drop_hover: Option<solor::NodeId>,
}

impl State {
    #[cfg(feature = "gpu")]
    fn finish_gpu_startup(
        &mut self,
        startup: anyhow::Result<gpu::Startup>,
        background: WindowBackground,
    ) -> BrowserResult<()> {
        let renderer = match startup.and_then(|gpu| gpu.attach(self.canvas.clone(), background)) {
            Ok(gpu) => {
                log::info!("Web renderer: WebGPU");
                CanvasRenderer::Gpu(Box::new(gpu))
            }
            Err(error) => {
                log::warn!("WebGPU initialization failed, using CPU: {error:#}");
                CanvasRenderer::cpu(self.canvas.clone(), background)?
            }
        };
        *self.mounted.renderer_mut() = renderer;
        self.redraw()
    }

    fn redraw(&mut self) -> BrowserResult<()> {
        self.dirty = true;
        self.request_frame()
    }

    fn request_frame(&mut self) -> BrowserResult<()> {
        #[cfg(feature = "gpu")]
        if matches!(self.mounted.renderer_mut(), CanvasRenderer::Starting) {
            return Ok(());
        }
        if self.frame.is_none() {
            self.frame = Some(
                self.window
                    .request_animation_frame(self.frame_callback.as_ref().unchecked_ref())?,
            );
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.life.close();
        let _ = self.cursor.apply(None);
        if let Some(frame) = self.frame.take() {
            let _ = self.window.cancel_animation_frame(frame);
        }
        if let Some((_, timer)) = self.timer.take() {
            self.window.clear_timeout_with_handle(timer);
        }
    }

    fn schedule_redraw(&mut self) -> BrowserResult<()> {
        let deadline = self.mounted.next_redraw();
        let now = Instant::now();
        if self.dirty || deadline.is_some_and(|deadline| deadline <= now) {
            if let Some((_, timer)) = self.timer.take() {
                self.window.clear_timeout_with_handle(timer);
            }
            return self.request_frame();
        }
        if self.timer.map(|(deadline, _)| deadline) == deadline {
            return Ok(());
        }
        if let Some((_, timer)) = self.timer.take() {
            self.window.clear_timeout_with_handle(timer);
        }
        if let Some(deadline) = deadline {
            let delay = deadline.duration_since(now).as_secs_f64() * 1_000.;
            let timer = self
                .window
                .set_timeout_with_callback_and_timeout_and_arguments_0(
                    self.timer_callback.as_ref().unchecked_ref(),
                    delay.ceil() as i32,
                )?;
            self.timer = Some((deadline, timer));
        }
        Ok(())
    }

    fn poll_tasks(&mut self) -> BrowserResult<()> {
        self.mounted.poll_tasks(&self.waker).map_err(js_error)?;
        if self.life.is_open() {
            self.schedule_redraw()?;
        }
        Ok(())
    }

    fn on_frame(&mut self) -> BrowserResult<()> {
        self.frame = None;
        let response = self
            .mounted
            .event(WindowEvent::FrameReady(self.start.elapsed()))
            .map_err(js_error)?;
        if self.dirty || response.redraw {
            self.dirty = false;
            let rect = self.canvas.get_bounding_client_rect();
            if rect.width() <= 0. || rect.height() <= 0. {
                // ResizeObserver reactivates drawing when a hidden canvas becomes visible.
                return Ok(());
            }
            self.draw(Size {
                width: px(rect.width() as f32),
                height: px(rect.height() as f32),
            })?;
            self.position_ime(&rect)?;
        }
        self.schedule_redraw()
    }

    fn draw(&mut self, size: Size) -> BrowserResult<()> {
        let animate = match self
            .mounted
            .frame(size, RasterScale(self.window.device_pixel_ratio()))
            .map_err(js_error)?
        {
            Frame::Presented { animate } => animate,
            #[cfg(feature = "gpu")]
            Frame::Retry => {
                self.dirty = true;
                return self.request_frame();
            }
        };
        self.mounted.frame_submitted().map_err(js_error)?;
        self.sync_cursor()?;
        self.update_file_drop_hover()?;
        if animate {
            self.request_frame()?;
        }
        Ok(())
    }

    fn input_event(&mut self, event: WindowEvent) -> BrowserResult<()> {
        self.dirty |= self.mounted.event(event).map_err(js_error)?.redraw;
        self.schedule_redraw()
    }
}
