//! Hosts Solor views in a browser's canvas using CPU rendering.

#![cfg(all(target_arch = "wasm32", target_os = "unknown"))]

mod clipboard;
mod cursor;
mod drop_files;
mod font;
mod ime;
mod input;
mod logging;
mod open_url;
mod text;

pub use font::register_web_font;
pub use logging::init_web_logging;
pub use open_url::open_url;

use solor::{
    Instant, Render, Ui,
    layout::{Origin, Size},
    platform::{WindowBackground, WindowEvent, WindowHandler, WindowOptions},
    px,
    raster::{Clip, RasterFrame, RasterScale},
};
use solor_render_cpu::CpuWindow;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Arc,
    task::{Wake, Waker},
};
use wasm_bindgen::{Clamped, JsCast, JsError, JsValue, closure::Closure};
use web_sys::{
    CanvasRenderingContext2d, Event, EventTarget, HtmlCanvasElement, ImageData, ResizeObserver,
};

type BrowserResult<T> = Result<T, JsValue>;

thread_local! {
    static PAGE_VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

/// Mounts and retains the application's view on the canvas provided by `cargo solor run`.
/// Call this from the application's entry point.
pub fn run_web(ui: Ui, root: impl Render) -> BrowserResult<()> {
    mount_page(None, WindowBackground::Opaque, ui, || root)
}

/// Mounts the page view with the application's title and background.
pub fn run_web_with_options<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce() -> R,
) -> BrowserResult<()> {
    mount_page(Some(options.title), options.background, ui, root)
}

fn mount_page<R: Render>(
    title: Option<&str>,
    background: WindowBackground,
    ui: Ui,
    root: impl FnOnce() -> R,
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
        let mounted = WebView::mount_with_background(canvas, ui, root(), background)?;
        if let Some(title) = title {
            document.set_title(title);
        }
        *view = Some(mounted);
        Ok(())
    })
}

/// A mounted view and its browser event loop. Dropping it detaches the view.
pub struct WebView {
    state: Rc<RefCell<State>>,
    wake: async_channel::Sender<()>,
    observer: ResizeObserver,
    _resize_callback: Closure<dyn FnMut()>,
    listeners: Vec<Listener>,
    added_tab_index: bool,
}

impl WebView {
    /// Mounts `root` in an existing canvas. Set the canvas size through CSS.
    /// Retain the returned value for as long as the view should receive events.
    pub fn mount(canvas: HtmlCanvasElement, ui: Ui, root: impl Render) -> BrowserResult<Self> {
        Self::mount_with_background(canvas, ui, root, WindowBackground::Opaque)
    }

    fn mount_with_background(
        canvas: HtmlCanvasElement,
        mut ui: Ui,
        root: impl Render,
        background: WindowBackground,
    ) -> BrowserResult<Self> {
        logging::install_default_logger();
        let window = canvas
            .owner_document()
            .and_then(|document| document.default_view())
            .ok_or_else(|| JsError::new("canvas has no browser window"))?;
        let context = canvas
            .get_context("2d")?
            .and_then(|value| value.dyn_into().ok())
            .ok_or_else(|| JsError::new("canvas 2D context unavailable"))?;
        ui.use_missing_glyph_placeholders();
        ui.set_default_platform_text(Rc::new(text::BrowserText::new(&canvas)?));
        ui.set_clipboard(Rc::new(clipboard::BrowserClipboard(window.clone())));
        let mounted = CpuWindow::mount_with_background(ui, root, background).map_err(js_error)?;
        let ime = ime::Ime::new(&canvas)?;
        let (wake, wakes) = async_channel::bounded(1);
        let waker = Waker::from(Arc::new(BrowserWake(wake.clone())));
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
                context,
                transparent_pixels: (background == WindowBackground::Transparent).then(Vec::new),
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
                stopped: false,
                file_drag: None,
                file_drop_hover: None,
            })
        });

        let mut listeners = input::listen(&canvas, &state)?;
        ime::listen(&state, &mut listeners)?;
        clipboard::listen(&canvas, &state, &mut listeners)?;
        drop_files::listen(&canvas, &state, &mut listeners)?;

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
            wake,
            observer,
            _resize_callback: resize_callback,
            listeners,
            added_tab_index: false,
        };
        if !canvas.has_attribute("tabindex") {
            canvas.set_tab_index(0);
            view.added_tab_index = true;
        }
        let focus = {
            let mut state = view.state.borrow_mut();
            state.sync_keyboard_focus()?;
            state.request_frame()?;
            state.sync_ime()
        };
        if let Some(focus) = focus {
            focus.apply();
        }
        let state = Rc::downgrade(&view.state);
        wasm_bindgen_futures::spawn_local(async move {
            while wakes.recv().await.is_ok() {
                dispatch(&state, State::request_frame);
            }
        });
        Ok(view)
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.wake.close();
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
        if state.stopped {
            return;
        }
        if let Err(error) = action(&mut state) {
            state.stop();
            web_sys::console::error_1(&error);
            return;
        }
        state.sync_ime()
    };
    if let Some(focus) = focus {
        focus.apply();
    }
}

