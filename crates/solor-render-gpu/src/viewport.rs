use crate::GpuTextureSurface;
use anyhow::{Result, ensure};
use solor::{DisplayImage, raster::DeviceSize};
use std::sync::{Arc, OnceLock, Weak};
use wgpu::{TextureFormat, TextureUsages, TextureView};

/// A depth-tested render pass whose output can be painted directly into a Solor view.
/// Use the window's device and queue to keep the image on the GPU.
pub struct GpuViewport {
    device: wgpu::Device,
    queue: wgpu::Queue,
    samples: u32,
    attachments: Option<Attachments>,
    thumbnails: Arc<OnceLock<wgpu::ComputePipeline>>,
}

struct Attachments {
    size: DeviceSize,
    depth: TextureView,
    multisampled: Option<TextureView>,
    outputs: Vec<(TextureView, Weak<GpuTextureSurface>)>,
}

impl GpuViewport {
    /// Render pipeline color target. Write premultiplied display colors.
    pub const COLOR_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
    /// Render pipeline depth target, cleared to 1.0 on each frame.
    pub const DEPTH_FORMAT: TextureFormat = TextureFormat::Depth24Plus;

    /// Creates a single-sample viewport. Storage is allocated on the first render.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            samples: 1,
            attachments: None,
            thumbnails: Arc::default(),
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
        ensure!(
            size.width.min(size.height) > 0
                && size.width.max(size.height) <= device.limits().max_texture_dimension_2d,
            "invalid GPU viewport size {} × {}",
            size.width,
            size.height
        );
        let attachment = |format, sample_count, usage| {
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
        };
        self.attachments.take_if(|a| a.size != size);
        let targets = self.attachments.get_or_insert_with(|| Attachments {
            size,
            depth: attachment(Self::DEPTH_FORMAT, samples, TextureUsages::empty()),
            multisampled: (samples > 1)
                .then(|| attachment(Self::COLOR_FORMAT, samples, TextureUsages::empty())),
            outputs: Vec::with_capacity(2),
        });

        // Keep the last two outputs for alternating frames. A retained snapshot
        // owns its texture even if we evict its slot.
        let outputs = &mut targets.outputs;
        let index = outputs
            .iter()
            .position(|(_, owner)| owner.strong_count() == 0);
        let output = if let Some(index) = index {
            outputs.swap_remove(index).0
        } else {
            if outputs.len() == 2 {
                outputs.remove(0);
            }
            attachment(
                Self::COLOR_FORMAT,
                1,
                TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC,
            )
        };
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
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            draw(&mut pass);
        }
        self.queue.submit([encoder.finish()]);
        let surface = Arc::new(GpuTextureSurface::with_pipeline(
            device,
            &self.queue,
            output.texture().clone(),
            self.thumbnails.clone(),
        ));
        outputs.push((output, Arc::downgrade(&surface)));
        Ok(DisplayImage::Surface(surface))
    }
}
