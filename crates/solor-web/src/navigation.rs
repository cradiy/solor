use super::Listener;
use solor::platform::WindowSubscription;
use std::io;
use wasm_bindgen::{JsValue, closure::Closure};
use web_sys::{Event, Window};

const ROUTE_PREFIX: &str = "#/";

pub(super) fn current(window: &Window) -> io::Result<Option<String>> {
    let hash = window.location().hash().map_err(navigation_error)?;
    Ok(hash
        .strip_prefix(ROUTE_PREFIX)
        .and_then(|value| js_sys::decode_uri_component(value).ok())
        .map(String::from))
}

pub(super) fn push(window: &Window, route: &str) -> io::Result<()> {
    if current(window)?.as_deref() == Some(route) {
        return Ok(());
    }
    let mut url = window.location().href().map_err(navigation_error)?;
    if let Some(fragment) = url.find('#') {
        url.truncate(fragment);
    }
    url.push_str(ROUTE_PREFIX);
    url.push_str(&String::from(js_sys::encode_uri_component(route)));
    window
        .history()
        .and_then(|history| history.push_state_with_url(&JsValue::NULL, "", Some(&url)))
        .map_err(navigation_error)
}

pub(super) fn observe(
    window: &Window,
    mut changed: Box<dyn FnMut()>,
) -> io::Result<WindowSubscription> {
    let callback = Closure::new(move |_: Event| changed());
    let listener =
        Listener::new(window.as_ref(), "hashchange", callback).map_err(navigation_error)?;
    Ok(WindowSubscription::new(move || drop(listener)))
}

fn navigation_error(error: JsValue) -> io::Error {
    io::Error::other(format!("browser navigation: {error:?}"))
}
