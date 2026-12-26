use super::Renderer;
use wgpu::Texture;

/// Per-renderer limits on resources kept between frames, in bytes.
/// A frame can use more while encoding. None leaves normal eviction in charge,
/// and zero disables reuse for the category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuCacheBudget {
    /// Uploaded bitmaps and color images.
    pub image_bytes: Option<u64>,
    /// Glyph, platform text and SVG atlas pages. Defaults to 4 MiB.
    pub mask_bytes: Option<u64>,
    /// Shared by layers, custom canvases, backdrop scratch and offscreen outputs.
    pub target_bytes: Option<u64>,
    /// Combined quad and gradient stop buffers.
    pub buffer_bytes: Option<u64>,
}

impl Default for GpuCacheBudget {
    fn default() -> Self {
        Self {
            image_bytes: None,
            mask_bytes: Some(4 * 1024 * 1024),
            target_bytes: None,
            buffer_bytes: None,
        }
    }
}

/// Retained textures, counted at their allocated dimensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuTextureStats {
    /// Number of textures.
    pub count: usize,
    /// Estimated payload size before driver alignment or compression.
    pub bytes: u64,
}

impl GpuTextureStats {
    pub(super) fn add(&mut self, texture: &Texture) {
        self.count += 1;
        self.bytes += texture_bytes(texture);
    }
}

/// Renderer-held resources. Excludes application textures, swapchains, pipelines,
/// in-flight commands and driver overhead. Published images can outlive the cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuCacheStats {
    /// Uploaded images, excluding directly sampled GPU surfaces.
    pub images: GpuTextureStats,
    /// Single-channel atlas pages.
    pub masks: GpuTextureStats,
    /// Cached glyph keys, including glyphs without ink.
    pub glyph_entries: usize,
    /// Intermediate layers and retained subtree captures.
    pub layers: GpuTextureStats,
    /// Local GPU canvas targets.
    pub canvases: GpuTextureStats,
    /// Background snapshots and blur scratch textures.
    pub backdrop: GpuTextureStats,
    /// Reusable offscreen frame slots.
    pub outputs: GpuTextureStats,
    /// Combined capacity of quad and gradient stop buffers.
    pub buffer_bytes: u64,
}

impl GpuCacheStats {
    /// Estimated texture and buffer payload retained by this renderer.
    pub fn total_bytes(&self) -> u64 {
        self.images.bytes
            + self.masks.bytes
            + self.layers.bytes
            + self.canvases.bytes
            + self.backdrop.bytes
            + self.outputs.bytes
            + self.buffer_bytes
    }
}

impl Renderer {
    /// Returns a snapshot without waiting for GPU work to complete.
    pub fn cache_stats(&self) -> GpuCacheStats {
        let (masks, glyph_entries) = self.masks.stats();
        let mut stats = GpuCacheStats {
            images: self.images.stats(),
            masks,
            glyph_entries,
            buffer_bytes: self.buffer_bytes(),
            ..Default::default()
        };
        for layer in &self.layers {
            stats.layers.add(&layer.texture);
        }
        for canvas in &self.canvas_targets {
            stats.canvases.add(&canvas.layer.texture);
        }
        if let Some(layer) = &self.backdrop_snapshot {
            stats.backdrop.add(&layer.texture);
        }
        if let Some(rows) = self
            .backdrop
            .as_ref()
            .and_then(|filter| filter.rows_texture())
        {
            stats.backdrop.add(rows);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            stats.outputs = self.outputs.stats();
        }
        stats
    }

    /// Applies retention limits immediately and after subsequent frames.
    pub fn set_cache_budget(&mut self, budget: GpuCacheBudget) {
        self.cache_budget = budget;
        self.enforce_cache_budget();
    }

    /// Drops cached textures and draw buffers without changing the budget or
    /// invalidating published images and already encoded commands.
    pub fn trim_cache(&mut self) {
        self.images.trim(0);
        self.masks = Default::default();
        self.trim_targets(0);
        self.buffers = None;
    }

    fn buffer_bytes(&self) -> u64 {
        self.buffers
            .as_ref()
            .map_or(0, |b| b.quads.size() + b.stops.size())
    }

    pub(super) fn enforce_cache_budget(&mut self) {
        let budget = self.cache_budget;
        self.masks.trim(budget.mask_bytes.unwrap_or(u64::MAX));
        if let Some(bytes) = budget.image_bytes {
            self.images.trim(bytes);
        }
        if let Some(bytes) = budget.target_bytes {
            self.trim_targets(bytes);
        }
        if let Some(bytes) = budget.buffer_bytes
            && self.buffer_bytes() > bytes
        {
            self.buffers = None;
        }
    }

    pub(super) fn trim_targets(&mut self, mut remaining: u64) {
        // Layer and canvas slots are indexed by depth and paint order.
        let layers = self
            .layers
            .iter()
            .take_while(|layer| reserve(&mut remaining, &layer.texture))
            .count();
        self.layers.truncate(layers);
        let canvases = self
            .canvas_targets
            .iter()
            .take_while(|canvas| reserve(&mut remaining, &canvas.layer.texture))
            .count();
        self.canvas_targets.truncate(canvases);
        if let Some(layer) = &self.backdrop_snapshot
            && !reserve(&mut remaining, &layer.texture)
        {
            self.backdrop_snapshot = None;
        }
        if let Some(filter) = &mut self.backdrop
            && let Some(rows) = filter.rows_texture()
            && !reserve(&mut remaining, rows)
        {
            filter.clear_rows();
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.outputs.trim(remaining);
    }
}

pub(super) fn reserve(remaining: &mut u64, texture: &Texture) -> bool {
    let bytes = texture_bytes(texture);
    if bytes > *remaining {
        return false;
    }
    *remaining -= bytes;
    true
}

// All cached targets and uploads are single-sampled, uncompressed 2D textures.
fn texture_bytes(texture: &Texture) -> u64 {
    let bytes_per_pixel = match texture.format() {
        wgpu::TextureFormat::Rg32Uint => 8,
        _ => 4,
    };
    u64::from(texture.width()) * u64::from(texture.height()) * bytes_per_pixel
}
