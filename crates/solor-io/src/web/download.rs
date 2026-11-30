use super::resource::ObjectUrl;
use anyhow::{Context as _, Result, anyhow};
use js_sys::{Array, Uint8Array};
use std::time::Duration;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Blob, HtmlAnchorElement};

/// Requests a download with a suggested file name during user activation.
/// The browser controls the destination and may block or cancel the download.
pub fn download_file(suggested_name: &str, contents: &[u8]) -> Result<()> {
    let document = web_sys::window()
        .and_then(|window| window.document())
        .context("file downloads require a browser document")?;
    let body = document
        .body()
        .context("the browser document has no body")?;
    let anchor = document
        .create_element("a")
        .map_err(download_error)?
        .dyn_into::<HtmlAnchorElement>()
        .map_err(|_| anyhow!("could not create a browser download link"))?;
    let parts = Array::of1(&Uint8Array::from(contents));
    let blob = Blob::new_with_u8_array_sequence(&parts).map_err(download_error)?;
    let url = ObjectUrl::new(&blob).map_err(download_error)?;
    anchor.set_href(url.as_str());
    anchor.set_download(suggested_name);
    anchor.set_hidden(true);
    body.append_child(&anchor).map_err(download_error)?;
    anchor.click();
    anchor.remove();
    // Let the browser begin reading the blob before revoking its URL.
    spawn_local(async move {
        let _ = crate::sleep(Duration::from_secs(1)).await;
        drop(url);
    });
    Ok(())
}

fn download_error(error: JsValue) -> anyhow::Error {
    anyhow!("browser file download: {error:?}")
}
