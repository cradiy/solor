use anyhow::{Result, anyhow, ensure};
use js_sys::Array;
use solor::ImageAsset;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, BlobPropertyBag, CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement, Url,
};

struct ObjectUrlGuard(String);

impl Drop for ObjectUrlGuard {
    fn drop(&mut self) {
        let _ = Url::revoke_object_url(&self.0);
    }
}

/// Renders an SVG document using the browser's native SVG engine (supporting `<text>`,
/// local/web fonts, and browser SVG features) directly into a Solor [`ImageAsset`] without
/// PNG encoding.
pub async fn rasterize_svg(svg: &str, width: u32, height: u32) -> Result<ImageAsset> {
    ensure!(!svg.trim().is_empty(), "SVG source must not be empty");
    ensure!(
        width > 0 && height > 0,
        "SVG raster dimensions must be positive"
    );

    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or_else(|| anyhow!("no browser document for SVG rasterization"))?;

    let bag = BlobPropertyBag::new();
    bag.set_type("image/svg+xml;charset=utf-8");
    let parts = Array::of1(&JsValue::from_str(svg));
    let blob = Blob::new_with_str_sequence_and_options(&parts, &bag)
        .map_err(|err| anyhow!("creating SVG blob: {err:?}"))?;
    let object_url = ObjectUrlGuard(
        Url::create_object_url_with_blob(&blob)
            .map_err(|err| anyhow!("creating SVG object URL: {err:?}"))?,
    );

    let img = HtmlImageElement::new().map_err(|err| anyhow!("creating image element: {err:?}"))?;
    img.set_width(width);
    img.set_height(height);
    img.set_src(&object_url.0);
    JsFuture::from(img.decode())
        .await
        .map_err(|err| anyhow!("decoding browser SVG image: {err:?}"))?;

    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(|err| anyhow!("creating SVG raster canvas: {err:?}"))?
        .dyn_into()
        .map_err(|err| anyhow!("converting SVG raster canvas: {err:?}"))?;
    canvas.set_width(width);
    canvas.set_height(height);

    let options = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &options,
        &JsValue::from_str("willReadFrequently"),
        &JsValue::TRUE,
    );
    let ctx: CanvasRenderingContext2d = canvas
        .get_context_with_context_options("2d", &options)
        .map_err(|err| anyhow!("acquiring 2d canvas context: {err:?}"))?
        .ok_or_else(|| anyhow!("2d canvas context unavailable"))?
        .dyn_into()
        .map_err(|err| anyhow!("converting 2d canvas context: {err:?}"))?;

    let w = f64::from(width);
    let h = f64::from(height);
    ctx.clear_rect(0.0, 0.0, w, h);
    ctx.draw_image_with_html_image_element_and_dw_and_dh(&img, 0.0, 0.0, w, h)
        .map_err(|err| anyhow!("drawing browser SVG onto canvas: {err:?}"))?;

    let data = ctx
        .get_image_data(0.0, 0.0, w, h)
        .map_err(|err| anyhow!("reading rendered SVG pixels: {err:?}"))?
        .data()
        .0;
    ImageAsset::from_rgba8(width, height, data)
}
