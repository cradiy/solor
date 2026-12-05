use super::{
    BrowserResource, bookmark,
    directory::{invalid_data, snapshot, storage_error},
    file::{metadata, snapshot_reader},
    writer::open_writer,
};
use crate::{
    FileBookmark, FileHandle, FileMetadata, FileReader, FileWriter, PlatformFile, WriteMode,
    WriteOptions,
};
use anyhow::{Context as _, Result};
use futures::future::LocalBoxFuture;
use js_sys::{Array, Promise};
use std::{ffi::OsStr, io::ErrorKind, sync::Arc};
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortSignal, FileSystemFileHandle};

#[wasm_bindgen(module = "/src/web/edit.js")]
extern "C" {
    #[wasm_bindgen(js_name = pickFileForEdit)]
    fn pick_file(filters: &Array) -> Promise;
    #[wasm_bindgen(js_name = pickSaveFile)]
    fn pick_save(suggested_name: &str) -> Promise;
    #[wasm_bindgen(js_name = openPickedWriter)]
    fn open_picked_writer(
        file: &FileSystemFileHandle,
        append: bool,
        signal: &AbortSignal,
    ) -> Promise;
}

/// Chooses an existing file and requests write access. First poll during user activation.
/// Filters specify named groups of filename extensions without leading dots.
pub async fn pick_file_for_edit(filters: &[(String, Vec<String>)]) -> Result<Option<FileHandle>> {
    let filters = filters
        .iter()
        .map(|(description, extensions)| {
            let pair = Array::new();
            pair.push(&description.into());
            let extensions: Array = extensions
                .iter()
                .map(|extension| JsValue::from(format!(".{extension}")))
                .collect();
            pair.push(&extensions);
            JsValue::from(pair)
        })
        .collect();
    picked_file(pick_file(&filters)).await
}

/// Chooses a browser save destination. First poll during user activation.
pub async fn pick_save_file(suggested_name: &str) -> Result<Option<FileHandle>> {
    picked_file(pick_save(suggested_name)).await
}

async fn picked_file(pending: Promise) -> Result<Option<FileHandle>> {
    let picked = JsFuture::from(pending).await.map_err(|err| {
        if err.is_instance_of::<js_sys::TypeError>() {
            std::io::Error::new(
                ErrorKind::InvalidInput,
                format!("browser file picker: {err:?}"),
            )
        } else {
            storage_error(err, ErrorKind::Other)
        }
    })?;
    if picked.is_null() {
        return Ok(None);
    }
    let handle: FileSystemFileHandle = picked
        .dyn_into()
        .map_err(|_| invalid_data("expected a browser file handle"))?;
    Ok(Some(editable_file(handle)))
}

pub(super) fn editable_file(handle: FileSystemFileHandle) -> FileHandle {
    FileHandle::new(Arc::new(EditableFile {
        name: handle.name(),
        handle: BrowserResource::new(handle),
    }))
}

#[derive(Debug)]
pub(super) struct EditableFile {
    name: String,
    handle: BrowserResource<FileSystemFileHandle>,
}

impl EditableFile {
    pub(super) async fn snapshot(&self) -> Result<web_sys::File> {
        snapshot(&local_handle(&self.handle)?).await
    }
}

impl PlatformFile for EditableFile {
    fn name(&self) -> &OsStr {
        self.name.as_ref()
    }

    fn can_write(&self) -> bool {
        true
    }

    fn can_write_atomically(&self) -> bool {
        true
    }

    fn persist(&self) -> LocalBoxFuture<'static, Result<FileBookmark>> {
        let handle = self.handle.clone();
        Box::pin(async move { bookmark::persist_file(local_handle(&handle)?).await })
    }

    fn metadata(&self) -> LocalBoxFuture<'static, Result<FileMetadata>> {
        let handle = self.handle.clone();
        Box::pin(async move { Ok(metadata(&snapshot(&local_handle(&handle)?).await?)) })
    }

    fn open_read(&self) -> LocalBoxFuture<'static, Result<FileReader>> {
        let handle = self.handle.clone();
        Box::pin(async move { snapshot_reader(snapshot(&local_handle(&handle)?).await?) })
    }

    fn open_write(&self, options: WriteOptions) -> LocalBoxFuture<'static, Result<FileWriter>> {
        let handle = self.handle.clone();
        Box::pin(async move {
            let handle = local_handle(&handle)?;
            open_editable_writer(&handle, options.mode).await
        })
    }
}

pub(super) async fn open_editable_writer(
    handle: &FileSystemFileHandle,
    mode: WriteMode,
) -> Result<FileWriter> {
    open_writer(|signal| open_picked_writer(handle, mode == WriteMode::Append, signal)).await
}

fn local_handle(resource: &BrowserResource<FileSystemFileHandle>) -> Result<FileSystemFileHandle> {
    resource
        .with(Clone::clone)
        .context("browser file must be accessed on its owning thread")
}
