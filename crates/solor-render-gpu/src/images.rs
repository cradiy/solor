use anyhow::{Result, ensure};
use solor::{
    DisplayImage, ImageSurface,
    raster::{
        Clip, DeviceSize,
        svg::{PreparedSvg, SVG_CACHE_PIXELS, SvgRaster, SvgRegion},
    },
};
use std::collections::{HashMap, VecDeque, hash_map::Entry};

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod browser_upload;

pub(super) struct ImageParams {
    pub fit: [f32; 4],
    pub source: [f32; 4],
    pub sampling: f32,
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
            sampling: f32::from(image.sampling() == solor::ImageSampling::Nearest),
        }))
    }

    // At large magnifications, subtracting the image origin can lose entire screen pixels.
    // Anchor nearest sampling at the far edge of the first visible texel on each axis.
    pub fn for_quad(mut self, at: solor::layout::Origin, size: solor::layout::Size) -> Self {
        let [w, h] = [size.width.get(), size.height.get()];
        let [x, y, fw, fh] = self.fit;
        let covers_quad = x <= 0. && y <= 0. && fw + x >= w && fh + y >= h;
        if self.sampling == 0. || fw.max(fh) * f32::EPSILON < 1. || !covers_quad {
            return self;
        }
        for (i, origin) in [at.x.get(), at.y.get()].into_iter().enumerate() {
            let count = f64::from(self.source[i + 2] - self.source[i]);
            let pitch = f64::from(self.fit[i + 2]) / count;
            let start = f64::from(origin) + f64::from(self.fit[i]);
            let skip = (-start / pitch).floor().max(0.);
            self.source[i] += skip as f32;
            self.fit[i] = (start + (skip + 1.) * pitch) as f32;
            self.fit[i + 2] = pitch as f32;
        }
        self.sampling = 2.;
        self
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
    let [width, height, factor] = [size.width as f32, size.height as f32, scale.0 as f32];
    let bounds = super::clip_to_logical(clip, width / factor, height / factor);
    for (at, extent, src) in batch.instances(origin, scale) {
        if !super::intersects_bounds(at, extent, bounds) {
            continue;
        }
        let [w, h] = [extent.width.get(), extent.height.get()];
        let params = ImageParams {
            fit: [0., 0., w, h],
            source: [
                src.left as f32,
                src.top as f32,
                src.right as f32,
                src.bottom as f32,
            ],
            sampling,
        }
        .for_quad(at, extent);
        quads.push([
            [at.x.get(), at.y.get(), w, h],
            [0.; 4],
            bounds,
            params.fit,
            [width, height, factor, params.sampling],
            params.source,
        ]);
    }
}

/// A shared bind group layout and clamped sampler for Solor images.
pub struct ImageSampler {
    device: wgpu::Device,
    queue: wgpu::Queue,
    bindings: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

/// A filterable 2D image that retains its source snapshot independently of the sampler.
#[derive(Clone)]
pub struct ImageTexture {
    view: wgpu::TextureView,
    owner: Option<std::sync::Arc<dyn ImageSurface>>,
}

impl ImageTexture {
    /// Uploads a bitmap once or shares a GPU surface on the same device.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: impl Into<DisplayImage>,
    ) -> Result<Self> {
        let (view, owner) = match image.into() {
            DisplayImage::Surface(surface) => {
                let (view, _image) = surface_view(device, surface.as_ref())
                    .ok_or_else(|| anyhow::anyhow!("expected a GPU image on the same device"))?;
                #[cfg(target_os = "windows")]
                if let Some(lease) = &_image.video_lease {
                    lease.pin();
                }
                (view, Some(surface))
            }
            image @ DisplayImage::Bitmap(_) => {
                let source = TextureSource::Bitmap(image);
                let texture =
                    Texture::allocate(device, source.extent(device)?, source.texture_usage());
                source.upload(queue, &texture, &PreparedSvg::default())?;
                (texture.create_view(&Default::default()), None)
            }
        };
        Ok(Self { view, owner })
    }

