use super::{BrowserResult, Listener, State, dispatch, js_error};
use solor::{
    keyboard::{Key, KeyEvent, KeyState, NamedKey},
    layout::Origin,
    platform::{WindowEvent, WindowHandler},
    pointer::{
        Modifiers, PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta,
    },
    px,
};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{
    DomRect, Event, HtmlCanvasElement, KeyboardEvent, MouseEvent, PointerEvent, WheelEvent,
};

// Wheel events have no pointer ID. Use the same identity for all mouse samples
// from the browser's single cursor, outside the range of DOM pointer IDs.
const MOUSE: PointerId = PointerId(u64::MAX);
const SCROLL_LINE_PIXELS: f64 = 20.;

pub(super) fn listen(
    canvas: &HtmlCanvasElement,
    state: &Rc<RefCell<State>>,
) -> BrowserResult<Vec<Listener>> {
    let mut listeners = Vec::new();
    for name in [
        "pointerdown",
        "pointerup",
        "pointermove",
        "pointercancel",
        "pointerleave",
    ] {
        let state = Rc::downgrade(state);
        let callback = Closure::new(move |event: Event| {
            if let Some(event) = event.dyn_ref::<PointerEvent>() {
                dispatch(&state, |state| state.pointer(name, event));
            }
        });
        listeners.push(Listener::new(canvas.as_ref(), name, callback)?);
    }

    let weak = Rc::downgrade(state);
    let wheel = Closure::new(move |event: Event| {
        if let Some(event) = event.dyn_ref::<WheelEvent>() {
            dispatch(&weak, |state| state.wheel(event));
        }
    });
    listeners.push(Listener::new(canvas.as_ref(), "wheel", wheel)?);

    for (name, key_state) in [("keydown", KeyState::Down), ("keyup", KeyState::Up)] {
        let state = Rc::downgrade(state);
        let callback = Closure::new(move |event: Event| {
            if let Some(event) = event.dyn_ref::<KeyboardEvent>() {
                dispatch(&state, |state| state.key(key_state, event));
            }
        });
        listeners.push(Listener::new(canvas.as_ref(), name, callback)?);
    }

    let window = state.borrow().window.clone();
    for target in [canvas.as_ref(), window.as_ref()] {
        for (name, focused) in [("focus", true), ("blur", false)] {
            let state = Rc::downgrade(state);
            let callback = Closure::new(move |_: Event| {
                dispatch(&state, |state| {
                    if focused {
                        state.sync_keyboard_focus()
                    } else {
                        state.input_event(WindowEvent::KeyboardFocus(false))
                    }
                });
            });
            listeners.push(Listener::new(target, name, callback)?);
        }
    }
    Ok(listeners)
}

impl State {
    pub(super) fn sync_keyboard_focus(&mut self) -> BrowserResult<()> {
        let active = self.canvas.owner_document().is_some_and(|document| {
            document.has_focus().unwrap_or(false)
                && document.active_element().as_ref() == Some(self.canvas.as_ref())
        });
        self.input_event(WindowEvent::KeyboardFocus(active))
    }

    fn key(&mut self, state: KeyState, event: &KeyboardEvent) -> BrowserResult<()> {
        if event.is_composing() {
            return Ok(());
        }
        let value = event.key();
        let key = value
            .parse::<NamedKey>()
            .map_or_else(|_| Key::from(value.as_str()), Key::from);
        let key = KeyEvent {
            key,
            state,
            repeat: event.repeat(),
            modifiers: Modifiers {
                shift: event.shift_key(),
                control: event.ctrl_key(),
                alt: event.alt_key(),
                meta: event.meta_key(),
            },
        };
        if super::clipboard::is_shortcut(&key) && self.mounted.text_input_session().is_some() {
            return Ok(());
        }
        if self.mounted.dispatch_embedded_key(&key).map_err(js_error)? {
            event.prevent_default();
        }
        self.schedule_redraw()
    }

    fn pointer(&mut self, name: &str, event: &PointerEvent) -> BrowserResult<()> {
        let kind = match event.pointer_type().as_str() {
            "touch" => PointerKind::Touch,
            "pen" => PointerKind::Pen,
            _ => PointerKind::Mouse,
        };
        let id = match kind {
            PointerKind::Mouse => MOUSE,
            _ => PointerId(u64::from(event.pointer_id() as u32)),
        };
        let rect = self.canvas.get_bounding_client_rect();
        let sample = mouse_sample(event, &rect, id, kind);
        let button = match event.button() {
            0 => PointerButton::Primary,
            1 => PointerButton::Middle,
            2 => PointerButton::Secondary,
            n => PointerButton::Other(n as u16),
        };
        let input = match name {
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
        self.input_event(WindowEvent::Pointer(input))
    }

    fn wheel(&mut self, event: &WheelEvent) -> BrowserResult<()> {
        // Browsers use Control-modified wheel events for zoom and trackpad pinch.
        if event.ctrl_key() {
            return Ok(());
        }
        let rect = self.canvas.get_bounding_client_rect();
        let (x_unit, y_unit) = match event.delta_mode() {
            WheelEvent::DOM_DELTA_PIXEL => (1., 1.),
            WheelEvent::DOM_DELTA_LINE => (SCROLL_LINE_PIXELS, SCROLL_LINE_PIXELS),
            WheelEvent::DOM_DELTA_PAGE => (rect.width(), rect.height()),
            _ => return Ok(()),
        };
        let x = (event.delta_x() * x_unit) as f32;
        let y = (event.delta_y() * y_unit) as f32;
        if !x.is_finite() || !y.is_finite() || (x == 0. && y == 0.) {
            return Ok(());
        }
        let sample = mouse_sample(event, &rect, MOUSE, PointerKind::Mouse);
        let delta = ScrollDelta { x: px(x), y: px(y) };
        if self
            .mounted
            .dispatch_embedded_scroll(sample, delta)
            .map_err(js_error)?
        {
            event.prevent_default();
        }
        self.schedule_redraw()
    }
}

fn mouse_sample(
    event: &MouseEvent,
    rect: &DomRect,
    id: PointerId,
    kind: PointerKind,
) -> PointerSample {
    PointerSample {
        id,
        kind,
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
    }
}
