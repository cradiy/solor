use anyhow::{Context, Result, ensure};
use solor::{DisplayImage, ImageAsset, ImageSurface, raster::DeviceSize};
use solor_media_core::BrowserVideoFrame;
use std::{
    any::Any,
    cell::RefCell,
    sync::{Arc, Mutex, OnceLock},
};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{CanvasRenderingContext2d, ContextAttributes2d, HtmlCanvasElement};

struct VideoImage {
    frame: BrowserVideoFrame,
    full: OnceLock<ImageAsset>,
    scaled: Mutex<Option<(DeviceSize, ImageAsset)>>,
}

pub(super) fn display_image(frame: BrowserVideoFrame) -> DisplayImage {
    DisplayImage::Surface(Arc::new(VideoImage {
        frame,
        full: OnceLock::new(),
        scaled: Mutex::new(None),
    }))
}

impl ImageSurface for VideoImage {
    fn dimensions(&self) -> DeviceSize {
        let (width, height) = self.frame.dimensions();
        DeviceSize { width, height }
    }

    fn backing(&self) -> Option<&dyn Any> {
        Some(&self.frame)
    }

    fn readback(&self) -> Result<&ImageAsset> {
        if let Some(image) = self.full.get() {
            return Ok(image);
        }
        let image = self.pixels(self.dimensions())?;
        Ok(self.full.get_or_init(|| image))
    }

    fn readback_thumbnail(&self, size: DeviceSize) -> Result<Option<ImageAsset>> {
        let full = self.dimensions();
        ensure!(
            size.width > 0
                && size.height > 0
                && size.width <= full.width
                && size.height <= full.height,
            "video readback size is out of bounds"
        );
        if size == full {
            return self.readback().cloned().map(Some);
        }
        let mut scaled = self.scaled.lock().unwrap();
        if let Some((cached_size, image)) = &*scaled
            && *cached_size == size
        {
            return Ok(Some(image.clone()));
        }
        let image = self.pixels(size)?;
        *scaled = Some((size, image.clone()));
        Ok(Some(image))
    }
}

impl VideoImage {
    fn pixels(&self, size: DeviceSize) -> Result<ImageAsset> {
        self.frame
            .with(|frame| {
                READBACK.with_borrow_mut(|readback| {
                    if readback.is_none() {
                        *readback = Some(ReadbackCanvas::new()?);
                    }
                    let readback = readback
                        .as_ref()
                        .context("video readback canvas is unavailable")?;
                    let width = f64::from(size.width);
                    let height = f64::from(size.height);
                    if readback.canvas.width() != size.width {
                        readback.canvas.set_width(size.width);
                    }
                    if readback.canvas.height() != size.height {
                        readback.canvas.set_height(size.height);
                    }
                    readback
                        .context
                        .set_global_composite_operation("copy")
                        .map_err(browser_error)?;
                    readback
                        .context
                        .draw_image_with_video_frame_and_dw_and_dh(frame, 0.0, 0.0, width, height)
                        .map_err(browser_error)?;
                    let pixels = readback
                        .context
                        .get_image_data(0.0, 0.0, width, height)
                        .map_err(browser_error)?;
                    ImageAsset::from_rgba8(size.width, size.height, pixels.data().0)
                })
            })
            .context("video frame must be read on its browser thread")?
    }
}

thread_local! {
    static READBACK: RefCell<Option<ReadbackCanvas>> = const { RefCell::new(None) };
}

struct ReadbackCanvas {
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
}

impl ReadbackCanvas {
    fn new() -> Result<Self> {
        let document = web_sys::window()
            .and_then(|window| window.document())
            .context("video readback requires a browser document")?;
        let canvas = document
            .create_element("canvas")
            .map_err(browser_error)?
            .dyn_into::<HtmlCanvasElement>()
            .map_err(|_| anyhow::anyhow!("could not create the video readback canvas"))?;
        let options = ContextAttributes2d::new();
        options.set_will_read_frequently(true);
        let context = canvas
            .get_context_with_context_options("2d", &options)
            .map_err(browser_error)?
            .and_then(|context| context.dyn_into::<CanvasRenderingContext2d>().ok())
            .context("video readback requires a canvas 2D context")?;
        Ok(Self { canvas, context })
    }
}

fn browser_error(error: JsValue) -> anyhow::Error {
    anyhow::anyhow!("browser video readback: {error:?}")
}