    /// Keep the image alive while sampling this view so the source cannot recycle it.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

/// A binding that keeps its source snapshot valid across subsequent frames.
#[derive(Clone)]
pub struct SampledImage {
    group: wgpu::BindGroup,
    _owner: Option<std::sync::Arc<dyn ImageSurface>>,
}

impl SampledImage {
    /// Bind this group while the sampled image is alive.
    pub fn group(&self) -> &wgpu::BindGroup {
        &self.group
    }
}

pub(super) struct Images {
    pub(super) prepared: PreparedSvg,
    activity: super::cache::Activity,
    sampler: ImageSampler,
    resident: HashMap<TextureSource, Texture>,
    recent_svgs: VecDeque<(SvgRaster, Texture)>,
    crops: PreviewCrops,
    recent_bitmaps: VecDeque<(solor::WeakImageAsset, Texture)>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    browser_upload: browser_upload::BrowserUpload,
}

#[derive(Default)]
struct PreviewCrops {
    current: Option<SvgRaster>,
    previous: Option<SvgRaster>,
    reversals: u8,
}

impl PreviewCrops {
    // A single reversal is common while panning. Keep the other crop's pixels
    // only when two keys alternate (A, B, A, B), within the hidden image budget.
    fn track(&mut self, next: Option<SvgRaster>) -> Option<&SvgRaster> {
        if next != self.current {
            self.reversals = if next.is_some() && next == self.previous {
                self.reversals.saturating_add(1)
            } else {
                0
            };
            self.previous = next.as_ref().and(self.current.take());
            self.current = next;
        }
        self.previous.as_ref().filter(|_| self.reversals >= 2)
    }
}

struct Texture {
    external: bool,
    pixels: wgpu::Texture,
    group: wgpu::BindGroup,
}

impl Texture {
    fn new(sampler: &ImageSampler, extent: wgpu::Extent3d, usage: wgpu::TextureUsages) -> Self {
        let pixels = Self::allocate(&sampler.device, extent, usage);
        let group = sampler.bind(&pixels);
        Texture {
            pixels,
            group,
            external: false,
        }
    }

    fn allocate(
        device: &wgpu::Device,
        extent: wgpu::Extent3d,
        usage: wgpu::TextureUsages,
    ) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Solor image"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        })
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum TextureSource {
    Bitmap(DisplayImage),
    Svg(SvgRaster),
}

impl TextureSource {
    fn upload(
        &self,
        queue: &wgpu::Queue,
        pixels: &wgpu::Texture,
        prepared: &PreparedSvg,
    ) -> Result<()> {
        let upload = |data: &[u8]| {
            queue.write_texture(
                pixels.as_image_copy(),
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pixels.width() * 4),
                    rows_per_image: None,
                },
                pixels.size(),
            );
        };
        match self {
            Self::Bitmap(asset) => upload(bytemuck::cast_slice(asset.readback()?.pixels())),
            Self::Svg(region) => upload(&prepared.resolve(region, false)?),
        }
        Ok(())
    }

    fn dimensions(&self) -> DeviceSize {
        match self {
            Self::Bitmap(asset) => asset.dimensions(),
            Self::Svg(region) => region.size(),
        }
    }

    fn extent(&self, device: &wgpu::Device) -> Result<wgpu::Extent3d> {
        let size = self.dimensions();
        ensure!(
            size.width != 0
                && size.height != 0
                && size.width.max(size.height) <= device.limits().max_texture_dimension_2d,
            "invalid GPU image extent {} × {}",
            size.width,
            size.height
        );
        Ok(wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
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
    pub(super) preview_crop: Option<SvgRaster>,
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

impl ImageSampler {
    pub(super) fn create_parts(
        device: &wgpu::Device,
        sampling: solor::ImageSampling,
    ) -> (wgpu::BindGroupLayout, wgpu::Sampler) {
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
        let filter = match sampling {
            solor::ImageSampling::Nearest => wgpu::FilterMode::Nearest,
            solor::ImageSampling::Linear => wgpu::FilterMode::Linear,
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: filter,
            min_filter: filter,
            ..Default::default()
        });
        (bindings, sampler)
    }

    pub(super) fn from_parts(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bindings: wgpu::BindGroupLayout,
        sampler: wgpu::Sampler,
    ) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            bindings,
            sampler,
        }
    }

    /// Creates a sampler shared across images on one device.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, sampling: solor::ImageSampling) -> Self {
        let (bindings, sampler) = Self::create_parts(device, sampling);
        Self::from_parts(device, queue, bindings, sampler)
    }

    /// Fragment bindings 0 and 1 are a filterable 2D texture and its sampler.
    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.bindings
    }

    /// Uploads a bitmap once or binds a GPU surface on the same device directly.
    pub fn prepare(&self, image: impl Into<DisplayImage>) -> Result<SampledImage> {
        let image = ImageTexture::new(&self.device, &self.queue, image)?;
        Ok(SampledImage {
            group: self.bind_view(image.view()),
            _owner: image.owner,
        })
    }

    fn bind(&self, pixels: &wgpu::Texture) -> wgpu::BindGroup {
        self.bind_view(&pixels.create_view(&Default::default()))
    }

    fn bind_view(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Solor image"),
            layout: &self.bindings,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
}

