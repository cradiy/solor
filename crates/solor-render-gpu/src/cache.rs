use super::Renderer;
use wgpu::Texture;

/// Per-renderer limits on resources kept between frames, in bytes.
/// A frame can use more while encoding. None leaves normal eviction in charge,
/// and zero disables reuse for the category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuCacheBudget {
    /// Uploaded bitmaps and color images. With an explicit limit, spare bytes
    /// can keep recently hidden, still-live bitmaps ready for reuse.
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

/// Current residency and cumulative activity over the renderer's lifetime.
/// Hits and misses count content lookups during encoding, including attempts
/// that fail. Scratch targets have no content lookups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuTextureStats {
    /// Number of textures.
    pub count: usize,
    /// Estimated payload size before driver alignment or compression.
    pub bytes: u64,
    /// Lookups that reused the requested content without updating it.
    pub hits: u64,
    /// Lookups requiring fresh content, including partial repaints.
    pub misses: u64,
    /// Textures created, including replacements after resize or eviction.
    pub allocations: u64,
}

impl GpuTextureStats {
    /// Fraction of content lookups served from cache, or None before any lookup.
    pub fn hit_rate(&self) -> Option<f64> {
        match self.hits + self.misses {
            0 => None,
            total => Some(self.hits as f64 / total as f64),
        }
    }

    /// Textures released by this cache. Other owners may still hold them.
    pub fn evictions(&self) -> u64 {
        self.allocations.saturating_sub(self.count as u64)
    }

    pub(super) fn add(&mut self, texture: &Texture) {
        self.count += 1;
        self.bytes += texture_bytes(texture);
    }
}

#[derive(Default)]
pub(super) struct Activity {
    pub hits: u64,
    pub misses: u64,
    pub allocations: u64,
}

impl Activity {
    pub fn stats(&self) -> GpuTextureStats {
        GpuTextureStats {
            hits: self.hits,
            misses: self.misses,
            allocations: self.allocations,
            ..Default::default()
        }
    }
}

/// Renderer-held resources. Excludes application textures, swapchains, pipelines,
/// in-flight commands and driver overhead. Published images can outlive the cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuCacheStats {
    /// One lookup per distinct upload source per frame. Directly sampled
    /// GPU surfaces bypass the cache.
    pub images: GpuTextureStats,
    /// Single-channel atlas pages. Lookups count glyph, SVG and platform text keys.
    pub masks: GpuTextureStats,
    /// Cached glyph keys, including glyphs without ink.
    pub glyph_entries: usize,
    /// Intermediate layers. Only cacheable subtree captures perform lookups.
    pub layers: GpuTextureStats,
    /// Local GPU canvas targets. Only revisioned canvases perform lookups.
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
            layers: self.layer_activity.stats(),
            canvases: self.canvas_activity.stats(),
            buffer_bytes: self.buffer_bytes(),
            outputs: self.outputs.stats(),
            backdrop: GpuTextureStats {
                allocations: self.snapshot_allocations,
                ..Default::default()
            },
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
        if let Some(filter) = &self.backdrop {
            stats.backdrop.allocations += filter.row_allocations;
            if let Some(rows) = filter.rows_texture() {
                stats.backdrop.add(rows);
            }
        }
        stats
    }

    /// Applies retention limits immediately and after subsequent frames.
    pub fn set_cache_budget(&mut self, budget: GpuCacheBudget) {
        if budget.image_bytes.is_none() {
            self.images.clear_hidden_bitmaps();
        }
        self.cache_budget = budget;
        self.enforce_cache_budget();
    }

    /// Drops cached textures and draw buffers without changing the budget or
    /// invalidating published images and already encoded commands.
    pub fn trim_cache(&mut self) {
        self.images.trim(0);
        self.files.clear();
        self.masks.clear();
        self.rasterizer.clear_cache();
        self.trim_targets(0);
        self.buffers = None;
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    /// Drops transient offscreen targets, CPU decode/outline caches, oversized upload buffers,
    /// and excess glyph atlas pages after a visible window goes idle, while keeping visible
    /// GPU image textures and active revisioned canvases warm.
    pub fn trim_idle_targets(&mut self) {
        self.images.trim_idle();
        self.files.clear();
        self.rasterizer.clear_cache();
        self.layers.clear();
        self.layers.shrink_to_fit();
        self.canvas_targets.shrink_to_fit();
        self.backdrop_snapshot = None;
        if let Some(filter) = &mut self.backdrop {
            filter.clear_rows();
        }
        self.outputs.trim(0);
        const IDLE_MASK_LIMIT: u64 = 512 * 1024;
        self.masks.trim_idle(IDLE_MASK_LIMIT);
        const IDLE_BUFFER_LIMIT: u64 = 64 * 1024;
        if self.buffer_bytes() > IDLE_BUFFER_LIMIT {
            self.buffers = None;
        }
        let _ = self.device.poll(wgpu::PollType::Poll);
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
