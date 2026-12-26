use super::{Material, Renderer, layers};
use anyhow::{Context, Result, ensure};
use solor::{
    Div, PaintContext, div,
    layout::{Origin, Size},
    raster::{DeviceSize, RasterScale},
};
use std::{cell::RefCell, rc::Rc};

/// A GPU-only container. Solor composites the output between the background and
/// children. The callback runs when rendering, including replay of retained draws.
/// Request a window redraw when application-owned content changes.
pub fn gpu_canvas(render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static) -> Div {
    let render: Callback = Rc::new(RefCell::new(render));
    div().paint(move |cx| record(cx, render.clone()))
}

/// Records GPU work alongside ordinary drawing commands.
pub trait GpuPaintExt {
    /// Paint into the current content box. Read signals on the paint context first
    /// and move their sampled values into the callback for this recording.
    fn paint_gpu(
        &mut self,
        render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static,
    ) -> Result<()>;
}

impl GpuPaintExt for PaintContext<'_> {
    fn paint_gpu(
        &mut self,
        render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static,
    ) -> Result<()> {
        record(self, Rc::new(RefCell::new(render)))
    }
}

/// A canvas-local target on the renderer's device. Encode into the supplied
/// encoder and leave submission to Solor. Initialize the entire target each draw
/// with premultiplied display colors. Do not retain the target across draws.
pub struct GpuCanvasFrame<'a> {
    /// Device owning the target and application pipelines.
    pub device: &'a wgpu::Device,
    /// Shared queue for resource uploads.
    pub queue: &'a wgpu::Queue,
    /// Frame encoder shared with the surrounding UI.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Single-sample color attachment for this draw.
    pub target: &'a wgpu::TextureView,
    /// Color target format for the render pipeline.
    pub format: wgpu::TextureFormat,
    /// Physical dimensions before ancestor clipping and transforms.
    pub size: DeviceSize,
    /// Content box in logical pixels.
    pub logical_size: Size,
    /// Device pixels per logical pixel.
    pub scale: RasterScale,
}

impl<'a> GpuCanvasFrame<'a> {
    /// Color attachment for the first pass, cleared to transparent black.
    pub fn color_attachment(&self) -> wgpu::RenderPassColorAttachment<'a> {
        wgpu::RenderPassColorAttachment {
            view: self.target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        }
    }
}

type Callback = Rc<RefCell<dyn FnMut(GpuCanvasFrame<'_>) -> Result<()>>>;

struct Canvas {
    render: Callback,
    radii: [f32; 4],
}

impl PartialEq for Canvas {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.render, &other.render) && self.radii == other.radii
    }
}

fn record(cx: &mut PaintContext<'_>, render: Callback) -> Result<()> {
    let r = cx.corner_radii();
    let radii = [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(|r| r.get());
    cx.draw_host(Origin::default(), cx.size, Canvas { render, radii })
}

pub(super) struct Request {
    render: Callback,
    size: DeviceSize,
    logical_size: Size,
    target: Option<usize>,
}

impl Request {
    pub(super) fn record(
        primitive: &solor::HostPrimitive,
        logical_size: Size,
        scale: RasterScale,
        device: &wgpu::Device,
    ) -> Result<(Self, [f32; 4])> {
        let canvas = primitive
            .downcast_ref::<Canvas>()
            .context("unknown GPU host primitive")?;
        let size = scale.buffer_size(logical_size)?;
        let limit = device.limits().max_texture_dimension_2d;
        ensure!(
            size.width.max(size.height) <= limit,
            "GPU canvas exceeds the device texture limit"
        );
        Ok((
            Self {
                render: canvas.render.clone(),
                size,
                logical_size,
                target: None,
            },
            canvas.radii,
        ))
    }

    pub(super) fn source(&self) -> [f32; 4] {
        [0., 0., self.size.width as f32, self.size.height as f32]
    }

    pub(super) fn binding<'a>(&self, targets: &'a [layers::Layer]) -> Option<&'a wgpu::BindGroup> {
        Some(&targets[self.target?].binding)
    }
}

impl Renderer {
    pub(super) fn encode_canvases(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        scale: RasterScale,
        passes: &[layers::Pass],
        requests: &mut [Request],
    ) {
        let mut used = 0;
        if !requests.is_empty() {
            for batch in passes.iter().flat_map(|pass| &pass.batches) {
                let Material::Canvas(index) = batch.material else {
                    continue;
                };
                let request = &mut requests[index];
                let size = request.size;
                let allocate = || layers::Layer::new(&self.device, &self.images, size, self.format);
                if self.canvas_targets.len() == used {
                    self.canvas_targets.push(allocate());
                } else if self.canvas_targets[used].size != size {
                    self.canvas_targets[used] = allocate();
                }
                let frame = GpuCanvasFrame {
                    device: &self.device,
                    queue: &self.queue,
                    encoder,
                    target: &self.canvas_targets[used].view,
                    format: self.format,
                    size,
                    logical_size: request.logical_size,
                    scale,
                };
                match request
                    .render
                    .try_borrow_mut()
                    .context("recursive GPU canvas draw")
                    .and_then(|mut draw| draw(frame))
                {
                    Ok(()) => request.target = Some(used),
                    Err(error) => log::warn!("GPU canvas #{index}: {error:#}"),
                }
                used += 1;
            }
        }
        self.canvas_targets.truncate(used);
    }
}