struct State {
    window: web_sys::Window,
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    transparent_pixels: Option<Vec<u8>>,
    mounted: CpuWindow,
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
    stopped: bool,
    file_drag: Option<Origin>,
    file_drop_hover: Option<solor::NodeId>,
}

impl State {
    fn redraw(&mut self) -> BrowserResult<()> {
        self.dirty = true;
        self.request_frame()
    }

    fn request_frame(&mut self) -> BrowserResult<()> {
        if self.frame.is_none() {
            self.frame = Some(
                self.window
                    .request_animation_frame(self.frame_callback.as_ref().unchecked_ref())?,
            );
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.stopped = true;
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

    fn on_frame(&mut self) -> BrowserResult<()> {
        self.frame = None;
        self.mounted.poll_tasks(&self.waker).map_err(js_error)?;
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
        let frame = self
            .mounted
            .frame(size, RasterScale(self.window.device_pixel_ratio()))
            .map_err(js_error)?;
        if self.canvas.width() != frame.size.width {
            self.canvas.set_width(frame.size.width);
        }
        if self.canvas.height() != frame.size.height {
            self.canvas.set_height(frame.size.height);
        }
        if let Some(area) = frame.damage.bounds() {
            if let Some(pixels) = &mut self.transparent_pixels {
                let image = transparent_image_data(pixels, &frame, area)?;
                self.context
                    .put_image_data(&image, area.left as f64, area.top as f64)?;
            } else {
                let image = ImageData::new_with_u8_clamped_array_and_sh(
                    Clamped(frame.rgba),
                    frame.size.width,
                    frame.size.height,
                )?;
                self.context
                    .put_image_data_with_dirty_x_and_dirty_y_and_dirty_width_and_dirty_height(
                        &image,
                        0.,
                        0.,
                        area.left as f64,
                        area.top as f64,
                        (area.right - area.left) as f64,
                        (area.bottom - area.top) as f64,
                    )?;
            }
        }
        let request_callback = frame.request_callback;
        self.mounted.frame_submitted().map_err(js_error)?;
        self.sync_cursor()?;
        self.update_file_drop_hover()?;
        if request_callback {
            self.request_frame()?;
        }
        Ok(())
    }

    fn input_event(&mut self, event: WindowEvent) -> BrowserResult<()> {
        self.dirty |= self.mounted.event(event).map_err(js_error)?.redraw;
        self.schedule_redraw()
    }
}

fn transparent_image_data(
    pixels: &mut Vec<u8>,
    frame: &RasterFrame<'_>,
    area: Clip,
) -> BrowserResult<ImageData> {
    let width = area.right.abs_diff(area.left) as u32;
    let height = area.bottom.abs_diff(area.top) as u32;
    let stride = frame.size.width as usize * 4;
    let row_bytes = width as usize * 4;
    pixels.clear();
    pixels.reserve(row_bytes * height as usize);
    for row in area.top as usize..area.bottom as usize {
        let offset = row * stride + area.left as usize * 4;
        pixels.extend_from_slice(&frame.rgba[offset..offset + row_bytes]);
    }
    // Solor raster frames use premultiplied alpha. ImageData takes straight alpha.
    for [red, green, blue, alpha] in pixels.as_chunks_mut::<4>().0 {
        if (1..u8::MAX).contains(alpha) {
            let alpha = u16::from(*alpha);
            for channel in [red, green, blue] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    ImageData::new_with_u8_clamped_array_and_sh(Clamped(pixels), width, height)
}
