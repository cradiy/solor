use anyhow::{Context as _, Result};
use std::io::{Error, ErrorKind};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::DomException;

/// Opens a validated HTTP or HTTPS URL in a new tab during user activation.
pub fn open_url(url: &str) -> Result<()> {
    let window = web_sys::window().context("opening URLs requires a browser window")?;
    // A `noopener` open returns null even on success. Open a blank tab so
    // we can detect blocking, then clear the opener before any page loads.
    let tab = window
        .open_with_url_and_target("about:blank", "_blank")
        .map_err(open_error)?
        .ok_or_else(|| {
            Error::new(
                ErrorKind::PermissionDenied,
                "the browser blocked the new tab",
            )
        })?;
    let result = tab
        .set_opener(&JsValue::NULL)
        .and_then(|()| tab.location().replace(url));
    if result.is_err() {
        let _ = tab.close();
    }
    result.map_err(|error| open_error(error).into())
}

fn open_error(value: JsValue) -> Error {
    if let Some(exception) = value.dyn_ref::<DomException>() {
        let name = exception.name();
        let kind = match name.as_str() {
            "NotAllowedError" | "SecurityError" => ErrorKind::PermissionDenied,
            _ => ErrorKind::Other,
        };
        return Error::new(kind, format!("could not open browser tab: {name}"));
    }
    Error::other("could not open browser tab")
}
