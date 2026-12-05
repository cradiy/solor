use crate::Listener;
use anyhow::{Context, Result};
use solor::platform::{AppLifecycle, WindowSubscription};
use wasm_bindgen::closure::Closure;
use web_sys::{Document, Event};

/// Reads whether the browser document is visible.
pub fn app_lifecycle() -> Result<AppLifecycle> {
    Ok(current(&document()?))
}

/// Observes subsequent changes to the browser document's visibility.
/// Dropping the subscription detaches the listener.
pub fn observe_app_lifecycle(
    mut listener: impl FnMut(AppLifecycle) + 'static,
) -> Result<WindowSubscription> {
    let document = document()?;
    let observed = document.clone();
    let mut last = current(&observed);
    let callback = Closure::new(move |_: Event| {
        let next = current(&observed);
        if next != last {
            last = next;
            listener(next);
        }
    });
    let listener = Listener::new(document.as_ref(), "visibilitychange", callback)
        .map_err(|error| anyhow::anyhow!("observe browser document visibility: {error:?}"))?;
    Ok(WindowSubscription::new(move || drop(listener)))
}

fn document() -> Result<Document> {
    web_sys::window()
        .and_then(|window| window.document())
        .context("application lifecycle requires a browser document")
}

fn current(document: &Document) -> AppLifecycle {
    if document.hidden() {
        AppLifecycle::Background
    } else {
        AppLifecycle::Foreground
    }
}
