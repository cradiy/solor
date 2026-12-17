use super::{BrowserResult, Listener, State, dispatch, js_error};
use solor::{
    keyboard::{Key, KeyEvent, KeyState, NamedKey, PhysicalKey},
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
    DomRect, Event, FocusEvent, HtmlCanvasElement, KeyboardEvent, MouseEvent, PointerEvent,
    WheelEvent,
};

// Wheel events have no pointer ID. Use the same identity for all mouse samples
// from the browser's single cursor, outside the range of DOM pointer IDs.
pub(super) const MOUSE: PointerId = PointerId(u64::MAX);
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

    let editor = state.borrow().ime.element.clone();
    for target in [canvas.as_ref(), editor.as_ref()] {
        for (name, key_state) in [("keydown", KeyState::Down), ("keyup", KeyState::Up)] {
            let state = Rc::downgrade(state);
            let callback = Closure::new(move |event: Event| {
                if let Some(event) = event.dyn_ref::<KeyboardEvent>() {
                    dispatch(&state, |state| state.key(key_state, event));
                }
            });
            listeners.push(Listener::new(target, name, callback)?);
        }
    }

    let window = state.borrow().window.clone();
    let suppress = state.borrow().a11y.focus_suppress_handle();
    for target in [canvas.as_ref(), editor.as_ref(), window.as_ref()] {
        for (name, focused) in [("focus", true), ("blur", false)] {
            let state = Rc::downgrade(state);
            let suppress = suppress.clone();
            let callback = Closure::new(move |event: Event| {
                if suppress.get() {
                    return;
                }
                dispatch(&state, |state| {
                    if focused {
                        state.sync_keyboard_focus()
                    } else if event
                        .dyn_ref::<FocusEvent>()
                        .and_then(FocusEvent::related_target)
                        .is_some_and(|target| state.owns_focus_target(&target))
                    {
                        Ok(())
                    } else {
                        state.set_keyboard_focus(false)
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
                && document
                    .active_element()
                    .is_some_and(|element| self.owns_focus_target(element.as_ref()))
        });
        self.set_keyboard_focus(active)
    }

    pub(super) fn set_keyboard_focus(&mut self, active: bool) -> BrowserResult<()> {
        if self.keyboard_focused == active {
            return Ok(());
        }
        self.keyboard_focused = active;
        self.input_event(WindowEvent::KeyboardFocus(active))
    }

    pub(super) fn owns_focus_target(&self, target: &web_sys::EventTarget) -> bool {
        target == self.canvas.as_ref()
            || target == self.ime.element.as_ref()
            || self.a11y.contains_target(target)
    }

    pub(super) fn key(&mut self, state: KeyState, event: &KeyboardEvent) -> BrowserResult<()> {
        if event.is_composing() || self.ime.is_composing() {
            return Ok(());
        }
        let value = event.key();
        let key = value
            .parse::<NamedKey>()
            .map_or_else(|_| Key::from(value.as_str()), Key::from);
        let key = KeyEvent {
            key,
            physical_key: event.code().parse().unwrap_or(PhysicalKey::Unidentified),
            state,
            repeat: event.repeat(),
            modifiers: Modifiers {
                shift: event.shift_key(),
                control: event.ctrl_key(),
                alt: event.alt_key(),
                meta: event.meta_key(),
            },
        };
        if (super::clipboard::is_shortcut(&key) && self.mounted.text_input_session().is_some())
            || (super::clipboard::is_copy_shortcut(&key)
                && self
                    .mounted
                    .readonly_text_selection_session()
                    .and_then(|session| self.mounted.readonly_text_selected_text(session))
                    .is_some())
        {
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
        self.input_event(WindowEvent::Pointer(input))?;
        if kind == PointerKind::Mouse {
            self.cursor.inside = !matches!(input, PointerInput::Cancel(_) | PointerInput::Leave(_))
                && mouse_inside_canvas(event, &rect);
            self.sync_cursor()?;
        }
        if name == "pointerdown" && button == PointerButton::Primary && event.is_trusted() {
            self.set_keyboard_focus(true)?;
            if self.mounted.text_input_session().is_some() {
                // Keep the browser from moving focus back to the canvas after
                // the input proxy has taken focus during this pointer gesture.
                event.prevent_default();
            }
        }
        Ok(())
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
        self.cursor.inside = mouse_inside_canvas(event, &rect);
        self.sync_cursor()?;
        self.schedule_redraw()
    }
}

fn mouse_inside_canvas(event: &MouseEvent, rect: &DomRect) -> bool {
    (rect.left()..rect.right()).contains(&f64::from(event.client_x()))
        && (rect.top()..rect.bottom()).contains(&f64::from(event.client_y()))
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

pub(super) fn is_apple_browser(window: &web_sys::Window) -> bool {
    let navigator = window.navigator();
    #[allow(deprecated)]
    let platform = navigator.platform().unwrap_or_default();
    let host = if platform.is_empty() {
        navigator.user_agent().unwrap_or_default()
    } else {
        platform
    };
    ["Mac", "iPhone", "iPad", "iPod"]
        .iter()
        .any(|name| host.contains(name))
}
