use super::selected_file;
use crate::FileHandle;
use anyhow::{Result, anyhow};
use futures::channel::oneshot;
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Event, HtmlInputElement};

type Listener = Closure<dyn FnMut(Event)>;

struct Picker {
    input: HtmlInputElement,
    listeners: Vec<(&'static str, Listener)>,
}

impl Drop for Picker {
    fn drop(&mut self) {
        for (name, listener) in &self.listeners {
            let _ = self
                .input
                .remove_event_listener_with_callback(name, listener.as_ref().unchecked_ref());
        }
        self.input.remove();
    }
}

fn picker_error(value: impl std::fmt::Debug) -> anyhow::Error {
    anyhow!("browser file picker: {value:?}")
}

/// Opens the browser file picker. Poll for the first time during user activation.
/// The `accept` argument uses the HTML file input's MIME type and extension syntax.
/// Cancelling returns an empty list. The returned files are read-only.
pub async fn pick_files(multiple: bool, accept: &str) -> Result<Vec<FileHandle>> {
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or_else(|| anyhow!("no browser document"))?;
    let input: HtmlInputElement = document
        .create_element("input")
        .map_err(picker_error)?
        .dyn_into()
        .map_err(picker_error)?;
    input.set_type("file");
    input.set_multiple(multiple);
    input.set_accept(accept);
    input.set_hidden(true);
    document
        .body()
        .ok_or_else(|| anyhow!("no document body"))?
        .append_child(&input)
        .map_err(picker_error)?;
    let mut picker = Picker {
        input: input.clone(),
        listeners: Vec::new(),
    };
    let (done, result) = oneshot::channel();
    let done = Rc::new(RefCell::new(Some(done)));
    for name in ["change", "cancel"] {
        let done = done.clone();
        let input = input.clone();
        let listener = Listener::new(move |_| {
            let Some(done) = done.borrow_mut().take() else {
                return;
            };
            let files = if name == "cancel" {
                Ok(Vec::new())
            } else {
                input
                    .files()
                    .into_iter()
                    .flat_map(|files| (0..files.length()).filter_map(move |index| files.get(index)))
                    .map(selected_file)
                    .collect()
            };
            let _ = done.send(files);
        });
        picker
            .input
            .add_event_listener_with_callback(name, listener.as_ref().unchecked_ref())
            .map_err(picker_error)?;
        picker.listeners.push((name, listener));
    }
    input.show_picker().map_err(picker_error)?;
    result.await?
}
