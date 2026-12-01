use anyhow::{Result, anyhow};
use js_sys::{Function, Promise};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(raw_module = "./__wasm_split.js")]
extern "C" {
    #[wasm_bindgen(js_name = preparePage)]
    fn prepare_page_module(name: &str) -> Promise;
}

/// Loads a page module from the Solor bundle, sharing concurrent requests.
pub async fn prepare_page(name: &str) -> Result<impl FnOnce() -> Result<()> + '_> {
    let entry = JsFuture::from(prepare_page_module(name))
        .await
        .and_then(|entry| entry.dyn_into::<Function>())
        .map_err(|error| anyhow!("loading Web page {name}: {}", error_detail(error)))?;
    Ok(move || {
        entry
            .call0(&JsValue::UNDEFINED)
            .map(|_| ())
            .map_err(|error| anyhow!("opening Web page {name}: {}", error_detail(error)))
    })
}

fn error_detail(error: JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
}
