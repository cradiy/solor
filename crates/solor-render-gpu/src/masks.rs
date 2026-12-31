use solor::{
    layout::Origin,
    raster::{
        Clip, DeviceSize, RasterScale,
        glyphs::{GlyphContent, GlyphKey, GlyphMask},
        svg::{SvgRaster, SvgRegion},
    },
    text::PlatformTextRaster,
};
use std::{
    collections::{HashMap, VecDeque},
    io::{Error, Result},
};

const PAGE_SIDE: u32 = 512;

#[derive(Clone, Copy)]
pub(super) struct Tile {
    pub page: usize,
    pub uv: [u32; 2],
    pub size: [u32; 2],
    pub offset: [i32; 2],
    pub color: bool,
}

struct Page {
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
    x: u32,
    y: u32,
    row_height: u32,
    tile_count: usize,
}

impl Page {
    fn write(
        &self,
        queue: &wgpu::Queue,
        uv: [u32; 2],
        size: DeviceSize,
        stride: u32,
        pixels: &[u8],
    ) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: uv[0],
                    y: uv[1],
                    z: 0,
                },
                ..self.texture.as_image_copy()
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
        );
    }

    fn allocate(&mut self, width: u32, height: u32) -> Option<[u32; 2]> {
        if width > self.texture.width() {
            return None;
        }
        let (x, y) = if self.x + width > self.texture.width() {
            (0, self.y + self.row_height)
        } else {
            (self.x, self.y)
        };
        if y + height > self.texture.height() {
            return None;
        }
        self.row_height = if y == self.y {
            self.row_height.max(height)
        } else {
            height
        };
        self.x = x + width;
        self.y = y;
        Some([x, y])
    }
}

pub(super) struct Atlas {
    entries: HashMap<GlyphKey, Option<Tile>>,
    svgs: HashMap<SvgRaster, Tile>,
    preview: Option<SvgRaster>,
    platform_text: HashMap<TextKey, Vec<(Clip, Tile)>>,
    storage: Pages,
    color_storage: Pages,
    scratch: GlyphMask,
}

impl Default for Atlas {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            svgs: HashMap::new(),
            preview: None,
            platform_text: HashMap::new(),
            storage: Pages::new(wgpu::TextureFormat::R8Unorm),
            color_storage: Pages::new(wgpu::TextureFormat::Rgba8Unorm),
            scratch: GlyphMask::default(),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
struct TextKey {
    raster: PlatformTextRaster,
    origin: [u32; 2],
    scale: u64,
    clip: Clip,
}

struct Pages {
    format: wgpu::TextureFormat,
    activity: super::cache::Activity,
    pages: VecDeque<Page>,
    pending: UploadRegion,
    first_page: usize,
    bytes: u64,
}

impl Pages {
    fn new(format: wgpu::TextureFormat) -> Self {
        Self {
            format,
            activity: super::cache::Activity::default(),
            pages: VecDeque::new(),
            pending: UploadRegion::default(),
            first_page: 0,
            bytes: 0,
        }
    }

    fn bpp(&self) -> u32 {
        match self.format {
            wgpu::TextureFormat::Rgba8Unorm => 4,
            _ => 1,
        }
    }

    fn tile_count(&self) -> usize {
        self.pages.iter().map(|page| page.tile_count).sum()
    }

    fn evict_oldest(&mut self) {
        if let Some(page) = self.pages.pop_front() {
            self.bytes -= u64::from(page.texture.width())
                * u64::from(page.texture.height())
                * u64::from(self.bpp());
            self.first_page += 1;
        }
    }
}

#[derive(Default)]
struct UploadRegion {
    origin: [u32; 2],
    width: u32,
    pixels: Vec<u8>,
}

impl UploadRegion {
    fn append(&mut self, uv: [u32; 2], size: DeviceSize, bpp: u32, pixels: &[u8]) {
        if self.width == 0 {
            self.origin = uv;
        }
        let bpp = bpp as usize;
        let stride = PAGE_SIDE as usize * bpp;
        let left_texels = uv[0] - self.origin[0];
        let left = left_texels as usize * bpp;
        let top = (uv[1] - self.origin[1]) as usize;
        let width_bytes = size.width as usize * bpp;
        let len = stride * (top + size.height as usize);
        if self.pixels.capacity() < len {
            self.pixels
                .reserve_exact(len.next_power_of_two() - self.pixels.len());
        }
        if self.pixels.len() < len {
            self.pixels.resize(len, 0);
        }
        for (dest, src) in self.pixels[top * stride..]
            .chunks_exact_mut(stride)
            .zip(pixels.chunks_exact(width_bytes))
        {
            dest[left..left + width_bytes].copy_from_slice(src);
        }
        self.width = self.width.max(left_texels + size.width);
    }
}

impl Atlas {
    pub(super) fn has_svg(&self, raster: &SvgRaster) -> bool {
        self.svgs.contains_key(raster)
    }

