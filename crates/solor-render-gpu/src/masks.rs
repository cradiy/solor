use solor::{
    layout::Origin,
    raster::{
        Clip, DeviceSize, RasterScale,
        glyphs::{GlyphKey, GlyphMask},
        svg::SvgRaster,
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

#[derive(Default)]
pub(super) struct Atlas {
    entries: HashMap<GlyphKey, Option<Tile>>,
    svgs: HashMap<SvgRaster, Tile>,
    platform_text: HashMap<TextKey, Vec<(Clip, Tile)>>,
    storage: Pages,
    scratch: GlyphMask,
}

#[derive(PartialEq, Eq, Hash)]
struct TextKey {
    raster: PlatformTextRaster,
    origin: [u32; 2],
    scale: u64,
    clip: Clip,
}

#[derive(Default)]
struct Pages {
    activity: super::cache::Activity,
    pages: VecDeque<Page>,
    pending: UploadRow,
    first_page: usize,
    bytes: u64,
}

// Allocations within a shelf are contiguous. Only the tiles added since the
// last flush may be overwritten when a later frame continues the same shelf.
#[derive(Default)]
struct UploadRow {
    origin: [u32; 2],
    width: u32,
    pixels: Vec<u8>,
}

impl UploadRow {
    fn append(&mut self, uv: [u32; 2], size: DeviceSize, pixels: &[u8]) {
        if self.width == 0 {
            self.origin = uv;
        }
        let stride = PAGE_SIDE as usize;
        let start = self.width as usize;
        let width = size.width as usize;
        let len = stride * size.height as usize;
        if self.pixels.len() < len {
            self.pixels.resize(len, 0);
        }
        for (dest, src) in self
            .pixels
            .chunks_exact_mut(stride)
            .zip(pixels.chunks_exact(width))
        {
            dest[start..start + width].copy_from_slice(src);
        }
        self.width += size.width;
    }
}

impl Atlas {
    pub(super) fn flush(&mut self, queue: &wgpu::Queue) {
        self.storage.flush(queue);
    }

    pub(super) fn stats(&self) -> (super::GpuTextureStats, usize) {
        (
            super::GpuTextureStats {
                count: self.storage.pages.len(),
                bytes: self.storage.bytes,
                ..self.storage.activity.stats()
            },
            self.entries.len(),
        )
    }

    pub(super) fn clear(&mut self) {
        let activity = std::mem::take(&mut self.storage.activity);
        *self = Self::default();
        self.storage.activity = activity;
    }

    pub(super) fn trim(&mut self, budget: u64) {
        const SCRATCH_BUDGET: u64 = 4 * 1024 * 1024;
        const ENTRY_BUDGET: usize = 16 * 1024;
        if self.scratch.data.capacity() as u64 > SCRATCH_BUDGET {
            self.scratch = GlyphMask::default();
        }
        if self.storage.bytes <= budget
            && self.entries.len() + self.svgs.len() + self.platform_text.len() <= ENTRY_BUDGET
        {
            return;
        }
        let mut count: usize = self.storage.pages.iter().map(|page| page.tile_count).sum();
        while self.storage.bytes > budget || count > ENTRY_BUDGET {
            let page = self.storage.pages.pop_front().unwrap();
            self.storage.bytes -=
                u64::from(page.texture.width()) * u64::from(page.texture.height());
            count -= page.tile_count;
            self.storage.first_page += 1;
        }
        self.svgs.retain(|_, t| t.page >= self.storage.first_page);
        self.entries
            .retain(|_, tile| tile.is_some_and(|t| t.page >= self.storage.first_page));
        self.platform_text.retain(|_, masks| {
            masks
                .iter()
                .all(|(_, tile)| tile.page >= self.storage.first_page)
        });
    }

    pub(super) fn group(&self, page: usize) -> &wgpu::BindGroup {
        &self.storage.pages[page - self.storage.first_page].group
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
        let mut tile = self.storage.upload(
            device,
            queue,
            images,
            DeviceSize {
                width: p.width,
                height: p.height,
            },
            &self.scratch.data,
        )?;
        tile.offset = [p.left, -p.top];
        self.entries.insert(key, Some(tile));
        Ok(Some(tile))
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
        let tile = self
            .storage
            .upload(device, queue, images, region.size(), &region.mask()?)?;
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
        let row = &mut self.pending;
        if row.width == 0 {
            return;
        }
        let size = DeviceSize {
            width: row.width,
            height: row.pixels.len() as u32 / PAGE_SIDE,
        };
        self.pages
            .back()
            .unwrap()
            .write(queue, row.origin, size, PAGE_SIDE, &row.pixels);
        row.width = 0;
        row.pixels.clear();
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &super::images::Images,
        size: DeviceSize,
        pixels: &[u8],
    ) -> Result<Tile> {
        if size.width.max(size.height) > device.limits().max_texture_dimension_2d {
            return Err(Error::other("mask exceeds GPU texture dimensions"));
        }
        let pos = self
            .pages
            .back_mut()
            .and_then(|page| page.allocate(size.width, size.height));
        if pos.is_none_or(|uv| uv[1] != self.pending.origin[1]) {
            self.flush(queue);
        }
        let uv = match pos {
            Some(pos) => pos,
            None => {
                let width = size.width.max(PAGE_SIDE);
                let height = size.height.max(PAGE_SIDE);
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Solor mask atlas"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::R8Unorm,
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
                self.bytes += u64::from(width) * u64::from(height);
                [0, 0]
            }
        };
        let page = self.pages.back_mut().unwrap();
        page.tile_count += 1;
        if page.texture.width() == PAGE_SIDE && page.texture.height() == PAGE_SIDE {
            self.pending.append(uv, size, pixels);
        } else {
            page.write(queue, uv, size, size.width, pixels);
        }
        Ok(Tile {
            page: self.first_page + self.pages.len() - 1,
            uv,
            size: [size.width, size.height],
            offset: [0, 0],
        })
    }
}
