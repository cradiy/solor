use solor_media_core::BrowserVideoFrame;
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{
    OffscreenCanvas, OffscreenCanvasRenderingContext2d, VideoFrame, VideoMatrixCoefficients,
};

#[wasm_bindgen]
extern "C" {
    type ExternalImageQueue;

    // The wgpu binding unwraps synchronous errors, including an unsupported source type.
    #[wasm_bindgen(method, catch, structural, js_name = copyExternalImageToTexture)]
    fn copy_image(
        this: &ExternalImageQueue,
        source: &js_sys::Object,
        destination: &js_sys::Object,
        size: &js_sys::Array,
    ) -> Result<(), JsValue>;
}

#[derive(Default)]
pub(super) struct BrowserUpload {
    direct_unavailable: bool,
    canvas: Option<(OffscreenCanvas, OffscreenCanvasRenderingContext2d)>,
}

impl BrowserUpload {
    // TODO: Sample browser frames as external textures once a released wgpu
    // provides Device::import_external_texture on WebGPU.
    pub(super) fn upload(
        &mut self,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        frame: &BrowserVideoFrame,
    ) -> bool {
        let (Some(queue), Some(texture)) = (queue.as_webgpu(), texture.as_webgpu()) else {
            return false;
        };
        frame
            .with(|frame| {
                self.copy(queue.unchecked_ref(), texture.as_ref(), frame)
                    .is_ok()
            })
            .unwrap_or_default()
    }

    fn copy(
        &mut self,
        queue: &ExternalImageQueue,
        texture: &JsValue,
        frame: &VideoFrame,
    ) -> Result<(), JsValue> {
        let (width, height) = (frame.display_width(), frame.display_height());
        let destination = js_sys::Object::new();
        js_sys::Reflect::set(&destination, &"texture".into(), texture)?;
        js_sys::Reflect::set(&destination, &"premultipliedAlpha".into(), &true.into())?;
        let size = js_sys::Array::of3(&width.into(), &height.into(), &1.into());
        let source = js_sys::Object::new();

        // Normalize YUV in the canvas so GPU playback matches the browser's
        // rendered video colors. Direct uploads can use a different conversion.
        if !self.direct_unavailable
            && frame.color_space().matrix() == Some(VideoMatrixCoefficients::Rgb)
        {
            js_sys::Reflect::set(&source, &"source".into(), frame.as_ref())?;
            if queue.copy_image(&source, &destination, &size).is_ok() {
                return Ok(());
            }
            self.direct_unavailable = true;
        }

        let (canvas, context) = match &self.canvas {
            Some(canvas) => canvas,
            None => {
                let canvas = OffscreenCanvas::new(width, height)?;
                let context = canvas
                    .get_context("2d")?
                    .ok_or_else(|| JsValue::from_str("Offscreen canvas 2D context unavailable"))?
                    .dyn_into::<OffscreenCanvasRenderingContext2d>()?;
                self.canvas.insert((canvas, context))
            }
        };
        if canvas.width() != width {
            canvas.set_width(width);
        }
        if canvas.height() != height {
            canvas.set_height(height);
        }
        context.set_global_composite_operation("copy")?;
        context.draw_image_with_video_frame(frame, 0.0, 0.0)?;
        js_sys::Reflect::set(&source, &"source".into(), canvas.as_ref())?;
        queue.copy_image(&source, &destination, &size)
    }
}