    pub(super) fn flush(&mut self, queue: &wgpu::Queue) {
        self.storage.flush(queue);
        self.color_storage.flush(queue);
    }

    pub(super) fn stats(&self) -> (super::GpuTextureStats, usize) {
        let mut stats = self.storage.activity.stats();
        let color = self.color_storage.activity.stats();
        stats.hits += color.hits;
        stats.misses += color.misses;
        stats.allocations += color.allocations;
        stats.count = self.storage.pages.len() + self.color_storage.pages.len();
        stats.bytes = self.storage.bytes + self.color_storage.bytes;
        (stats, self.entries.len())
    }

    pub(super) fn clear(&mut self) {
        let activity = std::mem::take(&mut self.storage.activity);
        let color_activity = std::mem::take(&mut self.color_storage.activity);
        *self = Self::default();
        self.storage.activity = activity;
        self.color_storage.activity = color_activity;
    }

    pub(super) fn trim_scratch(&mut self) {
        self.scratch = GlyphMask::default();
        if self.storage.pending.width == 0 {
            self.storage.pending.pixels = Vec::new();
        }
        if self.color_storage.pending.width == 0 {
            self.color_storage.pending.pixels = Vec::new();
        }
    }

    pub(super) fn trim_idle(&mut self, budget: u64) {
        self.trim_scratch();
        self.trim(budget);
        self.entries.shrink_to_fit();
        self.svgs.shrink_to_fit();
        self.platform_text.shrink_to_fit();
        self.storage.pages.shrink_to_fit();
        self.color_storage.pages.shrink_to_fit();
    }

    pub(super) fn trim(&mut self, budget: u64) {
        const SCRATCH_BUDGET: u64 = 4 * 1024 * 1024;
        const ENTRY_BUDGET: usize = 16 * 1024;
        if self.scratch.data.capacity() as u64 > SCRATCH_BUDGET {
            self.scratch = GlyphMask::default();
        }
        if self.storage.bytes + self.color_storage.bytes <= budget
            && self.entries.len() + self.svgs.len() + self.platform_text.len() <= ENTRY_BUDGET
        {
            return;
        }
        while (self.storage.bytes + self.color_storage.bytes > budget
            || self.storage.tile_count() + self.color_storage.tile_count() > ENTRY_BUDGET)
            && (!self.storage.pages.is_empty() || !self.color_storage.pages.is_empty())
        {
            let evict_color = if self.storage.pages.is_empty() {
                true
            } else if self.color_storage.pages.is_empty() {
                false
            } else {
                self.color_storage.bytes > self.storage.bytes
            };
            if evict_color {
                self.color_storage.evict_oldest();
            } else {
                self.storage.evict_oldest();
            }
        }
        self.svgs.retain(|_, t| t.page >= self.storage.first_page);
        self.entries.retain(|_, tile| {
            tile.is_some_and(|t| {
                if t.color {
                    t.page >= self.color_storage.first_page
                } else {
                    t.page >= self.storage.first_page
                }
            })
        });
        self.platform_text.retain(|_, masks| {
            masks
                .iter()
                .all(|(_, tile)| tile.page >= self.storage.first_page)
        });
    }

    pub(super) fn group(&self, page: usize) -> &wgpu::BindGroup {
        &self.storage.pages[page - self.storage.first_page].group
    }

    pub(super) fn color_group(&self, page: usize) -> &wgpu::BindGroup {
        &self.color_storage.pages[page - self.color_storage.first_page].group
    }

    pub(super) fn resolve(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &super::images::Images,
        key: GlyphKey,
        rasterize: &mut dyn FnMut(&mut GlyphMask) -> Result<()>,
    ) -> Result<Option<Tile>> {
        if let Some(tile) = self.entries.get(&key) {
            self.storage.activity.hits += 1;
            return Ok(*tile);
        }
        self.storage.activity.misses += 1;
        rasterize(&mut self.scratch)?;
        let p = self.scratch.placement;
        if p.width == 0 || p.height == 0 {
            self.entries.insert(key, None);
            return Ok(None);
        }
        let size = DeviceSize {
            width: p.width,
            height: p.height,
        };
        let storage = match self.scratch.content {
            GlyphContent::Color => &mut self.color_storage,
            _ => &mut self.storage,
        };
        let mut tile = storage.upload(device, queue, images, size, &self.scratch.data)?;
        tile.offset = [p.left, -p.top];
        self.entries.insert(key, Some(tile));
        Ok(Some(tile))
    }

    pub(super) fn reuse_preview(&mut self, region: &mut SvgRegion, visible: Clip) {
        if let Some(key) = &self.preview
            && region.reuse_preview(key, visible)
        {
            return;
        }
        self.preview = Some(region.raster.clone());
    }

