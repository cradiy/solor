use anyhow::{Context as _, Result, anyhow, ensure};
use futures::{
    channel::oneshot,
    future::{Either, select},
};
use js_sys::{Reflect, Uint8Array};
use std::{cell::Cell, io, pin::pin, rc::Rc, time::Duration};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AbortController, ReadableStreamDefaultReader, RequestCredentials, RequestInit, Response,
};

/// Reads a browser HTTP response, enforcing a byte limit while receiving its body.
/// Dropping the future, hitting the byte limit, or timing out aborts the request.
/// The browser applies its usual origin policy. Requests omit credentials.
pub async fn fetch_bytes(url: &str, max_bytes: usize, timeout: Duration) -> Result<Vec<u8>> {
    let window = web_sys::window().context("HTTP fetch requires a browser window")?;
    let controller = AbortController::new().map_err(fetch_error)?;
    let options = RequestInit::new();
    options.set_signal(Some(&controller.signal()));
    options.set_credentials(RequestCredentials::Omit);
    let controller = Rc::new(Cell::new(Some(controller)));
    let _abort = AbortOnDrop(controller.clone());
    let response = JsFuture::from(window.fetch_with_str_and_init(url, &options));
    let (complete, pending) = oneshot::channel();
    // Stream chunks on the browser executor. Only the final result needs to
    // wake the application, whose foreground tasks may run once per frame.
    spawn_local(async move {
        let result = read_with_timeout(response, max_bytes, timeout).await;
        if let Some(controller) = controller.take()
            && result.is_err()
        {
            controller.abort();
        }
        let _ = complete.send(result);
    });
    pending
        .await
        .context("browser HTTP read did not complete")?
}

async fn read_with_timeout(
    response: JsFuture,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Vec<u8>> {
    match select(
        pin!(read_response(response, max_bytes)),
        pin!(crate::sleep(timeout)),
    )
    .await
    {
        Either::Left((result, _)) => result,
        Either::Right((timer, _)) => {
            timer?;
            Err(io::Error::new(io::ErrorKind::TimedOut, "browser HTTP request timed out").into())
        }
    }
}

struct AbortOnDrop(Rc<Cell<Option<AbortController>>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(controller) = self.0.take() {
            controller.abort();
        }
    }
}

async fn read_response(response: JsFuture, max_bytes: usize) -> Result<Vec<u8>> {
    let response = response
        .await
        .map_err(fetch_error)?
        .dyn_into::<Response>()
        .map_err(fetch_error)?;
    ensure!(response.ok(), "HTTP status {}", response.status());
    let content_length = response
        .headers()
        .get("content-length")
        .map_err(fetch_error)?
        .and_then(|length| length.parse::<u64>().ok());
    ensure!(
        content_length.is_none_or(|length| length <= max_bytes as u64),
        "HTTP response exceeds {max_bytes} bytes"
    );
    let Some(body) = response.body() else {
        return Ok(Vec::new());
    };
    let reader = ReadableStreamDefaultReader::new(&body).map_err(fetch_error)?;
    let done_key = JsValue::from_str("done");
    let value_key = JsValue::from_str("value");
    let mut bytes = Vec::new();
    loop {
        let part = JsFuture::from(reader.read()).await.map_err(fetch_error)?;
        let done = Reflect::get(&part, &done_key)
            .map_err(fetch_error)?
            .as_bool()
            .context("browser response stream did not report completion state")?;
        if done {
            return Ok(bytes);
        }
        let chunk = Reflect::get(&part, &value_key)
            .map_err(fetch_error)?
            .dyn_into::<Uint8Array>()
            .map_err(fetch_error)?;
        let len = chunk.length() as usize;
        let start = bytes.len();
        ensure!(
            len <= max_bytes - start,
            "HTTP response exceeds {max_bytes} bytes"
        );
        if start + len > bytes.capacity() {
            let capacity = bytes
                .capacity()
                .saturating_mul(2)
                .max(start + len)
                .min(max_bytes);
            bytes.try_reserve_exact(capacity - start)?;
        }
        bytes.resize(start + len, 0);
        chunk.copy_to(&mut bytes[start..]);
    }
}

fn fetch_error(error: JsValue) -> anyhow::Error {
    anyhow!("browser HTTP read: {error:?}")
}