fn surface_view<'a>(
    device: &wgpu::Device,
    surface: &'a dyn ImageSurface,
) -> Option<(wgpu::TextureView, &'a crate::GpuTextureSurface)> {
    let image = surface
        .backing()?
        .downcast_ref::<crate::GpuTextureSurface>()?;
    if image.dimensions() != surface.dimensions() {
        return None;
    }
    Some((image.view_on(device)?, image))
}

impl super::Renderer {
    pub(super) fn svg_cache_pixels(&self, mask: bool) -> u64 {
        // Even a single visible row can belong to a very large SVG. Bound the
        // temporary RGBA raster as well as the resident texture or mask.
        let budget = if mask {
            self.cache_budget.mask_bytes
        } else {
            self.cache_budget.image_bytes.map(|bytes| bytes / 4)
        };
        budget.unwrap_or(SVG_CACHE_PIXELS).min(SVG_CACHE_PIXELS)
    }
}

impl Images {
    pub(super) fn has_svg(&self, raster: &SvgRaster) -> bool {
        self.resident
            .contains_key(&TextureSource::Svg(raster.clone()))
            || self.recent_svgs.iter().any(|(key, _)| key == raster)
    }

    pub(super) fn reuse_preview(&self, region: &mut SvgRegion, visible: Clip) {
        if let Some(current) = &self.crops.current
            && region.reuse_preview(current, visible)
        {
            return;
        }
        if let Some(previous) = &self.crops.previous {
            region.reuse_preview(previous, visible);
        }
    }

    pub(super) fn stats(&self) -> super::GpuTextureStats {
        let mut stats = self.activity.stats();
        for texture in self
            .resident
            .values()
            .chain(self.recent_svgs.iter().map(|(_, t)| t))
            .chain(self.recent_bitmaps.iter().map(|(_, t)| t))
        {
            stats.add(&texture.pixels);
        }
        stats
    }

    pub(super) fn clear_hidden_bitmaps(&mut self) {
        self.recent_bitmaps.clear();
        self.recent_bitmaps.shrink_to_fit();
    }

    pub(super) fn trim_idle(&mut self) {
        self.clear_hidden_bitmaps();
        self.recent_svgs.clear();
        self.crops = PreviewCrops::default();
        self.recent_svgs.shrink_to_fit();
        self.resident.shrink_to_fit();
    }

    pub(super) fn trim(&mut self, mut remaining: u64) {
        self.resident
            .retain(|_, texture| super::cache::reserve(&mut remaining, &texture.pixels));
        self.recent_bitmaps
            .retain(|(_, texture)| super::cache::reserve(&mut remaining, &texture.pixels));
        self.recent_svgs
            .retain(|(_, texture)| super::cache::reserve(&mut remaining, &texture.pixels));
    }

    pub(super) fn with_parts(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bindings: wgpu::BindGroupLayout,
        sampler: wgpu::Sampler,
    ) -> Self {
        Self {
            sampler: ImageSampler::from_parts(device, queue, bindings, sampler),
            prepared: Default::default(),
            activity: Default::default(),
            resident: HashMap::new(),
            recent_svgs: VecDeque::new(),
            crops: PreviewCrops::default(),
            recent_bitmaps: VecDeque::new(),
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            browser_upload: Default::default(),
        }
    }

    pub(super) fn bind(&self, pixels: &wgpu::Texture) -> wgpu::BindGroup {
        self.sampler.bind(pixels)
    }

