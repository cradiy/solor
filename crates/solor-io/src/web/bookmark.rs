use super::{
    directory::{invalid_data, snapshot, storage_error},
    edit::editable_file,
};
use crate::{FileBookmark, FileHandle, unsupported};
use anyhow::Result;
use std::io::ErrorKind;
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;
use web_sys::FileSystemFileHandle;

const PROVIDER: &str = "web-file-system-access";

#[wasm_bindgen(module = "/src/web/bookmark.js")]
extern "C" {
    #[wasm_bindgen(js_name = storeFileBookmark)]
    fn store(file: &FileSystemFileHandle) -> js_sys::Promise;
    #[wasm_bindgen(js_name = restoreFileBookmark)]
    fn restore(id: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = releaseFileBookmark)]
    fn release(id: &str) -> js_sys::Promise;
}

pub(super) async fn persist_file(file: FileSystemFileHandle) -> Result<FileBookmark> {
    snapshot(&file).await?;
    let id = result(store(&file))
        .await?
        .as_string()
        .ok_or_else(|| invalid_data("expected a browser bookmark identifier"))?;
    Ok(FileBookmark::new(PROVIDER, id.into_bytes()))
}

pub(super) async fn restore_file(bookmark: FileBookmark) -> Result<FileHandle> {
    let file: FileSystemFileHandle = result(restore(bookmark_id(&bookmark)?))
        .await?
        .dyn_into()
        .map_err(|_| invalid_data("expected a bookmarked browser file handle"))?;
    snapshot(&file).await?;
    Ok(editable_file(file))
}

pub(super) async fn release_file(bookmark: FileBookmark) -> Result<()> {
    result(release(bookmark_id(&bookmark)?)).await.map(drop)
}

fn bookmark_id(bookmark: &FileBookmark) -> Result<&str> {
    if bookmark.provider() != PROVIDER {
        return Err(unsupported("unsupported file bookmark provider"));
    }
    std::str::from_utf8(bookmark.data())
        .map_err(|_| invalid_data("invalid browser file bookmark").into())
}

async fn result(pending: js_sys::Promise) -> Result<JsValue> {
    JsFuture::from(pending)
        .await
        .map_err(|err| storage_error(err, ErrorKind::Other).into())
}
