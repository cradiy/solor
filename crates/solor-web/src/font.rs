use crate::{BrowserResult, text::write_named_family};
use anyhow::{Result, anyhow};
use js_sys::{Function, Promise, Reflect, Uint8Array};
use solor::SharedString;
use wasm_bindgen::{JsCast, JsError, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::FontFace;

/// Loads a regular font face from bytes into the current browser document.
///
/// Await this before mounting a view that selects the family by name. The
/// document retains the face. Other controls can keep using browser fonts.
pub async fn register_web_font(family: &str, bytes: &[u8]) -> BrowserResult<()> {
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or_else(|| JsError::new("no browser document for font registration"))?;
    if family.trim().is_empty() {
        return Err(JsError::new("browser font family must not be empty").into());
    }
    let mut name = String::new();
    write_named_family(&mut name, family);
    let data = Uint8Array::from(bytes);
    let face = FontFace::new_with_js_u8_array(&name, &data)?;
    JsFuture::from(face.loaded()?).await?;
    document.fonts().add(&face)
}

fn unquote_css_family(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    }
}

/// Queries locally installed browser font families via the Local Font Access API
/// (`window.queryLocalFonts()`) and merges families registered in `document.fonts`.
///
/// Browsers that support `queryLocalFonts()` may require a user gesture and permission grant.
/// When `queryLocalFonts()` is unsupported, returns any families registered on `document.fonts`.
pub async fn query_local_font_families() -> Result<Vec<SharedString>> {
    let window = web_sys::window().ok_or_else(|| anyhow!("no browser window available"))?;
    let mut names = Vec::new();

    if let Some(document) = window.document()
        && let Ok(Some(iter)) = js_sys::try_iter(document.fonts().as_ref())
    {
        for entry in iter.flatten() {
            if let Ok(face) = entry.dyn_into::<FontFace>() {
                let family = face.family();
                let clean = unquote_css_family(&family);
                if !clean.is_empty() {
                    names.push(SharedString::from(clean));
                }
            }
        }
    }

    let query_fn = Reflect::get(window.as_ref(), &JsValue::from_str("queryLocalFonts"))
        .ok()
        .and_then(|val| val.dyn_into::<Function>().ok());
    if let Some(query_fn) = query_fn {
        let promise = query_fn
            .call0(window.as_ref())
            .map_err(|err| anyhow!("window.queryLocalFonts() failed: {err:?}"))?
            .dyn_into::<Promise>()
            .map_err(|err| anyhow!("window.queryLocalFonts() did not return a Promise: {err:?}"))?;
        let result = JsFuture::from(promise)
            .await
            .map_err(|err| anyhow!("window.queryLocalFonts() rejected: {err:?}"))?;
        if let Ok(Some(iter)) = js_sys::try_iter(&result) {
            let family_key = JsValue::from_str("family");
            for entry in iter {
                let Ok(entry) = entry else { continue };
                if let Ok(val) = Reflect::get(&entry, &family_key)
                    && let Some(family) = val.as_string()
                {
                    let clean = unquote_css_family(&family);
                    if !clean.is_empty() {
                        names.push(SharedString::from(clean));
                    }
                }
            }
        }
    }

    names.sort_unstable();
    names.dedup();
    Ok(names)
}
