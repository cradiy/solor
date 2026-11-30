//! Hosts Solor views in a browser's canvas using CPU rendering.

#![cfg(all(target_arch = "wasm32", target_os = "unknown"))]

use solor::{
    Render, Ui,
    layout::{Origin, Size},
    platform::{WindowEvent, WindowHandler},
    pointer::{Modifiers, PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    raster::RasterScale,
};
use solor_render_cpu::CpuWindow;
use std::{
    cell::{OnceCell, RefCell},
    rc::{Rc, Weak},
    sync::Arc,
    task::{Wake, Waker},
};
use wasm_bindgen::{Clamped, JsCast, JsError, JsValue, closure::Closure};
use web_sys::{
    CanvasRenderingContext2d, Event, EventTarget, HtmlCanvasElement, ImageData, PointerEvent,
    ResizeObserver,
};
use web_time::Instant;

type BrowserResult<T> = Result<T, JsValue>;

thread_local! {
    static PAGE_VIEW: OnceCell<WebView> = const { OnceCell::new() };
}

/// Mounts and retains the application's view on the canvas provided by `cargo solor run`.
/// Call this from the application's `#[wasm_bindgen(start)]` entry point.
pub fn run_web(ui: Ui, root: impl Render) -> BrowserResult<()> {
    PAGE_VIEW.with(|view| {
        if view.get().is_some() {
            return Err(JsError::new("a Solor page view is already mounted").into());
        }
        let canvas = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.get_element_by_id("solor-canvas"))
            .and_then(|element| element.dyn_into::<HtmlCanvasElement>().ok())
            .ok_or_else(|| JsError::new("the page requires a canvas with id solor-canvas"))?;
        view.set(WebView::mount(canvas, ui, root)?)
            .map_err(|_| JsError::new("a Solor page view is already mounted").into())
    })
}

/// A mounted view and its browser event loop. Dropping it detaches the view.
pub struct WebView {
    state: Rc<RefCell<State>>,
    wake: async_channel::Sender<()>,
    observer: ResizeObserver,
    _resize_callback: Closure<dyn FnMut()>,
    _listeners: Vec<Listener>,
}

impl WebView {
    /// Mounts `root` in an existing canvas. Set the canvas size through CSS.
    /// Retain the returned value for as long as the view should receive events.
    pub fn mount(canvas: HtmlCanvasElement, ui: Ui, root: impl Render) -> BrowserResult<Self> {
        let window = canvas
            .owner_document()
            .and_then(|document| document.default_view())
            .ok_or_else(|| JsError::new("canvas has no browser window"))?;
        let context = canvas
            .get_context("2d")?
            .and_then(|value| value.dyn_into().ok())
            .ok_or_else(|| JsError::new("canvas 2D context unavailable"))?;
        let mounted = CpuWindow::mount(ui, root).map_err(js_error)?;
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
                mounted,
                waker,
                frame_callback,
                timer_callback,
                frame: None,
                timer: None,
                start: Instant::now(),
                dirty: true,
                stopped: false,
            })
        });

        let mut listeners = Vec::new();
        for name in [
            "pointerdown",
            "pointerup",
            "pointermove",
            "pointercancel",
            "pointerleave",
        ] {
            let state = Rc::downgrade(&state);
            let callback = Closure::new(move |event: Event| {
                if let Some(event) = event.dyn_ref::<PointerEvent>() {
                    dispatch(&state, |state| state.pointer(event));
                }
            });
            listeners.push(Listener::new(canvas.as_ref(), name, callback)?);
        }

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
        let view = Self {
            state,
            wake,
            observer,
            _resize_callback: resize_callback,
            _listeners: listeners,
        };
        view.state.borrow_mut().request_frame()?;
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
        self.state.borrow_mut().stop();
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
    if let Some(state) = state.upgrade() {
        let mut state = state.borrow_mut();
        if !state.stopped
            && let Err(error) = action(&mut state)
        {
            state.stop();
            web_sys::console::error_1(&error);
        }
    }
}

struct State {
    window: web_sys::Window,
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    mounted: CpuWindow,
    waker: Waker,
    frame_callback: Closure<dyn FnMut()>,
    timer_callback: Closure<dyn FnMut()>,
    frame: Option<i32>,
    timer: Option<(Instant, i32)>,
    start: Instant,
    dirty: bool,
    stopped: bool,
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
        let request_callback = frame.request_callback;
        self.mounted.frame_submitted().map_err(js_error)?;
        if request_callback {
            self.request_frame()?;
        }
        Ok(())
    }

    fn pointer(&mut self, event: &PointerEvent) -> BrowserResult<()> {
        let id = PointerId(event.pointer_id() as u64);
        let rect = self.canvas.get_bounding_client_rect();
        let sample = PointerSample {
            id,
            kind: match event.pointer_type().as_str() {
                "touch" => PointerKind::Touch,
                "pen" => PointerKind::Pen,
                _ => PointerKind::Mouse,
            },
            position: Origin {
                x: px((f64::from(event.client_x()) - rect.left()) as f32),
                y: px((f64::from(event.client_y()) - rect.top()) as f32),
            },
            modifiers: Modifiers {
                shift: event.shift_key(),
                control: event.ctrl_key(),
                alt: event.alt_key(),
                meta: event.meta_key(),
            },
        };
        let button = match event.button() {
            0 => PointerButton::Primary,
            1 => PointerButton::Middle,
            2 => PointerButton::Secondary,
            n => PointerButton::Other(n as u16),
        };
        let input = match event.type_().as_str() {
            "pointerdown" => {
                let _ = self.canvas.set_pointer_capture(event.pointer_id());
                PointerInput::Down(sample, button)
            }
            "pointerup" => PointerInput::Up(sample, button),
            "pointermove" => PointerInput::Move(sample),
            "pointercancel" => PointerInput::Cancel(id),
            "pointerleave" => PointerInput::Leave(id),
            _ => return Ok(()),
        };
        self.dirty |= self
            .mounted
            .event(WindowEvent::Pointer(input))
            .map_err(js_error)?
            .redraw;
        self.schedule_redraw()
    }
}
