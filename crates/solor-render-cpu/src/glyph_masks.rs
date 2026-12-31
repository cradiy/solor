//! A FIFO of rasterized glyph masks and color glyphs keyed by face, device size, glyph and vertical subpixel position.
use std::collections::{HashMap, VecDeque};
use std::io::Result;

use solor::raster::glyphs::{GlyphKey, GlyphMask as Image};

/// FIFO cache bounded by entry count and allocated mask bytes.
pub struct GlyphMasks {
    entries: VecDeque<(GlyphKey, Image)>,
    positions: HashMap<GlyphKey, usize>,
    first: usize,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    /// Number of lookups served from the cache.
    pub hits: usize,
    /// Number of lookups requiring rasterization.
    pub misses: usize,
}

impl GlyphMasks {
    /// Creates an empty cache with the supplied budgets.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            positions: HashMap::new(),
            first: 0,
            bytes: 0,
            max_entries,
            max_bytes,
            hits: 0,
            misses: 0,
        }
    }

    /// Releases cached masks and their backing storage.
    pub fn release(&mut self) {
        self.entries = VecDeque::new();
        self.positions = HashMap::new();
        self.first = 0;
        self.bytes = 0;
    }

    /// Returns the number of resident masks and their allocated pixel bytes.
    pub fn usage(&self) -> (usize, usize) {
        (self.entries.len(), self.bytes)
    }

    /// Borrows the resident mask or rasterizes it into the supplied scratch image.
    pub(crate) fn resolve<'a>(
        &'a mut self,
        key: GlyphKey,
        scratch: &'a mut Image,
        render: impl FnOnce(&mut Image) -> Result<()>,
    ) -> Result<&'a Image> {
        if let Some(&position) = self.positions.get(&key) {
            self.hits = self.hits.saturating_add(1);
            return Ok(&self.entries[position.wrapping_sub(self.first)].1);
        }
        self.misses = self.misses.saturating_add(1);
        render(scratch)?;
        // Move the backing allocation into the cache and charge its actual capacity.
        if self.max_entries > 0
            && scratch.data.len() <= self.max_bytes
            && scratch.data.capacity() > self.max_bytes
        {
            // A previous oversized glyph may have grown this temporary buffer.
            scratch.data.shrink_to_fit();
        }
        let bytes = scratch.data.capacity();
        if self.max_entries == 0 || bytes > self.max_bytes {
            return Ok(scratch);
        }
        while self.entries.len() >= self.max_entries || self.bytes > self.max_bytes - bytes {
            let (oldest, mask) = self.entries.pop_front().expect("nonempty glyph cache");
            self.positions.remove(&oldest);
            self.first = self.first.wrapping_add(1);
            self.bytes -= mask.data.capacity();
        }
        self.bytes += bytes;
        // Absolute FIFO positions keep lookups valid when the front is evicted.
        self.positions
            .insert(key, self.first.wrapping_add(self.entries.len()));
        self.entries.push_back((key, std::mem::take(scratch)));
        Ok(&self.entries.back().unwrap().1)
    }
}

#[cfg(test)]
#[path = "../tests/unit/glyph_masks.rs"]
mod tests;
