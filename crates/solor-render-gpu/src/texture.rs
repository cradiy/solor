use anyhow::{Context, Result, ensure};
use solor::{DisplayImage, ImageAsset, ImageSurface, raster::DeviceSize};
use std::sync::{Arc, OnceLock, mpsc};

/// An immutable, premultiplied image sampled directly by renderers on the same device.
/// Submit the producer's work first and publish a new surface for each changed frame.
pub struct GpuTextureSurface {
    pub(crate) texture: wgpu::Texture,
    pub(crate) device: wgpu::Device,
    queue: wgpu::Queue,
    pixels: OnceLock<Result<ImageAsset, String>>,
    thumbnail_pipeline: Arc<OnceLock<wgpu::ComputePipeline>>,
}

impl GpuTextureSurface {
    /// Wraps a filterable, single-sample 2D texture with `TEXTURE_BINDING` usage.
    /// The texture and queue must belong to `device`. Supply display-ready colors.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, texture: wgpu::Texture) -> Result<Self> {
        ensure!(
            texture.dimension() == wgpu::TextureDimension::D2
                && texture.depth_or_array_layers() == 1
                && texture.sample_count() == 1,
            "expected a single-sample 2D texture with one layer"
        );
        ensure!(
            texture
                .usage()
                .contains(wgpu::TextureUsages::TEXTURE_BINDING),
            "image texture needs TEXTURE_BINDING usage"
        );
        ensure!(
            texture.format().sample_type(None, Some(device.features()))
                == Some(wgpu::TextureSampleType::Float { filterable: true }),
            "cannot sample {:?} as a filterable color texture",
            texture.format()
        );
        Ok(Self::with_pipeline(device, queue, texture, Arc::default()))
    }

    pub(crate) fn with_pipeline(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: wgpu::Texture,
        thumbnail_pipeline: Arc<OnceLock<wgpu::ComputePipeline>>,
    ) -> Self {
        Self {
            texture,
            device: device.clone(),
            queue: queue.clone(),
            pixels: OnceLock::new(),
            thumbnail_pipeline,
        }
    }
}

impl From<GpuTextureSurface> for DisplayImage {
    fn from(surface: GpuTextureSurface) -> Self {
        Self::Surface(Arc::new(surface))
    }
}

impl ImageSurface for GpuTextureSurface {
    fn backing(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn dimensions(&self) -> DeviceSize {
        DeviceSize {
            width: self.texture.width(),
            height: self.texture.height(),
        }
    }
    fn readback(&self) -> Result<&ImageAsset> {
        self.pixels
            .get_or_init(|| {
                self.download(self.dimensions())
                    .map_err(|e| format!("{e:#}"))
            })
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn readback_thumbnail(&self, size: DeviceSize) -> Result<Option<ImageAsset>> {
        ensure!(
            size.width > 0
                && size.height > 0
                && size.width <= self.texture.width()
                && size.height <= self.texture.height(),
            "invalid image thumbnail size"
        );
        self.download(size).map(Some)
    }
}

impl GpuTextureSurface {
    fn thumbnail(&self, encoder: &mut wgpu::CommandEncoder, size: wgpu::Extent3d) -> wgpu::Texture {
        let pipeline = self.thumbnail_pipeline.get_or_init(|| {
            let module = self
                .device
                .create_shader_module(wgpu::include_wgsl!("thumbnail.wgsl"));
            self.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("Image thumbnail"),
                    layout: None,
                    module: &module,
                    entry_point: Some("thumbnail"),
                    compilation_options: Default::default(),
                    cache: None,
                })
        });
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Image thumbnail"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let source = self.texture.create_view(&Default::default());
        let target = texture.create_view(&Default::default());
        let entries = [(0, &source), (1, &target)].map(|(binding, view)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Image thumbnail"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(size.width.div_ceil(8), size.height, 1);
        texture
    }

    fn download(&self, target: DeviceSize) -> Result<ImageAsset> {
        let size = wgpu::Extent3d {
            width: target.width,
            height: target.height,
            depth_or_array_layers: 1,
        };
        let readback = crate::readback::Readback::new(&self.device, size)?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let needs_convert = target != self.dimensions()
            || self.texture.format() != wgpu::TextureFormat::Rgba8Unorm
            || !self.texture.usage().contains(wgpu::TextureUsages::COPY_SRC);
        let converted = needs_convert.then(|| self.thumbnail(&mut encoder, size));
        let (send, recv) = mpsc::sync_channel(1);
        readback.copy(
            &mut encoder,
            converted.as_ref().unwrap_or(&self.texture),
            move |pixels| {
                let _ = send.send(pixels);
            },
        );
        let index = self.queue.submit([encoder.finish()]);
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })?;
        let pixels = recv.recv().context("texture readback interrupted")??;
        ImageAsset::from_premultiplied_rgba8(size.width, size.height, pixels)
    }
}

#[cfg(test)]
#[path = "../tests/unit/thumbnail.rs"]
mod tests;
