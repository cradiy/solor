use anyhow::{Result, ensure};
#[cfg(not(target_arch = "wasm32"))]
use solor::ImageSurface;
use solor::{
    DisplayImage,
    raster::{DeviceSize, svg::SvgRaster},
};
use std::borrow::Cow;
use std::collections::{HashMap, hash_map::Entry};

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod browser_upload;

pub(super) struct ImageParams {
    pub fit: [f32; 4],
    pub source: [f32; 4],
    pub nearest: f32,
}

impl ImageParams {
    pub fn new(image: &solor::ImageFill, extent: solor::layout::Size) -> Result<Option<Self>> {
        let (offset, fit) = image.bounds(extent)?;
        if fit.width.get() == 0. || fit.height.get() == 0. {
            return Ok(None);
        }
        let src = image.source_bounds();
        Ok(Some(Self {
            fit: [
                offset.x.get(),
                offset.y.get(),
                fit.width.get(),
                fit.height.get(),
            ],
            source: [
                src.left as f32,
                src.top as f32,
                src.right as f32,
                src.bottom as f32,
            ],
            nearest: f32::from(image.sampling() == solor::ImageSampling::Nearest),
        }))
    }
}

pub(super) fn append_instances(
    quads: &mut Vec<[[f32; 4]; 6]>,
    batch: &solor::ImageBatch,
    origin: solor::layout::Origin,
    clip: Option<&solor::ContentClip>,
    size: DeviceSize,
    scale: solor::raster::RasterScale,
) {
    let sampling = f32::from(batch.sampling() == solor::ImageSampling::Nearest);
    let viewport = [
        size.width as f32,
        size.height as f32,
        scale.0 as f32,
        sampling,
    ];
    let bounds = super::clip_to_logical(clip, viewport[0] / viewport[2], viewport[1] / viewport[2]);
    for (at, extent, src) in batch.instances(origin, scale) {
        if !super::intersects_bounds(at, extent, bounds) {
            continue;
        }
        let [w, h] = [extent.width.get(), extent.height.get()];
        quads.push([
            [at.x.get(), at.y.get(), w, h],
            [0.; 4],
            bounds,
            [0., 0., w, h],
            viewport,
            [
                src.left as f32,
                src.top as f32,
                src.right as f32,
                src.bottom as f32,
            ],
        ]);
    }
}

pub(super) struct Images {
    bindings: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    resident: HashMap<TextureSource, Texture>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    browser_upload: browser_upload::BrowserUpload,
}

struct Texture {
    pixels: wgpu::Texture,
    group: wgpu::BindGroup,
}

fn bind_texture(
    device: &wgpu::Device,
    bindings: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    pixels: &wgpu::Texture,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Solor image"),
        layout: bindings,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &pixels.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

impl Texture {
    fn new(
        device: &wgpu::Device,
        bindings: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        extent: wgpu::Extent3d,
        usage: wgpu::TextureUsages,
    ) -> Self {
        let pixels = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Solor image"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        });
        let group = bind_texture(device, bindings, sampler, &pixels);
        Texture { pixels, group }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum TextureSource {
    Bitmap(DisplayImage),
    Svg(SvgRaster),
}

impl TextureSource {
    fn dimensions(&self) -> DeviceSize {
        match self {
            Self::Bitmap(asset) => asset.dimensions(),
            Self::Svg(region) => region.size(),
        }
    }

    fn pixels(&self) -> Result<Cow<'_, [u8]>> {
        Ok(match self {
            Self::Bitmap(asset) => Cow::Borrowed(bytemuck::cast_slice(asset.readback()?.pixels())),
            Self::Svg(region) => Cow::Owned(region.rgba()?),
        })
    }

    fn texture_usage(&self) -> wgpu::TextureUsages {
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        if self.browser_frame().is_some() {
            return usage | wgpu::TextureUsages::RENDER_ATTACHMENT;
        }
        usage
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    fn browser_frame(&self) -> Option<&solor_media_core::BrowserVideoFrame> {
        let Self::Bitmap(DisplayImage::Surface(surface)) = self else {
            return None;
        };
        surface.backing()?.downcast_ref()
    }
}

#[derive(Default)]
pub(super) struct FrameImages {
    indices: HashMap<TextureSource, usize>,
    assets: Vec<TextureSource>,
}

impl FrameImages {
    pub(super) fn index(&mut self, asset: TextureSource) -> usize {
        *self.indices.entry(asset.clone()).or_insert_with(|| {
            let i = self.assets.len();
            self.assets.push(asset);
            i
        })
    }
}

impl Images {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Solor image"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            bindings,
            sampler,
            resident: HashMap::new(),
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            browser_upload: Default::default(),
        }
    }

    pub(super) fn bind(&self, device: &wgpu::Device, pixels: &wgpu::Texture) -> wgpu::BindGroup {
        bind_texture(device, &self.bindings, &self.sampler, pixels)
    }

    pub(super) fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.bindings
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: FrameImages,
    ) -> Vec<Option<wgpu::BindGroup>> {
        // Only recycle textures whose old pixels are unused by every draw in this submission.
        let mut reusable = HashMap::<(u32, u32, wgpu::TextureUsages), Vec<Texture>>::new();
        for (asset, texture) in self
            .resident
            .extract_if(|asset, _| !frame.indices.contains_key(asset))
        {
            let size = asset.dimensions();
            reusable
                .entry((size.width, size.height, texture.pixels.usage()))
                .or_default()
                .push(texture);
        }
        let mut groups = Vec::with_capacity(frame.assets.len());
        for asset in frame.assets {
            #[cfg(not(target_arch = "wasm32"))]
            if let TextureSource::Bitmap(DisplayImage::Surface(surface)) = &asset
                && let Some(image) = surface
                    .backing()
                    .and_then(|b| b.downcast_ref::<crate::GpuTextureSurface>())
                && image.device == *device
                && image.dimensions() == surface.dimensions()
            {
                groups.push(Some(self.bind(device, &image.texture)));
                continue;
            }
            let prepared = (|| -> Result<_> {
                let size = asset.dimensions();
                let entry = match self.resident.entry(asset) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        ensure!(
                            size.width != 0
                                && size.height != 0
                                && size.width.max(size.height)
                                    <= device.limits().max_texture_dimension_2d,
                            "invalid GPU image extent {} × {}",
                            size.width,
                            size.height
                        );
                        let extent = wgpu::Extent3d {
                            width: size.width,
                            height: size.height,
                            depth_or_array_layers: 1,
                        };
                        let usage = entry.key().texture_usage();
                        let texture = reusable
                            .get_mut(&(size.width, size.height, usage))
                            .and_then(Vec::pop)
                            .unwrap_or_else(|| {
                                Texture::new(device, &self.bindings, &self.sampler, extent, usage)
                            });
                        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                        if let Some(frame) = entry.key().browser_frame()
                            && self.browser_upload.upload(queue, &texture.pixels, frame)
                        {
                            return Ok(entry.insert(texture).group.clone());
                        }
                        queue.write_texture(
                            texture.pixels.as_image_copy(),
                            &entry.key().pixels()?,
                            wgpu::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(size.width * 4),
                                rows_per_image: None,
                            },
                            extent,
                        );
                        entry.insert(texture)
                    }
                };
                Ok(entry.group.clone())
            })();
            groups.push(match prepared {
                Ok(group) => Some(group),
                Err(error) => {
                    log::warn!("preparing GPU image: {error:#}");
                    None
                }
            });
        }
        groups
    }
}