    pub(super) fn svg(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &super::images::Images,
        region: SvgRaster,
    ) -> Result<Tile> {
        if let Some(tile) = self.svgs.get(&region) {
            self.storage.activity.hits += 1;
            return Ok(*tile);
        }
        self.storage.activity.misses += 1;
        let tile = self.storage.upload(
            device,
            queue,
            images,
            region.size(),
            &images.prepared.resolve(&region, true)?,
        )?;
        self.svgs.insert(region, tile);
        Ok(tile)
    }

    pub(super) fn platform_text(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &super::images::Images,
        raster: &PlatformTextRaster,
        placement: (Origin, RasterScale, Clip),
    ) -> Result<&[(Clip, Tile)]> {
        use std::collections::hash_map::Entry;

        let (origin, scale, clip) = placement;
        let key = TextKey {
            raster: raster.clone(),
            origin: [origin.x.get().to_bits(), origin.y.get().to_bits()],
            scale: scale.0.to_bits(),
            clip,
        };
        match self.platform_text.entry(key) {
            Entry::Occupied(entry) => {
                self.storage.activity.hits += 1;
                Ok(entry.into_mut())
            }
            Entry::Vacant(entry) => {
                self.storage.activity.misses += 1;
                let mut masks = Vec::new();
                raster.rasterize(origin, scale, clip, &mut |extent, pixels| {
                    if extent.empty() || extent.intersect(clip) != extent {
                        return Err(Error::other("invalid platform text mask bounds"));
                    }
                    let width = extent.right - extent.left;
                    let height = extent.bottom - extent.top;
                    let len = width
                        .checked_mul(height)
                        .and_then(|n| usize::try_from(n).ok());
                    if len != Some(pixels.len()) {
                        return Err(Error::other("invalid platform text mask length"));
                    }
                    let size = DeviceSize {
                        width: u32::try_from(width).map_err(Error::other)?,
                        height: u32::try_from(height).map_err(Error::other)?,
                    };
                    let tile = self.storage.upload(device, queue, images, size, pixels)?;
                    masks.push((extent, tile));
                    Ok(())
                })?;
                if masks.is_empty() {
                    return Ok(&[]);
                }
                Ok(entry.insert(masks))
            }
        }
    }
}

impl Pages {
    fn flush(&mut self, queue: &wgpu::Queue) {
        let bpp = self.bpp();
        let region = &mut self.pending;
        if region.width == 0 {
            return;
        }
        let stride = PAGE_SIDE * bpp;
        let size = DeviceSize {
            width: region.width,
            height: region.pixels.len() as u32 / stride,
        };
        self.pages
            .back()
            .unwrap()
            .write(queue, region.origin, size, stride, &region.pixels);
        region.width = 0;
        region.pixels.clear();
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &super::images::Images,
        size: DeviceSize,
        pixels: &[u8],
    ) -> Result<Tile> {
        let bpp = self.bpp();
        let expected = usize::try_from(size.width)
            .ok()
            .and_then(|w| {
                usize::try_from(size.height)
                    .ok()
                    .and_then(|h| w.checked_mul(h))
            })
            .and_then(|n| n.checked_mul(bpp as usize));
        if expected != Some(pixels.len()) {
            return Err(Error::other("invalid atlas upload buffer length"));
        }
        if size.width.max(size.height) > device.limits().max_texture_dimension_2d {
            return Err(Error::other("mask exceeds GPU texture dimensions"));
        }
        let pos = self
            .pages
            .back_mut()
            .and_then(|page| page.allocate(size.width, size.height));
        // A partial first row has live tiles to its left. Flush before wrapping
        // to x=0 so the upload rectangle never overwrites those older tiles.
        if pos.is_none_or(|uv| uv[0] < self.pending.origin[0]) {
            self.flush(queue);
        }
        let uv = match pos {
            Some(pos) => pos,
            None => {
                let width = size.width.max(PAGE_SIDE);
                let height = size.height.max(PAGE_SIDE);
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(if bpp == 4 {
                        "Solor color glyph atlas"
                    } else {
                        "Solor mask atlas"
                    }),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let group = images.bind(&texture);
                self.activity.allocations += 1;
                self.pages.push_back(Page {
                    texture,
                    group,
                    x: size.width,
                    y: 0,
                    row_height: size.height,
                    tile_count: 0,
                });
                self.bytes += u64::from(width) * u64::from(height) * u64::from(bpp);
                [0, 0]
            }
        };
        let page = self.pages.back_mut().unwrap();
        page.tile_count += 1;
        if page.texture.width() == PAGE_SIDE && page.texture.height() == PAGE_SIDE {
            self.pending.append(uv, size, bpp, pixels);
        } else {
            page.write(queue, uv, size, size.width * bpp, pixels);
        }
        Ok(Tile {
            page: self.first_page + self.pages.len() - 1,
            uv,
            size: [size.width, size.height],
            offset: [0, 0],
            color: bpp == 4,
        })
    }
}
