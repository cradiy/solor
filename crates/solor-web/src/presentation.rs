use crate::BrowserResult;
#[cfg(feature = "gpu")]
use crate::gpu;
use anyhow::Result;
use solor::{
    ViewFrame,
    layout::Size,
    platform::{Presentation, ViewRenderer, WindowBackground},
    raster::{Clip, RasterFrame, RasterScale},
};
use solor_render_cpu::CpuRenderer;
use wasm_bindgen::{Clamped, JsCast, JsError, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};

mod video;

pub(super) enum CanvasRenderer {
    Cpu(Box<CpuCanvas>),
    #[cfg(feature = "gpu")]
    Starting,
    #[cfg(feature = "gpu")]
    Gpu(Box<gpu::Presenter>),
}

pub(super) enum Frame {
    Presented {
        animate: bool,
    },
    #[cfg(feature = "gpu")]
    Retry,
}

pub(super) struct Canvas;

impl Presentation for Canvas {
    type Frame<'a> = Frame;
}

impl CanvasRenderer {
    pub(super) fn cpu(
        canvas: HtmlCanvasElement,
        background: WindowBackground,
        budget: Option<u64>,
    ) -> BrowserResult<Self> {
        let context = canvas
            .get_context("2d")?
            .and_then(|context| context.dyn_into().ok())
            .ok_or_else(|| JsError::new("canvas 2D context unavailable"))?;
        Ok(Self::Cpu(Box::new(CpuCanvas {
            canvas,
            context,
            pixels: Vec::new(),
            transparent: background == WindowBackground::Transparent,
            video: video::Layers::default(),
            renderer: CpuRenderer::new(background, budget),
        })))
    }
}

impl ViewRenderer for CanvasRenderer {
    type Target = Canvas;

    fn has_svg_raster(&self, raster: &solor::raster::svg::SvgRaster, mask: bool) -> bool {
        match self {
            Self::Cpu(cpu) => cpu.renderer.has_svg_raster(raster, mask),
            #[cfg(feature = "gpu")]
            Self::Gpu(gpu) => gpu
                .renderer
                .try_borrow()
                .is_ok_and(|r| r.has_svg_raster(raster, mask)),
            #[cfg(feature = "gpu")]
            Self::Starting => false,
        }
    }

    fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<Frame> {
        match self {
            Self::Cpu(cpu) => cpu.render(frame, size, scale, reset),
            #[cfg(feature = "gpu")]
            Self::Gpu(gpu) => gpu.render(frame, size, scale),
            #[cfg(feature = "gpu")]
            Self::Starting => anyhow::bail!("canvas renderer is still initializing"),
        }
    }
}

pub(super) struct CpuCanvas {
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    pixels: Vec<u8>,
    transparent: bool,
    video: video::Layers,
    renderer: CpuRenderer,
}

impl CpuCanvas {
    fn render(
        &mut self,
        mut frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<Frame> {
        let video = self.video.apply(&self.canvas, &mut frame, size, scale);
        let frame = self
            .renderer
            .render(frame, size, scale, reset)
            .inspect_err(|_| self.video.clear())?;
        if self.canvas.width() != frame.size.width {
            self.canvas.set_width(frame.size.width);
        }
        if self.canvas.height() != frame.size.height {
            self.canvas.set_height(frame.size.height);
        }
        if let Some(area) = frame.damage.bounds() {
            let pixels = (self.transparent || video).then_some(&mut self.pixels);
            upload(&self.context, pixels, &frame, area)
                .inspect_err(|_| self.video.clear())
                .map_err(|error| anyhow::anyhow!("canvas pixel upload: {error:?}"))?;
        }
        Ok(Frame::Presented {
            animate: frame.request_callback,
        })
    }
}

fn upload(
    context: &CanvasRenderingContext2d,
    pixels: Option<&mut Vec<u8>>,
    frame: &RasterFrame<'_>,
    area: Clip,
) -> BrowserResult<()> {
    if let Some(pixels) = pixels {
        let image = transparent_image_data(pixels, frame, area)?;
        return context.put_image_data(&image, area.left as f64, area.top as f64);
    }
    let image = ImageData::new_with_u8_clamped_array_and_sh(
        Clamped(frame.rgba),
        frame.size.width,
        frame.size.height,
    )?;
    context.put_image_data_with_dirty_x_and_dirty_y_and_dirty_width_and_dirty_height(
        &image,
        0.,
        0.,
        area.left as f64,
        area.top as f64,
        (area.right - area.left) as f64,
        (area.bottom - area.top) as f64,
    )
}

fn transparent_image_data(
    pixels: &mut Vec<u8>,
    frame: &RasterFrame<'_>,
    area: Clip,
) -> Result<ImageData, JsValue> {
    let width = area.right.abs_diff(area.left) as u32;
    let height = area.bottom.abs_diff(area.top) as u32;
    let stride = frame.size.width as usize * 4;
    let row_bytes = width as usize * 4;
    pixels.clear();
    pixels.reserve(row_bytes * height as usize);
    for row in area.top as usize..area.bottom as usize {
        let offset = row * stride + area.left as usize * 4;
        pixels.extend_from_slice(&frame.rgba[offset..offset + row_bytes]);
    }
    // Solor raster frames use premultiplied alpha. ImageData takes straight alpha.
    for [red, green, blue, alpha] in pixels.as_chunks_mut::<4>().0 {
        if (1..u8::MAX).contains(alpha) {
            let alpha = u16::from(*alpha);
            for channel in [red, green, blue] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    ImageData::new_with_u8_clamped_array_and_sh(Clamped(pixels), width, height)
}
