use super::{BrowserResult, Listener, State, dispatch};
use anyhow::{Context as _, Result, ensure};
use js_sys::JsString;
use solor::{
    clipboard::{ClipboardRead, ClipboardWrite, PlatformClipboard},
    keyboard::{Key, KeyEvent, KeyState},
    platform::{WindowEvent, WindowHandler},
    text::{TextInputEvent, TextInputMode},
};
use std::{cell::RefCell, io, rc::Rc};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Clipboard, ClipboardEvent, DomException, Event, HtmlCanvasElement, Window};

const PLAIN_TEXT: &str = "text/plain";

pub(super) struct BrowserClipboard(pub Window);

impl BrowserClipboard {
    fn clipboard(&self) -> Result<Clipboard> {
        let clipboard = self.0.navigator().clipboard();
        if clipboard.is_undefined() || clipboard.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "browser clipboard is unavailable; use a secure context with clipboard support",
            )
            .into());
        }
        Ok(clipboard)
    }
}

impl PlatformClipboard for BrowserClipboard {
    fn write_text_async(&self, text: String) -> Result<ClipboardWrite> {
        let pending = JsFuture::from(self.clipboard()?.write_text(&text));
        Ok(Box::pin(async move {
            pending
                .await
                .map_err(|error| clipboard_error("write", error))?;
            Ok(())
        }))
    }

    fn read_text(&self, max_bytes: Option<usize>) -> Result<ClipboardRead> {
        let pending = JsFuture::from(self.clipboard()?.read_text());
        Ok(Box::pin(async move {
            let value = pending
                .await
                .map_err(|error| clipboard_error("read", error))?;
            let text = value
                .dyn_into::<JsString>()
                .ok()
                .context("browser clipboard returned non-text data")?;
            // UTF-8 is at least as large as the UTF-16 code-unit count. Avoid
            // copying a browser string already known to exceed the limit.
            if let Some(limit) = max_bytes {
                ensure!(
                    text.length() as usize <= limit,
                    "clipboard text exceeds {limit} bytes"
                );
            }
            let text = String::from(text);
            if let Some(limit) = max_bytes {
                ensure!(text.len() <= limit, "clipboard text exceeds {limit} bytes");
            }
            Ok((!text.is_empty()).then_some(text))
        }))
    }
}

fn clipboard_error(operation: &str, value: JsValue) -> io::Error {
    if let Some(error) = value.dyn_ref::<DomException>() {
        let name = error.name();
        let kind = if matches!(name.as_str(), "NotAllowedError" | "SecurityError") {
            io::ErrorKind::PermissionDenied
        } else {
            io::ErrorKind::Other
        };
        return io::Error::new(
            kind,
            format!("browser clipboard {operation}: {name}: {}", error.message()),
        );
    }
    io::Error::other(format!("browser clipboard {operation}: {value:?}"))
}

pub(super) fn is_shortcut(event: &KeyEvent) -> bool {
    let modifiers = event.modifiers;
    event.state == KeyState::Down
        && modifiers.is_secondary_shortcut()
        && match event.key {
            Key::Character('c' | 'C' | 'x' | 'X') => !modifiers.shift,
            Key::Character('v' | 'V') => true,
            _ => false,
        }
}

pub(super) fn is_copy_shortcut(event: &KeyEvent) -> bool {
    let modifiers = event.modifiers;
    event.state == KeyState::Down
        && modifiers.is_secondary_shortcut()
        && !modifiers.shift
        && matches!(event.key, Key::Character('c' | 'C'))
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
        if !self.keyboard_focused {
            return Ok(());
        }
        if let Some(session) = self.mounted.text_input_session() {
            if name == "paste" {
                let Ok(text) = data.get_data(PLAIN_TEXT) else {
                    return Ok(());
                };
                if !text.is_empty() {
                    event.prevent_default();
                    self.input_event(WindowEvent::TextInput(TextInputEvent::Commit(text)))?;
                }
            } else if self.mounted.text_input_mode() != TextInputMode::Password
                && let Some(input) = self
                    .mounted
                    .text_input_state(session)
                    .map_err(super::js_error)?
                && !input.is_masked()
                && !input.selected_text().is_empty()
                && data.set_data(PLAIN_TEXT, input.selected_text()).is_ok()
            {
                event.prevent_default();
                if name == "cut" {
                    self.input_event(WindowEvent::TextInput(
                        TextInputEvent::Commit(String::new()),
                    ))?;
                }
            }
        } else if name == "copy"
            && let Some(session) = self.mounted.readonly_text_selection_session()
            && let Some(selected) = self.mounted.readonly_text_selected_text(session)
            && data.set_data(PLAIN_TEXT, &selected).is_ok()
        {
            event.prevent_default();
        }
        Ok(())
    }
}