    pub(super) fn prepare(
        &mut self,
        frame: FrameImages,
        size: DeviceSize,
        budget: Option<u64>,
        encoder: Option<&wgpu::CommandEncoder>,
        preserve_unused: bool,
    ) -> Vec<Option<wgpu::BindGroup>> {
        const RECENT_COUNT: usize = 128;
        // Allow up to half a viewport of hidden RGBA artwork, capped at 8 MiB.
        let pixels = u64::from(size.width) * u64::from(size.height);
        let recent_bytes = pixels.saturating_mul(2).min(8 * 1024 * 1024);
        let external = encoder.is_some();
        let device = &self.sampler.device;
        let queue = &self.sampler.queue;
        // Queue writes run before all commands in a submission. An external
        // encoder may still reference every resident texture from the last draw.
        // When a cached layer skipped recording its subtree, keep resident textures
        // warm so ending the transition does not force full image re-uploads.
        let mut reusable = HashMap::<(u32, u32, wgpu::TextureUsages), Vec<Texture>>::new();
        let mut recycle = |texture: Texture| {
            if !texture.external {
                let pixels = &texture.pixels;
                reusable
                    .entry((pixels.width(), pixels.height(), pixels.usage()))
                    .or_default()
                    .push(texture);
            }
        };
        let mut spare = budget.map_or(0, |bytes| {
            frame.assets.iter().fold(bytes, |bytes, asset| {
                let size = asset.dimensions();
                let pixels = u64::from(size.width) * u64::from(size.height);
                bytes.saturating_sub(pixels.saturating_mul(4))
            })
        });
        let returning = self.crops.track(frame.preview_crop).filter(|region| {
            let size = region.size();
            budget.is_none() || u64::from(size.width) * u64::from(size.height) * 4 <= spare
        });
        if !preserve_unused {
            // Give newly hidden SVGs priority when reversing a scroll.
            let mut remaining = recent_bytes;
            let mut slots = RECENT_COUNT;
            let mut bitmap_slots = RECENT_COUNT;
            for (asset, texture) in self
                .resident
                .extract_if(|asset, _| !frame.indices.contains_key(asset))
            {
                if let TextureSource::Svg(region) = &asset
                    && slots > 0
                    && (region.reusable() || returning == Some(region))
                    && super::cache::reserve(&mut remaining, &texture.pixels)
                {
                    slots -= 1;
                    self.recent_svgs.push_front((region.clone(), texture));
                    continue;
                }
                if spare > 0
                    && bitmap_slots > 0
                    && let TextureSource::Bitmap(DisplayImage::Bitmap(bitmap)) = asset
                {
                    bitmap_slots -= 1;
                    self.recent_bitmaps
                        .push_front((bitmap.downgrade(), texture));
                    continue;
                }
                recycle(texture);
            }
        }
        // Promote returning images before recycling any texture for new uploads.
        let mut slots = RECENT_COUNT;
        for _ in 0..self.recent_bitmaps.len() {
            let (weak, texture) = self.recent_bitmaps.pop_front().unwrap();
            if let Some(bitmap) = weak.upgrade() {
                let key = TextureSource::Bitmap(DisplayImage::Bitmap(bitmap));
                if frame.indices.contains_key(&key) {
                    self.resident.insert(key, texture);
                    continue;
                }
                if slots > 0 && super::cache::reserve(&mut spare, &texture.pixels) {
                    slots -= 1;
                    self.recent_bitmaps.push_back((weak, texture));
                    continue;
                }
            }
            recycle(texture);
        }
        let mut groups = Vec::with_capacity(frame.assets.len());
        for asset in frame.assets {
            if let TextureSource::Bitmap(DisplayImage::Surface(surface)) = &asset
                && let Some((view, _image)) = surface_view(device, surface.as_ref())
            {
                #[cfg(target_os = "windows")]
                if let (Some(encoder), Some(lease)) = (encoder, &_image.video_lease) {
                    // The caller may drop the frame long before submitting this encoder.
                    let lease = lease.clone();
                    encoder.on_submitted_work_done(move || drop(lease));
                }
                groups.push(Some(self.sampler.bind_view(&view)));
                continue;
            }
            let prepared = (|| -> Result<_> {
                let entry = match self.resident.entry(asset) {
                    Entry::Occupied(entry) => {
                        self.activity.hits += 1;
                        entry.into_mut()
                    }
                    Entry::Vacant(entry) => {
                        if let TextureSource::Svg(region) = entry.key()
                            && let Some(index) =
                                self.recent_svgs.iter().position(|(key, _)| key == region)
                            && let Some((_, mut texture)) = self.recent_svgs.remove(index)
                        {
                            self.activity.hits += 1;
                            texture.external |= external;
                            return Ok(entry.insert(texture).group.clone());
                        }
                        self.activity.misses += 1;
                        let extent = entry.key().extent(device)?;
                        let usage = entry.key().texture_usage();
                        let mut texture = reusable
                            .get_mut(&(extent.width, extent.height, usage))
                            .and_then(Vec::pop)
                            .unwrap_or_else(|| {
                                self.activity.allocations += 1;
                                Texture::new(&self.sampler, extent, usage)
                            });
                        texture.external = external;
                        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                        if let Some(frame) = entry.key().browser_frame()
                            && self.browser_upload.upload(queue, &texture.pixels, frame)
                        {
                            return Ok(entry.insert(texture).group.clone());
                        }
                        entry.key().upload(queue, &texture.pixels, &self.prepared)?;
                        entry.insert(texture)
                    }
                };
                entry.external |= external;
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
        let mut remaining = recent_bytes;
        self.recent_svgs.truncate(RECENT_COUNT);
        self.recent_svgs.retain(|(region, texture)| {
            (region.reusable() || returning == Some(region))
                && super::cache::reserve(&mut remaining, &texture.pixels)
        });
        groups
    }
}
