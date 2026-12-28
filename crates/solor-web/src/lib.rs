//! Hosts Solor views in a browser canvas with CPU or WebGPU rendering.

#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
mod accessibility;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod clipboard;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod cursor;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod drop_files;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod font;
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "gpu"))]
mod gpu;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod ime;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod input;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod lifecycle;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod logging;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod navigation;
#[cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    feature = "notifications"
))]
mod notifications;
#[cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    feature = "notifications"
))]
pub use notifications::NotificationCenter;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod open_url;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod presentation;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod sharing;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod svg;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod text;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod window_state;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use font::{query_local_font_families, register_web_font};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use lifecycle::{app_lifecycle, observe_app_lifecycle};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use logging::init_web_logging;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use open_url::open_url;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use sharing::share;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use svg::rasterize_svg;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use presentation::{CanvasRenderer, Frame};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use solor::{
    Instant, Render, Ui,
    layout::{Origin, Size},
    platform::{
        ColorScheme, PlatformWindow, Renderer, UiWindow, WindowEvent, WindowHandle, WindowHandler,
        WindowOptions, WindowState, WindowSubscription,
    },
    px,
    raster::RasterScale,
};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use std::{
    cell::{Cell, RefCell},
    io,
    rc::{Rc, Weak},
    sync::Arc,
    task::{Wake, Waker},
};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use wasm_bindgen::{JsCast, JsError, JsValue, closure::Closure};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web_sys::{
    AddEventListenerOptions, Event, EventTarget, HtmlCanvasElement, MediaQueryList, MessageChannel,
    MessagePort, ResizeObserver,
};

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type BrowserResult<T> = Result<T, JsValue>;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
thread_local! {
    static PAGE_VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

/// Mounts and retains the application's view on the canvas provided by `cargo solor run`.
/// Call this from the application's entry point.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn run_web(ui: Ui, root: impl Render) -> BrowserResult<()> {
    mount_page(
        None,
        WindowOptions::new(""),
        ui,
        |_| root,
        #[cfg(feature = "gpu")]
        None,
    )
}

/// Builds the root with its browser window handle, then mounts the page view.
/// A WebGPU request starts asynchronous initialization and falls back to CPU
/// if initialization fails before the visible canvas binds a GPU context.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn run_web_with_options<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> BrowserResult<()> {
    mount_page(
        Some(options.title),
        options,
        ui,
        root,
        #[cfg(feature = "gpu")]
        None,
    )
}

