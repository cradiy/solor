use super::{Material, Renderer, layers};
use anyhow::{Context, Result, ensure};
use solor::{
    Div, PaintContext, div,
    layout::{Origin, Size},
    raster::{Clip, DeviceSize, RasterScale},
    style::Property,
};
use std::{
    cell::{OnceCell, RefCell},
    rc::{Rc, Weak},
};

/// A GPU-only container. Solor composites the output between the background and
/// children. The callback runs when rendering, including replay of retained draws.
/// Request a window redraw when application-owned content changes.
pub fn gpu_canvas(render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static) -> Div {
    let render: Callback = Rc::new(RefCell::new(render));
    div().paint(move |cx| record(cx, render.clone(), None))
}

/// Reuses a canvas while its content revision, size and scale stay unchanged.
/// Pass a signal to invalidate it on edits, or a constant for static content.
/// Increment the revision by one per edit to use [GpuCanvasFrame::begin_update].
/// The callback must also be able to rebuild the texture after cache eviction.
pub fn cached_gpu_canvas(
    revision: impl Into<Property<u64>>,
    render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static,
) -> Div {
    let revision = revision.into();
    let render: Callback = Rc::new(RefCell::new(render));
    div().paint(move |cx| {
        let version = cx.read_property(&revision)?;
        record(cx, render.clone(), Some(version))
    })
}

/// Records GPU work alongside ordinary drawing commands.
pub trait GpuPaintExt {
    /// Paint into the current content box. Read signals on the paint context first
    /// and move their sampled values into the callback for this recording.
    fn paint_gpu(
        &mut self,
        render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static,
    ) -> Result<()>;

    /// Reuse the rendered texture while replaying this paint command.
    /// Read signals before calling this method. A new recording invalidates the content.
    fn paint_gpu_cached(
        &mut self,
        render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static,
    ) -> Result<()>;
}

impl GpuPaintExt for PaintContext<'_> {
    fn paint_gpu(
        &mut self,
        render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static,
    ) -> Result<()> {
        record(self, Rc::new(RefCell::new(render)), None)
    }

    fn paint_gpu_cached(
        &mut self,
        render: impl FnMut(GpuCanvasFrame<'_>) -> Result<()> + 'static,
    ) -> Result<()> {
        record(self, Rc::new(RefCell::new(render)), Some(0))
    }
}

/// A canvas-local target on the renderer's device. Encode into the supplied
/// encoder and leave submission to Solor. Draw premultiplied display colors.
/// Do not retain the target across draws.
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
    /// Requested content version for a cached canvas.
    pub revision: Option<u64>,
    /// Last valid version in this texture for the same canvas, logical size and scale.
    pub previous_revision: Option<u64>,
    clear: &'a OnceCell<wgpu::RenderPipeline>,
}

impl<'a> GpuCanvasFrame<'a> {
    /// Begins the first pass with a scissor in device pixels from the canvas's top left.
    /// Supply the bounds of all changes since the preceding revision. Repaint the
    /// returned region, which starts transparent and expands to the whole canvas
    /// when the preceding revision is unavailable. An empty intersection needs no pass.
    pub fn begin_update(&mut self, damage: Clip) -> Option<(Clip, wgpu::RenderPass<'_>)> {
        let full = Clip::canvas(self.size);
        let region = match (self.previous_revision, self.revision) {
            (Some(previous), Some(current)) if previous.checked_add(1) == Some(current) => {
                damage.intersect(full)
            }
            _ => full,
        };
        if region.empty() {
            return None;
        }
        let mut color = self.color_attachment();
        if region != full {
            color.ops.load = wgpu::LoadOp::Load;
        }
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Solor canvas update"),
            color_attachments: &[Some(color)],
            ..Default::default()
        });
        if region != full {
            pass.set_scissor_rect(
                region.left as u32,
                region.top as u32,
                (region.right - region.left) as u32,
                (region.bottom - region.top) as u32,
            );
            // Attachment clears ignore the scissor. Replace only the damaged pixels.
            let clear = self.clear.get_or_init(|| {
                let layout = self.device.create_pipeline_layout(&Default::default());
                super::module_pipeline(
                    self.device,
                    &layout,
                    self.format,
                    include_str!("canvas_clear.wgsl").into(),
                    "solor_",
                    None,
                )
            });
            pass.set_pipeline(clear);
            pass.draw(0..3, 0..1);
        }
        Some((region, pass))
    }

    /// Color attachment for a full repaint, cleared to transparent black.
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

