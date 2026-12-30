use crate::{GpuTextureSurface, Renderer};
use anyhow::{Result, ensure};
use solor::{
    DisplayImage, ViewFrame,
    layout::Size,
    platform::{Presentation, ViewRenderer},
    raster::{DeviceSize, RasterScale},
};
use std::sync::{Arc, Weak};
use wgpu::{TextureFormat, TextureUsages, TextureView};

/// A depth-tested render pass whose output can be painted directly into a Solor view.
/// Use the window's device and queue to keep the image on the GPU.
pub struct GpuViewport {
    device: wgpu::Device,
    queue: wgpu::Queue,
    samples: u32,
    reverse_z: bool,
    attachments: Option<Attachments>,
    outputs: Outputs,
}

struct Attachments {
    size: DeviceSize,
    depth: TextureView,
    multisampled: Option<TextureView>,
}

impl GpuViewport {
    /// Render pipeline color target. Write premultiplied display colors.
    pub const COLOR_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
    /// Default depth target, cleared to 1.0.
    pub const DEPTH_FORMAT: TextureFormat = TextureFormat::Depth24Plus;

    /// Floating-point depth target used by [Self::with_reverse_z].
    pub const REVERSE_DEPTH_FORMAT: TextureFormat = TextureFormat::Depth32Float;

    /// Uses a floating-point depth buffer cleared to zero. Pipelines must use
    /// [Self::REVERSE_DEPTH_FORMAT] and compare greater or greater-equal.
    pub fn with_reverse_z(mut self) -> Self {
        self.reverse_z = true;
        self.attachments = None;
        self
    }

    /// Creates a single-sample viewport. Storage is allocated on the first render.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            samples: 1,
            reverse_z: false,
            attachments: None,
            outputs: Outputs::default(),
        }
    }

    /// Enables four-sample antialiasing and resolves to a single-sample image.
    pub fn with_msaa(mut self) -> Self {
        self.samples = 4;
        self.attachments = None;
        self
    }

    /// Sample count to use when creating the render pipeline.
    pub fn sample_count(&self) -> u32 {
        self.samples
    }

    /// Submits a pass at the given device pixel size. Retained images remain immutable
    /// across subsequent renders and resizes. Clear colors must be premultiplied.
    pub fn render(
        &mut self,
        size: DeviceSize,
        clear: wgpu::Color,
        draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Result<DisplayImage> {
        let device = &self.device;
        let samples = self.samples;
        let output = self.outputs.acquire(device, size, Self::COLOR_FORMAT)?;
        self.attachments.take_if(|a| a.size != size);
        let targets = self.attachments.get_or_insert_with(|| Attachments {
            size,
            depth: attachment(
                device,
                size,
                if self.reverse_z {
                    Self::REVERSE_DEPTH_FORMAT
                } else {
                    Self::DEPTH_FORMAT
                },
                samples,
                TextureUsages::empty(),
            ),
            multisampled: (samples > 1).then(|| {
                attachment(
                    device,
                    size,
                    Self::COLOR_FORMAT,
                    samples,
                    TextureUsages::empty(),
                )
            }),
        });

        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Solor viewport"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: targets.multisampled.as_ref().unwrap_or(&output),
                    depth_slice: None,
                    resolve_target: targets.multisampled.as_ref().map(|_| &output),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: if samples > 1 {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(if self.reverse_z { 0. } else { 1. }),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            draw(&mut pass);
        }
        self.queue.submit([encoder.finish()]);
        Ok(self.outputs.publish(device, &self.queue, output))
    }
}

impl Presentation for GpuTextureSurface {
    type Frame<'a> = DisplayImage;
}

/// Mount with [UiWindow::with_renderer](solor::platform::UiWindow::with_renderer)
/// to render a transparent UI into a GPU image. With multiple images in flight,
/// keep the token from [prepare_frame](solor::platform::UiWindow::prepare_frame)
/// with each image and [accept](solor::platform::UiWindow::accept_frame) it when displayed.
impl ViewRenderer for Renderer {
    type Target = GpuTextureSurface;

    fn has_svg_raster(&self, raster: &solor::raster::svg::SvgRaster, mask: bool) -> bool {
        if mask {
            self.masks.has_svg(raster)
        } else {
            self.images.has_svg(raster)
        }
    }

    fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        _reset: bool,
    ) -> Result<DisplayImage> {
        let size = scale.buffer_size(size)?;
        let output = self.outputs.acquire(&self.device, size, self.format)?;
        self.draw(&frame, &output, size, scale, wgpu::Color::TRANSPARENT)?;
        let image = self.outputs.publish(&self.device, &self.queue, output);
        if let Some(bytes) = self.cache_budget.target_bytes {
            self.trim_targets(bytes);
        }
        Ok(image)
    }
}

#[derive(Default)]
pub(super) struct Outputs {
    allocations: u64,
    slots: Vec<(TextureView, Weak<GpuTextureSurface>)>,
    #[cfg(not(target_arch = "wasm32"))]
    thumbnails: Arc<std::sync::OnceLock<wgpu::ComputePipeline>>,
}

impl Outputs {
    pub(super) fn stats(&self) -> super::GpuTextureStats {
        let mut stats = super::GpuTextureStats {
            allocations: self.allocations,
            ..Default::default()
        };
        for (view, _) in &self.slots {
            stats.add(view.texture());
        }
        stats
    }

    pub(super) fn trim(&mut self, mut remaining: u64) {
        self.slots
            .retain(|(view, _)| super::cache::reserve(&mut remaining, view.texture()));
    }

    fn acquire(
        &mut self,
        device: &wgpu::Device,
        size: DeviceSize,
        format: TextureFormat,
    ) -> Result<TextureView> {
        ensure!(
            size.width.min(size.height) > 0
                && size.width.max(size.height) <= device.limits().max_texture_dimension_2d,
            "invalid GPU viewport size {} × {}",
            size.width,
            size.height
        );
        if let Some((view, _)) = self.slots.first()
            && (view.texture().width(), view.texture().height()) != (size.width, size.height)
        {
            self.slots.clear();
        }
        if let Some(index) = self
            .slots
            .iter()
            .position(|(_, owner)| owner.strong_count() == 0)
        {
            return Ok(self.slots.swap_remove(index).0);
        }
        self.allocations += 1;
        Ok(attachment(
            device,
            size,
            format,
            1,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC,
        ))
    }

    fn publish(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output: TextureView,
    ) -> DisplayImage {
        #[cfg(not(target_arch = "wasm32"))]
        let surface = GpuTextureSurface::with_pipeline(
            device,
            queue,
            output.texture().clone(),
            self.thumbnails.clone(),
        );
        #[cfg(target_arch = "wasm32")]
        let surface = GpuTextureSurface::from_view(device, queue, output.clone());
        let surface = Arc::new(surface);
        // Keep two alternating targets. Evicted snapshots still own their textures.
        if self.slots.len() == 2 {
            self.slots.remove(0);
        }
        self.slots.push((output, Arc::downgrade(&surface)));
        DisplayImage::Surface(surface)
    }
}

fn attachment(
    device: &wgpu::Device,
    size: DeviceSize,
    format: TextureFormat,
    sample_count: u32,
    usage: TextureUsages,
) -> TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Solor viewport"),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}