/// Mounts the page with device requirements retained across WebGPU recovery.
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "gpu"))]
pub fn run_with_gpu_requirements<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
    requirements: Option<solor_render_gpu::GpuRequirements>,
) -> BrowserResult<()> {
    mount_page(Some(options.title), options, ui, root, requirements)
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn mount_page<R: Render>(
    title: Option<&str>,
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
    #[cfg(feature = "gpu")] requirements: Option<solor_render_gpu::GpuRequirements>,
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
            None => options.renderer.unwrap_or(Renderer::Cpu),
            Some(_) => {
                return Err(JsError::new("expected cpu or gpu for data-solor-renderer").into());
            }
        };
        let mounted = WebView::mount_with_renderer(
            canvas,
            ui,
            root,
            title,
            options,
            renderer,
            #[cfg(feature = "gpu")]
            requirements.unwrap_or_default(),
        )?;
        *view = Some(mounted);
        Ok(())
    })
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
struct WindowLife {
    pub(crate) schedule: solor::platform::FrameSchedule,
    text_shaper: solor::TextShaper,
    window: web_sys::Window,
    // Window operations can run while an input or frame callback borrows the view.
    #[cfg(feature = "gpu")]
    gpu_hooks: RefCell<Option<Rc<solor_render_gpu::GpuRenderHooks>>>,
    redraw_requested: Cell<bool>,
    open: Cell<bool>,
    pending_title: Cell<Option<String>>,
    pending_a11y_title: Cell<Option<String>>,
    state: window_state::State,
    reduced_motion: Option<MediaQueryList>,
    color_scheme: Option<MediaQueryList>,
    wake: async_channel::Sender<()>,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl WindowLife {
    fn apply_title(&self, document: &web_sys::Document) {
        if let Some(title) = self.pending_title.take() {
            document.set_title(&title);
        }
    }

    fn take_a11y_title(&self) -> Option<String> {
        self.pending_a11y_title.take()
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

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn color_scheme(dark: bool) -> ColorScheme {
    if dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl PlatformWindow for WindowLife {
    fn frame_schedule(&self) -> Option<&solor::platform::FrameSchedule> {
        Some(&self.schedule)
    }

    fn request_redraw(&self) {
        if !self.redraw_requested.replace(true) {
            let _ = self.wake.try_send(());
        }
    }

    #[cfg(feature = "gpu")]
    fn renderer_context(&self) -> Option<Rc<dyn std::any::Any>> {
        Some(self.gpu_hooks.borrow().clone()?)
    }

    fn text_shaper(&self) -> Option<solor::TextShaper> {
        Some(self.text_shaper.clone())
    }

    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn set_title(&self, title: &str) -> io::Result<()> {
        let owned = title.to_owned();
        self.pending_title.set(Some(owned.clone()));
        self.pending_a11y_title.set(Some(owned));
        let _ = self.wake.try_send(());
        Ok(())
    }

    fn set_fullscreen(&self, fullscreen: bool) -> io::Result<()> {
        let document = self.window.document().ok_or(io::ErrorKind::BrokenPipe)?;
        window_state::set_fullscreen(&document, fullscreen)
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
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub struct WebView {
    state: Rc<RefCell<State>>,
    task_port: MessagePort,
    observer: ResizeObserver,
    _resize_callback: Closure<dyn FnMut()>,
    listeners: Vec<Listener>,
    added_tab_index: bool,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl WebView {
    /// Mounts `root` in an existing canvas. Set the canvas size through CSS.
    /// Retain the returned value for as long as the view should receive events.
    pub fn mount(canvas: HtmlCanvasElement, ui: Ui, root: impl Render) -> BrowserResult<Self> {
        Self::mount_with_renderer(
            canvas,
            ui,
            |_| root,
            None,
            WindowOptions::new(""),
            Renderer::Cpu,
            #[cfg(feature = "gpu")]
            Default::default(),
        )
    }

    fn mount_with_renderer<R: Render>(
        canvas: HtmlCanvasElement,
        mut ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
        title: Option<&str>,
        options: WindowOptions<'_>,
        renderer: Renderer,
        #[cfg(feature = "gpu")] requirements: solor_render_gpu::GpuRequirements,
    ) -> BrowserResult<Self> {
        let background = options.background;
        let budget = options.cpu_pixel_budget;
        logging::install_default_logger();
        let (document, window) = canvas
            .owner_document()
            .and_then(|document| document.default_view().map(|window| (document, window)))
            .ok_or_else(|| JsError::new("canvas has no browser window"))?;
        solor::keyboard::set_uses_command_modifier(input::is_apple_browser(&window));
        let presenter = match renderer {
            Renderer::Cpu => {
                let cpu = CanvasRenderer::cpu(canvas.clone(), background, budget)?;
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
            text_shaper: ui.text_shaper(),
            #[cfg(feature = "gpu")]
            gpu_hooks: Default::default(),
            schedule: Default::default(),
            redraw_requested: Cell::default(),
            open: Cell::new(true),
            pending_title: Cell::new(title.map(str::to_owned)),
            pending_a11y_title: Cell::new(None),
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
        life.schedule.set(options.frame_pacing);
        let target = Rc::downgrade(&life);
        let handle = WindowHandle::new(target);
        #[cfg(feature = "gpu")]
        if renderer == Renderer::Gpu {
            let window = handle.clone();
            life.gpu_hooks
                .replace(Some(solor_render_gpu::GpuRenderHooks::new(move || {
                    window.request_redraw()
                })));
        }
        let mounted = UiWindow::with_renderer(ui, root(handle), presenter).map_err(js_error)?;
        let auto_enable_a11y = matches!(
            canvas.get_attribute("data-solor-a11y").as_deref(),
            Some("always" | "true")
        );
        let a11y =
            accessibility::Accessibility::new(&canvas, title.map(str::to_owned), auto_enable_a11y)?;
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
                a11y,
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
                gesture_scale: None,
            })
        });

        let mut listeners = input::listen(&canvas, &state)?;
        accessibility::listen(&state, &mut listeners)?;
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
        #[cfg(feature = "gpu")]
        let recovery_requirements = requirements.clone();
        let poll_tasks = Closure::new(move |_: Event| {
            pending.set(false);
            dispatch(&task_state, |state| {
                #[cfg(feature = "gpu")]
                if let CanvasRenderer::Gpu(gpu) = state.mounted.renderer()
                    && gpu.watch.is_lost()
                {
                    let hooks = state.life.gpu_hooks.borrow().clone();
                    if let Some(hooks) = hooks {
                        hooks.detach_lost();
                    }
                    *state.mounted.renderer_mut() = CanvasRenderer::Starting;
                    State::start_gpu(
                        task_state.clone(),
                        background,
                        budget,
                        true,
                        recovery_requirements.clone(),
                    );
                }
                state.poll_tasks()
            });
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
                let rect = state.canvas.get_bounding_client_rect();
                state.a11y.position(&rect)?;
                state.sync_keyboard_focus()?;
                state.request_frame()?;
                state.sync_dom_bridges()?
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
            State::start_gpu(
                Rc::downgrade(&view.state),
                background,
                budget,
                false,
                requirements,
            );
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

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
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

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsError::new(&format!("{error:#}")).into()
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
struct BrowserWake(async_channel::Sender<()>);

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Wake for BrowserWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
struct Listener {
    target: EventTarget,
    name: &'static str,
    callback: Closure<dyn FnMut(Event)>,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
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

    fn new_non_passive(
        target: &EventTarget,
        name: &'static str,
        callback: Closure<dyn FnMut(Event)>,
    ) -> BrowserResult<Self> {
        let options = AddEventListenerOptions::new();
        options.set_passive(false);
        target.add_event_listener_with_callback_and_add_event_listener_options(
            name,
            callback.as_ref().unchecked_ref(),
            &options,
        )?;
        Ok(Self {
            target: target.clone(),
            name,
            callback,
        })
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self
            .target
            .remove_event_listener_with_callback(self.name, self.callback.as_ref().unchecked_ref());
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn dispatch(state: &Weak<RefCell<State>>, action: impl FnOnce(&mut State) -> BrowserResult<()>) {
    let Some(state) = state.upgrade() else {
        return;
    };
    let focus = {
        let Ok(mut state) = state.try_borrow_mut() else {
            return;
        };
        if !state.life.is_open() {
            return;
        }
        match action(&mut state).and_then(|()| {
            if state.life.is_open() {
                state.sync_dom_bridges()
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

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
struct State {
    window: web_sys::Window,
    canvas: HtmlCanvasElement,
    life: Rc<WindowLife>,
    mounted: UiWindow<CanvasRenderer>,
    a11y: accessibility::Accessibility,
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
    gesture_scale: Option<f64>,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl State {
    #[cfg(feature = "gpu")]
    fn start_gpu(
        weak: Weak<RefCell<Self>>,
        background: solor::platform::WindowBackground,
        budget: Option<u64>,
        recovering: bool,
        requirements: solor_render_gpu::GpuRequirements,
    ) {
        wasm_bindgen_futures::spawn_local(async move {
            let startup = gpu::Startup::new(&requirements).await;
            dispatch(&weak, |state| {
                state.finish_gpu_startup(
                    startup,
                    background,
                    budget,
                    recovering || requirements.requires_gpu(),
                )
            });
        });
    }

    #[cfg(feature = "gpu")]
    fn finish_gpu_startup(
        &mut self,
        startup: anyhow::Result<gpu::Startup>,
        background: solor::platform::WindowBackground,
        budget: Option<u64>,
        require_gpu: bool,
    ) -> BrowserResult<()> {
        let renderer = match startup.and_then(|gpu| {
            let hooks = self
                .life
                .gpu_hooks
                .borrow()
                .clone()
                .ok_or_else(|| anyhow::anyhow!("missing WebGPU window"))?;
            gpu.attach(self.canvas.clone(), background, hooks, self.waker.clone())
        }) {
            Ok(gpu) => {
                log::info!("Web renderer: WebGPU");
                CanvasRenderer::Gpu(Box::new(gpu))
            }
            Err(error) if require_gpu => return Err(js_error(error)),
            Err(error) => {
                self.life.gpu_hooks.take();
                log::warn!("WebGPU initialization failed, using CPU: {error:#}");
                CanvasRenderer::cpu(self.canvas.clone(), background, budget)?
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
        self.dirty |= self.life.redraw_requested.take();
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
        if !self.life.schedule.accept_tick(Instant::now()) {
            return self.request_frame();
        }
        let response = self
            .mounted
            .event(WindowEvent::FrameReady(self.start.elapsed()))
            .map_err(js_error)?;
        self.dirty |= self.life.redraw_requested.take();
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
            self.a11y.position(&rect)?;
            self.position_ime(&rect)?;
            if self.a11y.should_auto_enable() {
                self.activate_accessibility()?;
            }
        }
        self.schedule_redraw()
    }

    fn sync_dom_bridges(&mut self) -> BrowserResult<Option<ime::FocusRequest>> {
        let title_update = self.life.take_a11y_title();
        let ime_focus = self.sync_ime()?;
        let a11y_focus = self.sync_accessibility(title_update)?;
        Ok(ime_focus.or(a11y_focus))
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