type DrawCanvas = RefCell<dyn FnMut(GpuCanvasFrame<'_>) -> Result<()>>;
type Callback = Rc<DrawCanvas>;

struct Content {
    owner: Weak<DrawCanvas>,
    revision: u64,
    logical_size: Size,
    scale: RasterScale,
}

pub(super) struct Target {
    pub layer: layers::Layer,
    content: Option<Content>,
}

impl Target {
    pub fn invalidate(&mut self) {
        self.content = None;
    }

    fn previous_revision(&self, request: &Request, scale: RasterScale) -> Option<u64> {
        let content = self.content.as_ref()?;
        (std::ptr::addr_eq(content.owner.as_ptr(), Rc::as_ptr(&request.render))
            && content.logical_size == request.logical_size
            && content.scale == scale)
            .then_some(content.revision)
    }
}

struct Canvas {
    render: Callback,
    revision: Option<u64>,
    radii: [f32; 4],
}

impl PartialEq for Canvas {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.render, &other.render)
            && self.revision == other.revision
            && self.radii == other.radii
    }
}

fn record(cx: &mut PaintContext<'_>, render: Callback, revision: Option<u64>) -> Result<()> {
    let r = cx.corner_radii();
    let radii = super::pack_radii(
        [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(|r| r.get()),
        cx.corner_curve(),
    );
    cx.draw_host(
        Origin::default(),
        cx.size,
        Canvas {
            render,
            radii,
            revision,
        },
    )
}

pub(super) fn is_reusable(primitive: &solor::HostPrimitive) -> bool {
    primitive
        .downcast_ref::<Canvas>()
        .is_some_and(|canvas| canvas.revision.is_some())
}

pub(super) struct Request {
    render: Callback,
    revision: Option<u64>,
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
                revision: canvas.revision,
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

    pub(super) fn binding<'a>(&self, targets: &'a [Target]) -> Option<&'a wgpu::BindGroup> {
        Some(&targets[self.target?].layer.binding)
    }
}

impl Renderer {
    pub(super) fn encode_canvases(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        scale: RasterScale,
        passes: &[layers::Pass],
        requests: &mut [Request],
        preserve_unused: bool,
    ) {
        let mut used = 0;
        if !requests.is_empty() {
            for batch in passes.iter().flat_map(|pass| &pass.batches) {
                let Material::Canvas(index) = batch.material else {
                    continue;
                };
                let request = &mut requests[index];
                let size = request.size;
                let mut allocate = || {
                    self.canvas_activity.allocations += 1;
                    Target {
                        layer: layers::Layer::new(&self.device, &self.images, size, self.format),
                        content: None,
                    }
                };
                if self.canvas_targets.len() == used {
                    self.canvas_targets.push(allocate());
                } else if self.canvas_targets[used].layer.size != size {
                    self.canvas_targets[used] = allocate();
                }
                let slot = used;
                used += 1;
                let target = &mut self.canvas_targets[slot];
                let previous_revision = target.previous_revision(request, scale);
                if request.revision.is_some() {
                    if previous_revision == request.revision {
                        self.canvas_activity.hits += 1;
                        request.target = Some(slot);
                        continue;
                    }
                    self.canvas_activity.misses += 1;
                }
                target.invalidate();
                let frame = GpuCanvasFrame {
                    device: &self.device,
                    queue: &self.queue,
                    encoder,
                    target: &target.layer.view,
                    format: self.format,
                    size,
                    logical_size: request.logical_size,
                    scale,
                    revision: request.revision,
                    previous_revision,
                    clear: self.pipelines.canvas_clear(),
                };
                match request
                    .render
                    .try_borrow_mut()
                    .context("recursive GPU canvas draw")
                    .and_then(|mut draw| draw(frame))
                {
                    Ok(()) => {
                        request.target = Some(slot);
                        target.content = request.revision.map(|revision| Content {
                            owner: Rc::downgrade(&request.render),
                            revision,
                            logical_size: request.logical_size,
                            scale,
                        });
                    }
                    Err(error) => log::warn!("GPU canvas #{index}: {error:#}"),
                }
            }
        }
        if !preserve_unused {
            self.canvas_targets.truncate(used);
        }
    }
}
