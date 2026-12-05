use anyhow::{Result, anyhow};
use js_sys::{Array, Function, Promise, Reflect};
use solor_io::{FileHandle, web::file_snapshot};
use std::io::{Error, ErrorKind};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{DomException, ShareData};

/// Hands off text and files through the browser's native share sheet.
pub async fn share(
    title: Option<String>,
    text: Option<String>,
    files: Vec<FileHandle>,
) -> Result<()> {
    let text = text.filter(|text| !text.is_empty());
    if text.is_none() && files.is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "a share requires text or files").into());
    }
    let navigator = web_sys::window()
        .map(|window| window.navigator())
        .ok_or_else(unavailable)?;
    let share = method(&navigator, "share")?.ok_or_else(unavailable)?;
    let data = ShareData::new();
    if let Some(title) = title {
        data.set_title(&title);
    }
    if let Some(text) = text {
        data.set_text(&text);
    }
    if !files.is_empty() {
        let can_share = method(&navigator, "canShare")?.ok_or_else(unavailable)?;
        let items = Array::new();
        for file in files {
            let item = file_snapshot(&file).await?;
            items.push(item.as_ref());
        }
        data.set_files(&items);
        if can_share
            .call1(&navigator, &data)
            .map_err(share_error)?
            .as_bool()
            != Some(true)
        {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "the browser cannot share these files",
            )
            .into());
        }
    }

    let pending = share
        .call1(&navigator, &data)
        .map_err(share_error)?
        .dyn_into::<Promise>()
        .map_err(|_| anyhow!("browser share did not return a promise"))?;
    JsFuture::from(pending).await.map_err(share_error)?;
    Ok(())
}

fn method(target: &JsValue, name: &str) -> Result<Option<Function>> {
    Ok(Reflect::get(target, &JsValue::from_str(name))
        .map_err(share_error)?
        .dyn_into()
        .ok())
}

fn unavailable() -> Error {
    Error::new(
        ErrorKind::Unsupported,
        "native sharing is unavailable in this browser",
    )
}

fn share_error(error: JsValue) -> Error {
    if let Some(exception) = error.dyn_ref::<DomException>() {
        let kind = match exception.name().as_str() {
            "AbortError" => ErrorKind::Interrupted,
            "NotAllowedError" => ErrorKind::PermissionDenied,
            _ => ErrorKind::Other,
        };
        return Error::new(kind, exception.message());
    }
    Error::other(format!("browser share: {error:?}"))
}
