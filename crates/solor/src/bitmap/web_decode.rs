use super::{ImageAsset, PixelStorage};
use anyhow::{Context, Result, anyhow, ensure};
use js_sys::{Array, Promise, Uint8Array};
use std::time::Duration;
use wasm_bindgen::{JsCast, convert::TryFromJsValue, prelude::*};
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(module = "/src/bitmap/web_decode.js")]
extern "C" {
    #[wasm_bindgen(js_name = imageWorkerAvailable)]
    fn available() -> bool;

    type DecodeRequest;

    #[wasm_bindgen(js_name = startImageDecode)]
    fn start(bytes: Uint8Array) -> DecodeRequest;

    #[wasm_bindgen(method, getter)]
    fn result(this: &DecodeRequest) -> Promise;

    #[wasm_bindgen(method)]
    fn cancel(this: &DecodeRequest);
}

struct Pending(DecodeRequest);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

thread_local! {
    static SLOT: (async_channel::Sender<()>, async_channel::Receiver<()>) = async_channel::bounded(1);
}

struct Slot(async_channel::Receiver<()>);

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = self.0.try_recv();
    }
}

pub(super) async fn decode(bytes: &[u8]) -> Result<Option<ImageAsset>> {
    if !available() {
        return Ok(None);
    }
    let (send, receive) = SLOT.with(Clone::clone);
    send.send(()).await.context("image decode queue closed")?;
    let _slot = Slot(receive);
    let request = Pending(start(Uint8Array::from(bytes)));
    let result = JsFuture::from(request.0.result())
        .await
        .map_err(|error| anyhow!("decoding image: {}", error.as_string().unwrap_or_default()))?;
    if result.is_null() {
        return Ok(None);
    }
    unpack(result).map(Some)
}

/// Decodes a remote image for the Web build tool's worker.
pub fn decode_in_worker(bytes: &[u8]) -> std::result::Result<Array, JsValue> {
    let asset = ImageAsset::from_download(bytes)
        .map_err(|error| JsValue::from_str(&format!("{error:#}")))?;
    let size = asset.dimensions();
    let frames = Array::new();
    #[cfg(any(feature = "gif", feature = "webp"))]
    let plays = if let Some(animation) = &asset.0.animation {
        frames.push(&pack_frame(&asset, animation.first_end));
        for (end, frame) in &animation.following {
            frames.push(&pack_frame(frame, *end));
        }
        animation.plays.map_or(JsValue::NULL, JsValue::from)
    } else {
        JsValue::NULL
    };
    #[cfg(not(any(feature = "gif", feature = "webp")))]
    let plays = JsValue::NULL;
    if frames.length() == 0 {
        frames.push(&pack_frame(&asset, Duration::ZERO));
    }
    Ok(Array::of4(
        &size.width.into(),
        &size.height.into(),
        &plays,
        &frames,
    ))
}

fn pack_frame(asset: &ImageAsset, end: Duration) -> Array {
    let pixels = Uint8Array::from(asset.pixels().as_flattened());
    Array::of2(&JsValue::from(end.as_nanos()), &pixels)
}

fn unpack(result: JsValue) -> Result<ImageAsset> {
    let result = result
        .dyn_into::<Array>()
        .map_err(|_| anyhow!("invalid image decode reply"))?;
    let width = u32::try_from_js_value_ref(&result.get(0)).context("missing decoded width")?;
    let height = u32::try_from_js_value_ref(&result.get(1)).context("missing decoded height")?;
    let frames = result
        .get(3)
        .dyn_into::<Array>()
        .map_err(|_| anyhow!("missing decoded frames"))?;
    let mut frames = frames
        .iter()
        .map(|frame| unpack_frame(width, height, frame));
    let (first_end, first) = frames.next().context("no decoded frames")??;
    #[cfg(any(feature = "gif", feature = "webp"))]
    {
        let following = frames.collect::<Result<Vec<_>>>()?;
        let mut first = first;
        if !following.is_empty() {
            ensure!(
                first_end > Duration::ZERO
                    && following[0].0 > first_end
                    && following.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "invalid decoded frame times"
            );
            let plays = result.get(2);
            let plays = if plays.is_null() {
                None
            } else {
                Some(u32::try_from_js_value_ref(&plays).context("invalid animation repeat count")?)
            };
            std::sync::Arc::get_mut(&mut first.0)
                .expect("newly decoded poster")
                .animation = Some(Box::new(super::animation::Animation {
                first_end,
                following,
                plays,
            }));
        }
        Ok(first)
    }
    #[cfg(not(any(feature = "gif", feature = "webp")))]
    {
        let _ = first_end;
        ensure!(frames.next().is_none(), "unexpected animated image");
        Ok(first)
    }
}

fn unpack_frame(width: u32, height: u32, frame: JsValue) -> Result<(Duration, ImageAsset)> {
    let frame = frame
        .dyn_into::<Array>()
        .map_err(|_| anyhow!("invalid decoded frame"))?;
    let ns = u128::try_from(frame.get(0)).map_err(|_| anyhow!("invalid decoded frame time"))?;
    let seconds = u64::try_from(ns / 1_000_000_000)?;
    let end = Duration::new(seconds, (ns % 1_000_000_000) as u32);
    let pixels = frame
        .get(1)
        .dyn_into::<Uint8Array>()
        .map_err(|_| anyhow!("invalid decoded pixels"))?;
    ImageAsset::check_size(width, height, pixels.length() as usize)?;
    let bytes = pixels.to_vec();
    let opaque = super::is_opaque_rgba8(&bytes);
    Ok((
        end,
        ImageAsset::with_pixels(width, height, PixelStorage::Owned(bytes), opaque),
    ))
}
