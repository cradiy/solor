use crate::{BrowserResult, text::write_named_family};
use js_sys::Uint8Array;
use wasm_bindgen::JsError;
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
