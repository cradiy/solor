use js_sys::Promise;
use std::{io, thread::LocalKey};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(module = "/src/web_worker.js")]
extern "C" {
    #[cfg(feature = "network")]
    #[wasm_bindgen(js_name = imageWorkerAvailable)]
    pub(crate) fn image_available() -> bool;

    #[cfg(feature = "svg-raster")]
    #[wasm_bindgen(js_name = svgWorkerAvailable)]
    pub(crate) fn svg_available() -> bool;

    pub(crate) type Request;

    #[cfg(feature = "network")]
    #[wasm_bindgen(js_name = startImageDecode)]
    pub(crate) fn decode(bytes: &[u8]) -> Request;

    #[cfg(feature = "svg-raster")]
    #[wasm_bindgen(js_name = startSvgRaster)]
    pub(crate) fn raster(bytes: &[u8], reuse: bool, crop: &[u64], mask: bool) -> Request;

    #[wasm_bindgen(method, getter)]
    fn result(this: &Request) -> Promise;

    #[wasm_bindgen(method)]
    fn cancel(this: &Request);
}

struct Pending(Request);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

type Queue = (async_channel::Sender<()>, async_channel::Receiver<()>);

thread_local! {
    #[cfg(feature = "network")]
    pub(crate) static IMAGES: Queue = async_channel::bounded(1);
    #[cfg(feature = "svg-raster")]
    pub(crate) static SVG: Queue = async_channel::bounded(1);
}

struct Slot(async_channel::Receiver<()>);

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = self.0.try_recv();
    }
}

// Finish or cancel a worker's current request before handing it to another view.
pub(crate) async fn run(
    queue: &'static LocalKey<Queue>,
    start: impl FnOnce() -> Request,
) -> io::Result<JsValue> {
    let (send, receive) = queue.with(Clone::clone);
    send.send(())
        .await
        .map_err(|_| io::Error::other("image worker queue closed"))?;
    let _slot = Slot(receive);
    let request = Pending(start());
    JsFuture::from(request.0.result()).await.map_err(|error| {
        io::Error::other(
            error
                .as_string()
                .unwrap_or_else(|| "image worker failed".into()),
        )
    })
}
