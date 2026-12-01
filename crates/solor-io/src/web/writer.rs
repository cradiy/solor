use super::{
    BrowserResource,
    directory::{invalid_data, storage_error},
};
use crate::{FileWriter, PlatformWriter, session::CHUNK_SIZE};
use anyhow::{Context as _, Result};
use futures::future::LocalBoxFuture;
use js_sys::Promise;
use std::io::ErrorKind;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, AbortSignal, FileSystemWritableFileStream};

pub(super) async fn open_writer(start: impl FnOnce(&AbortSignal) -> Promise) -> Result<FileWriter> {
    let cancel =
        CancelOnDrop(AbortController::new().map_err(|err| storage_error(err, ErrorKind::Other))?);
    let stream = JsFuture::from(start(&cancel.0.signal()))
        .await
        .map_err(|err| storage_error(err, ErrorKind::IsADirectory))?
        .dyn_into::<FileSystemWritableFileStream>()
        .map_err(|_| invalid_data("expected a browser writable file stream"))?;
    Ok(FileWriter::new(BrowserWriter(BrowserResource::new((
        stream, cancel,
    )))))
}

struct CancelOnDrop(AbortController);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct BrowserWriter(BrowserResource<(FileSystemWritableFileStream, CancelOnDrop)>);

impl BrowserWriter {
    fn stream(&self) -> Result<FileSystemWritableFileStream> {
        self.0
            .with(|(stream, _)| stream.clone())
            .context("browser writer must be accessed on its owning thread")
    }
}

impl PlatformWriter for BrowserWriter {
    fn write_all<'a>(&'a mut self, bytes: &'a [u8]) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let stream = self.stream()?;
            for chunk in bytes.chunks(CHUNK_SIZE) {
                let pending = stream
                    .write_with_js_u8_array(&js_sys::Uint8Array::from(chunk))
                    .map_err(|err| storage_error(err, ErrorKind::Other))?;
                complete(pending).await?;
            }
            Ok(())
        })
    }

    fn flush(&mut self) -> LocalBoxFuture<'_, Result<()>> {
        // Each write waits for the staging stream; only close publishes it.
        Box::pin(async { Ok(()) })
    }

    fn close(&mut self) -> LocalBoxFuture<'_, Result<()>> {
        Box::pin(async move { complete(self.stream()?.close()).await })
    }

    fn abort(&mut self) -> LocalBoxFuture<'_, Result<()>> {
        Box::pin(async move { complete(self.stream()?.abort()).await })
    }
}

async fn complete(pending: Promise) -> Result<()> {
    JsFuture::from(pending)
        .await
        .map(drop)
        .map_err(|err| storage_error(err, ErrorKind::Other).into())
}
