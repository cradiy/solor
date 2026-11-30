use super::{BrowserResult, Listener, State, dispatch};
use solor::{
    keyboard::{Key, KeyEvent, KeyState},
    platform::{WindowEvent, WindowHandler},
    text::{MAX_TEXT_BYTES, TextInputEvent},
};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{ClipboardEvent, Event, HtmlCanvasElement};

const PLAIN_TEXT: &str = "text/plain";

pub(super) fn is_shortcut(event: &KeyEvent) -> bool {
    let modifiers = event.modifiers;
    event.state == KeyState::Down
        && (modifiers.control ^ modifiers.meta)
        && !modifiers.alt
        && match event.key {
            Key::Character('c' | 'C' | 'x' | 'X') => !modifiers.shift,
            Key::Character('v' | 'V') => true,
            _ => false,
        }
}

pub(super) fn listen(
    canvas: &HtmlCanvasElement,
    state: &Rc<RefCell<State>>,
    listeners: &mut Vec<Listener>,
) -> BrowserResult<()> {
    let Some(document) = canvas.owner_document() else {
        return Ok(());
    };
    for name in ["copy", "cut", "paste"] {
        let state = Rc::downgrade(state);
        let callback = Closure::new(move |event: Event| {
            if let Some(event) = event.dyn_ref::<ClipboardEvent>()
                && !event.default_prevented()
            {
                dispatch(&state, |state| state.clipboard(name, event));
            }
        });
        listeners.push(Listener::new(document.as_ref(), name, callback)?);
    }
    Ok(())
}

impl State {
    fn clipboard(&mut self, name: &str, event: &ClipboardEvent) -> BrowserResult<()> {
        if self.ime.is_composing() {
            return Ok(());
        }
        let Some(data) = event.clipboard_data() else {
            return Ok(());
        };
        let Some(surrounding) = self.mounted.surrounding_text(MAX_TEXT_BYTES) else {
            return Ok(());
        };
        let selection = surrounding.selection().range();
        if name == "paste" {
            let Ok(text) = data.get_data(PLAIN_TEXT) else {
                return Ok(());
            };
            let retained = surrounding.text().len() - selection.len();
            if !text.is_empty() && text.len() <= MAX_TEXT_BYTES - retained {
                event.prevent_default();
                self.input_event(WindowEvent::TextInput(TextInputEvent::Commit(text)))?;
            }
        } else if !selection.is_empty() {
            let selected = &surrounding.text()[selection];
            if data.set_data(PLAIN_TEXT, selected).is_ok() {
                event.prevent_default();
                if name == "cut" {
                    self.input_event(WindowEvent::TextInput(
                        TextInputEvent::Commit(String::new()),
                    ))?;
                }
            }
        }
        Ok(())
    }
}
