use std::io::{Error, Result};

use crate::glyph_masks::GlyphMasks;
use crate::pixels::{Clip, DeviceSize, RasterScale, Surface, TextRaster, blend, blend_solid_span};
use crate::rounded_clip::{CornerMask, SavedEdges, corner_insets};
use solor::{
    Draw, Fill, Pixels, Transform2D, ViewFrame,
    layout::{Origin, Size},
    px,
    raster::{
        BoxShadowGeometry, Damage, OpaqueLinearGradient, glyphs::GlyphRasterizer, same_draw,
        shift_draws, svg::SvgRaster,
    },
    style::Corners,
};

struct SnapshotSurfaceCache {
    key: u64,
    domain: Clip,
    scale: RasterScale,
    surface: Surface,
    first_opaque: bool,
    second_draws: std::rc::Rc<Vec<Draw>>,
    second_surface: Option<Surface>,
    second_opaque: bool,
    scratch: Vec<[u8; 4]>,
    used: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BackdropCacheKey {
    domain: Clip,
    origin_bits: [u32; 2],
    size_bits: [u32; 2],
    scale_bits: u64,
    params_bits: [u32; 4],
    source_hash: (u64, u64),
}

struct BackdropCacheEntry {
    key: BackdropCacheKey,
    filter: solor::CpuSubtreeFilter,
    output: Vec<[u8; 4]>,
    last_used: u64,
    hit_count: u32,
}

struct BackdropEffectCache {
    entries: Vec<BackdropCacheEntry>,
    scratch: Vec<[u8; 4]>,
    total_pixels: usize,
    max_pixels: usize,
    frame_id: u64,
}

impl BackdropEffectCache {
    const MAX_ENTRIES: usize = 64;

    fn new(pixel_budget: Option<u64>) -> Self {
        let max_pixels = pixel_budget.map_or(8_388_608, |b| (b / 2).min(8_388_608) as usize);
        Self {
            entries: Vec::new(),
            scratch: Vec::new(),
            total_pixels: 0,
            max_pixels,
            frame_id: 0,
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.scratch = Vec::new();
        self.total_pixels = 0;
    }

    fn begin_frame(&mut self) {
        self.frame_id = self.frame_id.wrapping_add(1);
    }

    fn end_frame(&mut self) {
        if self.scratch.capacity() > 4_194_304 {
            self.scratch = Vec::new();
        }
    }

    fn get_or_render(
        &mut self,
        len: usize,
        filter: &solor::CpuSubtreeFilter,
        key: impl FnOnce() -> BackdropCacheKey,
        render: impl FnOnce(&mut Vec<[u8; 4]>),
    ) -> &[[u8; 4]] {
        if len > self.max_pixels {
            render(&mut self.scratch);
            return &self.scratch;
        }
        let key = key();
        if let Some(idx) = self
            .entries
            .iter()
            .position(|e| e.key == key && &e.filter == filter)
        {
            let entry = &mut self.entries[idx];
            entry.last_used = self.frame_id;
            entry.hit_count = entry.hit_count.saturating_add(1);
            return &entry.output;
        }
        let mut output = self.recycle(key.domain, filter, len);
        render(&mut output);
        self.total_pixels += output.capacity();
        let index = self.entries.len();
        self.entries.push(BackdropCacheEntry {
            key,
            filter: filter.clone(),
            output,
            last_used: self.frame_id,
            hit_count: 0,
        });
        &self.entries[index].output
    }

    fn recycle(
        &mut self,
        domain: Clip,
        filter: &solor::CpuSubtreeFilter,
        len: usize,
    ) -> Vec<[u8; 4]> {
        let replace_idx = self
            .entries
            .iter()
            .position(|e| e.key.domain == domain && &e.filter == filter)
            .or_else(|| {
                // Reuse a 1-frame-old zero-hit overlapping entry so animating overlays/scrolling
                // cards replace their own transient slot rather than evicting static glass widgets.
                let mut best: Option<(usize, i64)> = None;
                for (i, e) in self.entries.iter().enumerate() {
                    if &e.filter == filter
                        && e.hit_count == 0
                        && e.last_used.wrapping_add(1) == self.frame_id
                    {
                        let inter = e.key.domain.intersect(domain);
                        if !inter.empty() {
                            let area = (inter.right - inter.left) * (inter.bottom - inter.top);
                            if best.is_none_or(|(_, best_area)| area > best_area) {
                                best = Some((i, area));
                            }
                        }
                    }
                }
                best.map(|(i, _)| i)
            });
        let mut recycled = replace_idx.map(|idx| {
            let removed = self.entries.swap_remove(idx);
            self.total_pixels -= removed.output.capacity();
            removed.output
        });
        while self.entries.len() >= Self::MAX_ENTRIES || self.total_pixels + len > self.max_pixels {
            let Some((oldest_idx, _)) = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.last_used)
            else {
                break;
            };
            let removed = self.entries.swap_remove(oldest_idx);
            self.total_pixels -= removed.output.capacity();
            if recycled.is_none() {
                recycled = Some(removed.output);
            }
        }
        recycled
            .filter(|output| self.total_pixels + output.capacity() <= self.max_pixels)
            .unwrap_or_default()
    }
}

#[inline]
fn hash_region_128(src_pixels: &[[u8; 4]], stride: usize, domain: Clip) -> (u64, u64) {
    #[inline]
    fn mix(mut x: u64) -> u64 {
        x ^= x >> 30;
        x = x.wrapping_mul(0xbf58476d1ce4e5b9);
        x ^= x >> 27;
        x = x.wrapping_mul(0x94d049bb133111eb);
        x ^ (x >> 31)
    }

    let width = (domain.right - domain.left) as usize;
    let height = (domain.bottom - domain.top) as usize;
    let total = (width * height) as u64;
    let mut h0 = 0x243f6a8885a308d3_u64 ^ mix(total);
    let mut h1 = 0x13198a2e03707344_u64 ^ mix(total.wrapping_mul(0x9e3779b97f4a7c15));
    for y in domain.top..domain.bottom {
        let row_start = y as usize * stride + domain.left as usize;
        let row = &src_pixels[row_start..row_start + width];
        let (pairs, rem) = row.as_chunks::<2>();
        for pair in pairs {
            let a = u64::from(u32::from_le_bytes(pair[0]));
            let b = u64::from(u32::from_le_bytes(pair[1]));
            let packed = a | (b << 32);
            h0 = h0
                .wrapping_add(packed)
                .rotate_left(29)
                .wrapping_mul(0x9e3779b97f4a7c15);
            h1 ^= packed;
            h1 = h1.rotate_left(23).wrapping_mul(0xc2b2ae3d27d4eb4f);
        }
        if let Some(last) = rem.first() {
            let tail = u64::from(u32::from_le_bytes(*last));
            h0 = h0.wrapping_add(tail).wrapping_mul(0x9e3779b97f4a7c15);
            h1 ^= tail.rotate_left(17);
        }
    }
    (mix(h0 ^ h1), mix(h1.wrapping_add(h0.rotate_left(32))))
}

fn surface_is_opaque(surface: &Surface) -> bool {
    surface.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

pub(super) struct ViewCaches {
    pub(super) pixel_budget: Option<u64>,
    images: solor::ImageCache,
    glyphs: GlyphMasks,
    pub(super) rasterizer: GlyphRasterizer,
    svgs: crate::svg::SvgCache,
    snapshot: Option<SnapshotSurfaceCache>,
    shadows: shadow_cache::ShadowCache,
    backdrop_cache: BackdropEffectCache,
}

impl Default for ViewCaches {
    fn default() -> Self {
        Self::new(Some(solor::raster::DEFAULT_CPU_PIXEL_BUDGET), 0)
    }
}

impl ViewCaches {
    pub(super) fn new(pixel_budget: Option<u64>, outline_bytes: usize) -> Self {
        Self {
            pixel_budget,
            images: Default::default(),
            glyphs: GlyphMasks::new(1024, 1024 * 1024),
            rasterizer: GlyphRasterizer::with_outline_cache(outline_bytes),
            svgs: Default::default(),
            snapshot: None,
            shadows: shadow_cache::ShadowCache::default(),
            backdrop_cache: BackdropEffectCache::new(pixel_budget),
        }
    }

    pub(super) fn clear_backdrop_cache(&mut self) {
        self.backdrop_cache.clear();
    }

    pub(super) fn begin_frame(&mut self) {
        if let Some(cached) = &mut self.snapshot {
            cached.used = false;
        }
        self.shadows.begin_frame(self.pixel_budget);
        self.backdrop_cache.begin_frame();
    }

    pub(super) fn preseed_snapshot_first(
        &mut self,
        key: u64,
        domain: Clip,
        scale: RasterScale,
        surface: Surface,
    ) {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|c| c.key == key && c.domain == domain && c.scale == scale)
        {
            return;
        }
        let first_opaque = surface_is_opaque(&surface);
        self.snapshot = Some(SnapshotSurfaceCache {
            key,
            domain,
            scale,
            surface,
            first_opaque,
            second_draws: std::rc::Rc::new(Vec::new()),
            second_surface: None,
            second_opaque: false,
            scratch: Vec::new(),
            used: true,
        });
    }

    pub(super) fn end_frame(&mut self) {
        if self.snapshot.as_ref().is_some_and(|cached| !cached.used) {
            self.snapshot = None;
        }
        self.backdrop_cache.end_frame();
    }

    pub(super) fn clear_idle_caches(&mut self) {
        self.images.clear();
        self.rasterizer.clear_cache();
        self.snapshot = None;
        self.backdrop_cache.clear();
    }

    pub(super) fn clear_hidden_caches(&mut self) {
        self.images.clear();
        self.glyphs.release();
        self.rasterizer.clear_cache();
        self.svgs.clear();
        self.snapshot = None;
        self.shadows.clear();
        self.backdrop_cache.clear();
    }
}

struct Replay<'a> {
    pixel_budget: Option<u64>,
    images: &'a mut solor::ImageCache,
    svgs: &'a mut crate::svg::SvgCache,
    text: TextRaster<'a>,
    snapshot: &'a mut Option<SnapshotSurfaceCache>,
    shadows: &'a mut shadow_cache::ShadowCache,
    backdrop_cache: &'a mut BackdropEffectCache,
}

impl ViewCaches {
    fn replay(&mut self, scale: RasterScale) -> Replay<'_> {
        Replay {
            pixel_budget: self.pixel_budget,
            images: &mut self.images,
            svgs: &mut self.svgs,
            text: TextRaster::new(scale, (0, 0), Some(&mut self.glyphs), &mut self.rasterizer),
            snapshot: &mut self.snapshot,
            shadows: &mut self.shadows,
            backdrop_cache: &mut self.backdrop_cache,
        }
    }
}

enum Brush<'a, F> {
    Solid(solor::Rgba),
    Checkerboard(crate::checkerboard::CheckerBrush),
    Stripes(crate::stripes::StripeBrush),
    Points(crate::point_gradient::PointBrush),
    Region(crate::bitmap::RegionSampler),
    Image(crate::bitmap::ImageSampler<'a>),
    Gradient(F, GradientSpan<'a>),
}

enum GradientSpan<'a> {
    Vertical,
    Horizontal { left: i64, row: Vec<solor::Rgba> },
    Opaque(OpaqueLinearGradient<'a>),
    Sampled,
}

mod backdrop;
mod bloom;
mod border;
mod image_batch;
mod pixelate;
mod progressive_blur;
mod repair;

#[cfg(feature = "shader")]
mod shader_damage;
mod shadow;
mod shadow_cache;
mod underline;

pub(super) use repair::{RepairIndex, RepairSeed};

trait SampleGradient:
    FnMut(f32, f32) -> std::result::Result<solor::Rgba, solor::GradientError>
{
}
impl<F: FnMut(f32, f32) -> std::result::Result<solor::Rgba, solor::GradientError>> SampleGradient
    for F
{
}

impl<F: SampleGradient> Brush<'_, F> {
    fn blend_at(
        &mut self,
        pixel: &mut [u8; 4],
        x: i64,
        y: i64,
        origin: [f64; 2],
        scale: RasterScale,
        coverage: u8,
    ) -> Result<()> {
        let dx = (x as f64 - origin[0] + 0.5) / scale.0;
        let dy = (y as f64 - origin[1] + 0.5) / scale.0;
        match self {
            Self::Solid(c) => blend(pixel, *c, coverage),
            Self::Points(p) => blend(pixel, p.sample(dx as f32, dy as f32), coverage),
            Self::Stripes(pattern) => {
                pattern.blend_span(std::slice::from_mut(pixel), x, y, coverage)
            }
            Self::Checkerboard(pattern) => {
                pattern.blend_span(std::slice::from_mut(pixel), x, y, coverage)
            }
            Self::Gradient(sample, span) => {
                let c = match span {
                    GradientSpan::Horizontal { left, row }
                        if x >= *left && ((x - *left) as usize) < row.len() =>
                    {
                        row[(x - *left) as usize]
                    }
                    _ => sample(dx as f32, dy as f32).map_err(Error::other)?,
                };
                blend(pixel, c, coverage);
            }
            Self::Image(image) => image.blend(pixel, dx, dy, coverage),
            Self::Region(image) => image.blend(pixel, x, y, scale, coverage),
        }
        Ok(())
    }
}

pub(super) fn is_vertical_gradient(gradient: &solor::Gradient) -> bool {
    gradient.kind() == solor::GradientKind::Linear
        && matches!(gradient.angle_degrees(), 0.0 | 180.0 | 360.0)
}

pub(super) fn is_horizontal_gradient(gradient: &solor::Gradient) -> bool {
    gradient.kind() == solor::GradientKind::Linear && gradient.angle_degrees() == 90.0
}

fn brush(
    fill: &Fill,
    origin: Origin,
    size: Size,
    scale: RasterScale,
    clip: Clip,
) -> Result<Option<Brush<'_, impl SampleGradient + '_>>> {
    let left = f64::from(origin.x) * scale.0;
    let top = f64::from(origin.y) * scale.0;
    Ok(Some(match fill {
        Fill::Solid(color) => Brush::Solid(*color),
        Fill::PointGradient(g) => Brush::Points(crate::point_gradient::PointBrush::new(g, size)),
        Fill::DiagonalStripes(pattern) => {
            Brush::Stripes(crate::stripes::StripeBrush::new(*pattern, left, top, scale))
        }
        Fill::Checkerboard(pattern) => Brush::Checkerboard(crate::checkerboard::CheckerBrush::new(
            *pattern, left, top, scale, clip,
        )),
        #[cfg(feature = "shader")]
        Fill::Shader(fill) => {
            let Some(sampler) =
                crate::bitmap::RegionSampler::shader(fill, [left, top], size, scale, clip)?
            else {
                return Ok(None);
            };
            Brush::Region(sampler)
        }
        Fill::CustomImage(image) => {
            let Some(sampler) =
                crate::bitmap::RegionSampler::new(image, [left, top], size, scale, clip)?
            else {
                return Ok(None);
            };
            Brush::Region(sampler)
        }
        Fill::Image(image) => {
            let mut sampler = crate::bitmap::ImageSampler::new(image, size, scale)?;
            sampler.prepare_rows([left, top], scale, clip);
            Brush::Image(sampler)
        }
        Fill::Gradient(gradient) => {
            let mut sampler = gradient.sampler(size).map_err(Error::other)?;
            let spans = if is_vertical_gradient(gradient) {
                GradientSpan::Vertical
            } else if let Some(linear) = OpaqueLinearGradient::new(gradient, origin, size, scale)
                .filter(|_| gradient.stops().len() <= (clip.right - clip.left) as usize)
            {
                GradientSpan::Opaque(linear)
            } else if is_horizontal_gradient(gradient)
                && clip.bottom - clip.top >= 2
                && (1..=8192).contains(&(clip.right - clip.left))
            {
                let mut row = Vec::with_capacity((clip.right - clip.left) as usize);
                for x in clip.left..clip.right {
                    let local_x = ((x as f64 - left + 0.5) / scale.0) as f32;
                    row.push(sampler(local_x, 0.0).map_err(Error::other)?);
                }
                GradientSpan::Horizontal {
                    left: clip.left,
                    row,
                }
            } else {
                // Tiny damage on a dense ramp should not scan the complete stop list.
                GradientSpan::Sampled
            };
            Brush::Gradient(sampler, spans)
        }
        _ => {
            return Err(Error::new(
                std::io::ErrorKind::Unsupported,
                "unsupported CPU fill",
            ));
        }
    }))
}

impl Surface {
    /// Replays a complete mounted view in paint order onto an opaque white surface.
    pub fn draw_view(frame: &ViewFrame, size: DeviceSize, scale: RasterScale) -> Result<Self> {
        Self::raster_view(frame, size, scale, 255, &mut ViewCaches::default())
    }

    pub(super) fn raster_view(
        frame: &ViewFrame,
        size: DeviceSize,
        scale: RasterScale,
        clear_byte: u8,
        caches: &mut ViewCaches,
    ) -> Result<Self> {
        let mut surface = Self::cleared(size, scale, clear_byte, caches.pixel_budget)?;
        surface.replay(frame.draws(), scale, Clip::canvas(size), caches);
        Ok(surface)
    }

    pub(super) fn replay(
        &mut self,
        draws: &[Draw],
        scale: RasterScale,
        clip: Clip,
        caches: &mut ViewCaches,
    ) {
        self.replay_commands(draws, scale, clip, &mut caches.replay(scale))
    }

    pub(super) fn copy_region(&mut self, src: &Surface, clip: Clip) {
        let clip = clip
            .intersect(Clip::canvas(self.size))
            .intersect(Clip::canvas(src.size));
        if clip.empty() {
            return;
        }
        let dst_stride = self.size.width as usize * 4;
        let src_stride = src.size.width as usize * 4;
        let left_bytes = clip.left as usize * 4;
        let row_bytes = (clip.right - clip.left) as usize * 4;
        for y in clip.top as usize..clip.bottom as usize {
            let dst_off = y * dst_stride + left_bytes;
            let src_off = y * src_stride + left_bytes;
            self.rgba[dst_off..dst_off + row_bytes]
                .copy_from_slice(&src.rgba[src_off..src_off + row_bytes]);
        }
    }

    fn replay_commands(
        &mut self,
        draws: &[Draw],
        scale: RasterScale,
        clip: Clip,
        replay: &mut Replay<'_>,
    ) {
        let start = solor::raster::visible_draw_start(draws, scale, clip);
        for draw in &draws[start..] {
            if let Err(error) = self.replay_draw(draw, scale, clip, replay) {
                log::warn!("rasterizing CPU draw: {error}");
            }
        }
    }

    fn replay_draw(
        &mut self,
        draw: &Draw,
        scale: RasterScale,
        clip: Clip,
        replay: &mut Replay<'_>,
    ) -> Result<()> {
        let visible = device_bounds(draw, scale)?;
        let bounds = visible.intersect(clip);
        if bounds.empty() {
            return Ok(());
        }
        let edges = draw
            .content_clip()
            .and_then(|clip| clip.rounded.as_deref())
            .map(|corners| SavedEdges::capture(self, bounds, scale, corners));
        let result = (|| -> Result<()> {
            match draw {
                Draw::ProgressiveBlur {
                    origin,
                    size,
                    content,
                    settings,
                    ..
                } => {
                    self.draw_progressive_blur(
                        content,
                        (*origin, *size),
                        *settings,
                        bounds,
                        scale,
                        replay,
                    )?;
                }
                Draw::Pixelate {
                    origin,
                    size,
                    content,
                    settings,
                    ..
                } => {
                    self.draw_pixelated(
                        content,
                        (*origin, *size),
                        *settings,
                        bounds,
                        scale,
                        replay,
                    )?;
                }
                Draw::Bloom {
                    origin,
                    size,
                    content,
                    settings,
                    ..
                } => {
                    let domain = scale
                        .bounds(*origin, *size)
                        .intersect(Clip::canvas(self.size));
                    self.draw_bloom(content, *settings, domain, bounds, scale, replay)?;
                }
                Draw::LayerPair {
                    origin,
                    size,
                    inputs,
                    cpu: Some(solor::CpuLayerEffect::Filter(filter)),
                    params,
                    ..
                } => {
                    let domain = scale
                        .bounds(*origin, *size)
                        .intersect(Clip::canvas(self.size));
                    let mut layer = Self::capture_region(&inputs[0], domain, scale, replay)?;
                    let source = layer.rgba.as_chunks_mut::<4>().0;
                    filter.rasterize(
                        source,
                        solor::FilterRegion {
                            extent: layer.size,
                            size: *size,
                            scale,
                            offset: [
                                domain.left as f64 - f64::from(origin.x) * scale.0,
                                domain.top as f64 - f64::from(origin.y) * scale.0,
                            ],
                        },
                        *params,
                    );
                    let dest = self.rgba.as_chunks_mut::<4>().0;
                    for y in bounds.top..bounds.bottom {
                        let start = ((y - domain.top) * i64::from(layer.size.width) + bounds.left
                            - domain.left) as usize;
                        let dst = (y * i64::from(self.size.width) + bounds.left) as usize;
                        let count = (bounds.right - bounds.left) as usize;
                        for (d, s) in dest[dst..dst + count]
                            .iter_mut()
                            .zip(&source[start..start + count])
                        {
                            crate::pixels::blend_premultiplied(d, *s);
                        }
                    }
                }
                Draw::LayerPair {
                    origin,
                    size,
                    inputs,
                    cpu: Some(solor::CpuLayerEffect::Pair(pair)),
                    params,
                    snapshot_key,
                    ..
                } => {
                    let domain = scale
                        .bounds(*origin, *size)
                        .intersect(Clip::canvas(self.size));
                    if domain.empty() {
                        return Ok(());
                    }
                    let region = solor::FilterRegion {
                        extent: DeviceSize {
                            width: (domain.right - domain.left) as u32,
                            height: (domain.bottom - domain.top) as u32,
                        },
                        size: *size,
                        scale,
                        offset: [
                            domain.left as f64 - f64::from(origin.x) * scale.0,
                            domain.top as f64 - f64::from(origin.y) * scale.0,
                        ],
                    };
                    if let Some(key) = *snapshot_key {
                        let first_hit = replay.snapshot.as_ref().is_some_and(|c| {
                            c.key == key && c.domain == domain && c.scale == scale
                        });
                        if !first_hit {
                            let captured_first =
                                Self::capture_region(&inputs[0], domain, scale, replay)?;
                            let captured_second =
                                Self::capture_region(&inputs[1], domain, scale, replay)?;
                            let first_opaque = surface_is_opaque(&captured_first);
                            let second_opaque = surface_is_opaque(&captured_second);
                            *replay.snapshot = Some(SnapshotSurfaceCache {
                                key,
                                domain,
                                scale,
                                surface: captured_first,
                                first_opaque,
                                second_draws: std::rc::Rc::clone(&inputs[1]),
                                second_surface: Some(captured_second),
                                second_opaque,
                                scratch: Vec::new(),
                                used: true,
                            });
                        } else {
                            let second_hit = replay.snapshot.as_ref().is_some_and(|c| {
                                c.second_surface.is_some()
                                    && (std::rc::Rc::ptr_eq(&c.second_draws, &inputs[1])
                                        || c.second_draws == inputs[1])
                            });
                            if !second_hit {
                                let captured_second =
                                    Self::capture_region(&inputs[1], domain, scale, replay)?;
                                let second_opaque = surface_is_opaque(&captured_second);
                                if let Some(cached) = replay.snapshot.as_mut().filter(|c| {
                                    c.key == key && c.domain == domain && c.scale == scale
                                }) {
                                    cached.second_draws = std::rc::Rc::clone(&inputs[1]);
                                    cached.second_surface = Some(captured_second);
                                    cached.second_opaque = second_opaque;
                                }
                            }
                            if let Some(cached) = replay
                                .snapshot
                                .as_mut()
                                .filter(|c| c.key == key && c.domain == domain && c.scale == scale)
                            {
                                cached.used = true;
                            }
                        }
                        if let Some(cached) = replay
                            .snapshot
                            .as_mut()
                            .filter(|c| c.key == key && c.domain == domain && c.scale == scale)
                            && let Some(second_surface) = cached.second_surface.as_ref()
                        {
                            let first_pixels = cached.surface.rgba.as_chunks::<4>().0;
                            let second_pixels = second_surface.rgba.as_chunks::<4>().0;
                            let full_canvas = bounds == domain && domain == Clip::canvas(self.size);
                            if full_canvas && cached.first_opaque && cached.second_opaque {
                                let dest = self.rgba.as_chunks_mut::<4>().0;
                                pair.composite(first_pixels, second_pixels, dest, region, *params);
                            } else {
                                if cached.scratch.len() != first_pixels.len() {
                                    cached.scratch.resize(first_pixels.len(), [0_u8; 4]);
                                }
                                pair.composite(
                                    first_pixels,
                                    second_pixels,
                                    &mut cached.scratch,
                                    region,
                                    *params,
                                );
                                let src_width = i64::from(second_surface.size.width);
                                let dest = self.rgba.as_chunks_mut::<4>().0;
                                for y in bounds.top..bounds.bottom {
                                    let start = ((y - domain.top) * src_width + bounds.left
                                        - domain.left)
                                        as usize;
                                    let dst =
                                        (y * i64::from(self.size.width) + bounds.left) as usize;
                                    let count = (bounds.right - bounds.left) as usize;
                                    for (d, s) in dest[dst..dst + count]
                                        .iter_mut()
                                        .zip(&cached.scratch[start..start + count])
                                    {
                                        crate::pixels::blend_premultiplied(d, *s);
                                    }
                                }
                            }
                            return Ok(());
                        }
                    }
                    let first_surface = Self::capture_region(&inputs[0], domain, scale, replay)?;
                    let second_surface = Self::capture_region(&inputs[1], domain, scale, replay)?;
                    let first_pixels = first_surface.rgba.as_chunks::<4>().0;
                    let second_pixels = second_surface.rgba.as_chunks::<4>().0;
                    let mut output = vec![[0_u8; 4]; first_pixels.len()];
                    pair.composite(first_pixels, second_pixels, &mut output, region, *params);
                    let src_width = i64::from(second_surface.size.width);
                    let dest = self.rgba.as_chunks_mut::<4>().0;
                    for y in bounds.top..bounds.bottom {
                        let start =
                            ((y - domain.top) * src_width + bounds.left - domain.left) as usize;
                        let dst = (y * i64::from(self.size.width) + bounds.left) as usize;
                        let count = (bounds.right - bounds.left) as usize;
                        for (d, s) in dest[dst..dst + count]
                            .iter_mut()
                            .zip(&output[start..start + count])
                        {
                            crate::pixels::blend_premultiplied(d, *s);
                        }
                    }
                }
                Draw::LayerPair {
                    origin,
                    size,
                    cpu: Some(solor::CpuLayerEffect::Image(image)),
                    ..
                } => {
                    let intrinsic = image.dimensions();
                    let step = [
                        f64::from(intrinsic.width) / (f64::from(size.width) * scale.0),
                        f64::from(intrinsic.height) / (f64::from(size.height) * scale.0),
                    ];
                    let width = (bounds.right - bounds.left) as usize;
                    let rendered = image
                        .render(solor::ImageRegion {
                            output: DeviceSize {
                                width: width as u32,
                                height: (bounds.bottom - bounds.top) as u32,
                            },
                            source_step: step,
                            source_origin: [
                                (bounds.left as f64 - f64::from(origin.x) * scale.0) * step[0],
                                (bounds.top as f64 - f64::from(origin.y) * scale.0) * step[1],
                            ],
                        })
                        .map_err(Error::other)?;
                    let dest = self.rgba.as_chunks_mut::<4>().0;
                    for (y, row) in
                        (bounds.top..bounds.bottom).zip(rendered.pixels().chunks_exact(width))
                    {
                        let start = (y * i64::from(self.size.width) + bounds.left) as usize;
                        for (d, s) in dest[start..start + width].iter_mut().zip(row) {
                            crate::pixels::blend_premultiplied(d, *s);
                        }
                    }
                }
                Draw::BackdropEffect {
                    origin,
                    size,
                    params,
                    cpu: Some(filter),
                    ..
                } => {
                    let domain = scale
                        .bounds(*origin, *size)
                        .intersect(Clip::canvas(self.size));
                    if domain.empty() {
                        return Ok(());
                    }
                    let width = (domain.right - domain.left) as usize;
                    let height = (domain.bottom - domain.top) as usize;
                    let stride = self.size.width as usize;
                    let src_pixels = self.rgba.as_chunks::<4>().0;
                    let output = replay.backdrop_cache.get_or_render(
                        width * height,
                        filter,
                        || BackdropCacheKey {
                            domain,
                            origin_bits: [origin.x.get().to_bits(), origin.y.get().to_bits()],
                            size_bits: [size.width.get().to_bits(), size.height.get().to_bits()],
                            scale_bits: scale.0.to_bits(),
                            params_bits: params.map(f32::to_bits),
                            source_hash: hash_region_128(src_pixels, stride, domain),
                        },
                        |output| {
                            output.clear();
                            output.reserve_exact(width * height);
                            for y in domain.top..domain.bottom {
                                let row_start = y as usize * stride + domain.left as usize;
                                output.extend_from_slice(&src_pixels[row_start..row_start + width]);
                            }
                            let region = solor::FilterRegion {
                                extent: DeviceSize {
                                    width: width as u32,
                                    height: height as u32,
                                },
                                scale,
                                size: *size,
                                offset: [
                                    domain.left as f64 - f64::from(origin.x) * scale.0,
                                    domain.top as f64 - f64::from(origin.y) * scale.0,
                                ],
                            };
                            filter.rasterize(output, region, *params);
                        },
                    );
                    let dst_pixels = self.rgba.as_chunks_mut::<4>().0;
                    for y in bounds.top..bounds.bottom {
                        let src_start = ((y - domain.top) as usize) * width
                            + (bounds.left - domain.left) as usize;
                        let dst_start = y as usize * stride + bounds.left as usize;
                        let count = (bounds.right - bounds.left) as usize;
                        dst_pixels[dst_start..dst_start + count]
                            .copy_from_slice(&output[src_start..src_start + count]);
                    }
                }
                Draw::LayerPair { .. } | Draw::BackdropEffect { .. } => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "shader composition requires GPU rendering",
                    ));
                }
                Draw::Masked { mask, content, .. } => {
                    self.composite_masked_layer(mask, content, scale, bounds, replay)?;
                }
                Draw::Group {
                    transform,
                    alpha,
                    gradient_map,
                    blend_mode,
                    draws,
                    ..
                } => {
                    self.composite_group(
                        draws,
                        *transform,
                        *alpha,
                        gradient_map.as_ref(),
                        *blend_mode,
                        scale,
                        bounds,
                        replay,
                    )?;
                }
                Draw::Host { .. } => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "host primitive requires its matching renderer",
                    ));
                }
                Draw::ImageBatch { origin, batch, .. } => {
                    self.draw_image_batch(batch, *origin, scale, bounds)?;
                }
                Draw::Fill {
                    origin,
                    size,
                    fill,
                    corner_radii,
                    corner_curve,
                    ..
                } => {
                    #[cfg(any(
                        target_os = "android",
                        all(target_arch = "wasm32", target_os = "unknown")
                    ))]
                    if crate::underlay::is_cutout(fill) {
                        self.clear_region(bounds, [0; 4]);
                        return Ok(());
                    }
                    let Some(fill) = replay.images.resolve_for_paint(fill) else {
                        return Ok(());
                    };
                    #[cfg(feature = "shader")]
                    if let Fill::Shader(shader) = &*fill {
                        // Consume large shader images in bands so only one temporary is live.
                        let [width, height] = solor::raster::shader_program(&shader.shader)
                            .cpu()
                            .map_err(Error::other)?
                            .sample_extent(
                                (bounds.right - bounds.left) as u32,
                                (bounds.bottom - bounds.top) as u32,
                            );
                        const BAND_PIXELS: usize = 256 * 1024;
                        let rows = (BAND_PIXELS / width as usize).max(1);
                        if height as usize > rows {
                            for top in (bounds.top..bounds.bottom).step_by(rows) {
                                let band = Clip {
                                    top,
                                    bottom: (top + rows as i64).min(bounds.bottom),
                                    ..bounds
                                };
                                self.fill_box(
                                    *origin,
                                    *size,
                                    &fill,
                                    (*corner_radii, *corner_curve),
                                    scale,
                                    band,
                                )?;
                            }
                            return Ok(());
                        }
                    }
                    self.fill_box(
                        *origin,
                        *size,
                        &fill,
                        (*corner_radii, *corner_curve),
                        scale,
                        bounds,
                    )?;
                }
                Draw::BackdropBlur {
                    origin,
                    size,
                    radius,
                    corner_radii,
                    corner_curve,
                    ..
                } => {
                    backdrop::draw(
                        self,
                        *origin,
                        *size,
                        (*corner_radii, *corner_curve),
                        f64::from(*radius) * scale.0,
                        scale,
                        (clip, bounds),
                    );
                }
                Draw::WavyUnderline {
                    origin,
                    size,
                    color,
                    ..
                } => {
                    underline::draw(self, *origin, *size, color, scale, bounds)?;
                }
                Draw::Shadow {
                    origin,
                    size,
                    corner_radii,
                    corner_curve,
                    shadow,
                    ..
                } => {
                    let geometry =
                        BoxShadowGeometry::new(*origin, *size, *corner_radii, *shadow, scale)
                            .with_curve(*corner_curve);
                    replay.shadows.draw(&geometry, self, bounds);
                }
                Draw::Border {
                    origin,
                    size,
                    paint,
                    ..
                } => {
                    self.draw_border(*origin, *size, paint, scale, bounds, replay.images)?;
                }
                Draw::Polygon {
                    origin,
                    contours,
                    fill,
                    rule,
                    ..
                } => {
                    let Some(fill) = replay.images.resolve_for_paint(fill) else {
                        return Ok(());
                    };
                    self.fill_polygon(*origin, contours, &fill, *rule, scale, bounds)?;
                }
                Draw::Polyline {
                    origin,
                    contours,
                    closed,
                    width,
                    ink,
                    ..
                } => {
                    let contour = crate::polyline::StrokeContours {
                        rings: contours,
                        closed: *closed,
                    };
                    self.stroke_polyline(*origin, contour, *width, ink, scale, bounds)?;
                }
                Draw::Svg {
                    origin,
                    size,
                    asset,
                    tint,
                    rounded_clip,
                    ..
                } => {
                    let viewport = SvgRaster::viewport(scale.bounds(*origin, *size), *size, scale);
                    let visible = visible.intersect(Clip::canvas(self.size));
                    let tint = tint
                        .as_ref()
                        .map(|ink| crate::mask::painter(ink, *origin, *size, scale, (0, 0), bounds))
                        .transpose()?;
                    let region = crate::svg::Viewport {
                        bounds: viewport,
                        visible,
                        corners: rounded_clip
                            .as_deref()
                            .map(|clip| CornerMask::new(clip, scale)),
                    };
                    replay.svgs.draw(self, asset, tint, region, bounds)?;
                }
                Draw::Text {
                    origin,
                    size: allocated,
                    span,
                    paragraph,
                    color,
                    ..
                } => {
                    replay.text.draw(
                        self,
                        *origin,
                        *allocated,
                        (paragraph, span.as_ref()),
                        color,
                        bounds,
                    )?;
                }
            }
            Ok(())
        })();
        if let Some(edges) = edges {
            edges.apply(self);
        }
        result
    }

    fn capture_region(
        draws: &[Draw],
        region: Clip,
        scale: RasterScale,
        replay: &mut Replay<'_>,
    ) -> Result<Self> {
        let size = DeviceSize {
            width: (region.right - region.left) as u32,
            height: (region.bottom - region.top) as u32,
        };
        let mut surface = Self::cleared(size, scale, 0, replay.pixel_budget)?;
        let mut shifted;
        let local = if region.left == 0 && region.top == 0 {
            draws
        } else {
            shifted = draws.to_vec();
            shift_draws(
                &mut shifted,
                Origin {
                    x: px((-region.left as f64 / scale.0) as f32),
                    y: px((-region.top as f64 / scale.0) as f32),
                },
            )
            .map_err(Error::other)?;
            &shifted
        };
        surface.replay_commands(local, scale, Clip::canvas(size), replay);
        Ok(surface)
    }

    fn composite_masked_layer(
        &mut self,
        mask: &[Draw],
        content: &[Draw],
        scale: RasterScale,
        bounds: Clip,
        replay: &mut Replay<'_>,
    ) -> Result<()> {
        let capture = |draws: &[Draw], replay: &mut Replay<'_>| -> Result<_> {
            let region = if draws.iter().any(backdrop::needs_full_source) {
                draw_bounds(draws, scale).intersect(Clip::canvas(self.size))
            } else {
                bounds
            };
            let surface = Self::capture_region(draws, region, scale, replay)?;
            Ok((surface, region))
        };
        let (mask, mask_region) = capture(mask, replay)?;
        let (content, content_region) = capture(content, replay)?;
        let width = (bounds.right - bounds.left) as usize;
        let offset = |region: Clip, y| {
            ((y - region.top) * (region.right - region.left) + bounds.left - region.left) as usize
                * 4
        };
        for y in bounds.top..bounds.bottom {
            let m = offset(mask_region, y);
            let c = offset(content_region, y);
            let d = offset(Clip::canvas(self.size), y);
            crate::pixels::blend_masked_span(
                self.rgba[d..d + width * 4].as_chunks_mut::<4>().0,
                content.rgba[c..c + width * 4].as_chunks::<4>().0,
                mask.rgba[m..m + width * 4].as_chunks::<4>().0,
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn composite_group(
        &mut self,
        draws: &[Draw],
        transform: Option<Transform2D>,
        alpha: u8,
        gradient_map: Option<&solor::GradientMap>,
        blend_mode: solor::BlendMode,
        scale: RasterScale,
        bounds: Clip,
        replay: &mut Replay<'_>,
    ) -> Result<()> {
        if let Some(transform) = transform {
            return self.composite_transformed_group(
                draws,
                transform,
                alpha,
                gradient_map,
                blend_mode,
                scale,
                bounds,
                replay,
            );
        }
        // Save the backdrop for the damaged pixels, then use their original device
        // coordinates to draw into transparent black. Limit temporary storage on
        // large surfaces by compositing one horizontal band at a time.
        let width = (bounds.right - bounds.left) as usize;
        let stride = self.size.width as usize * 4;
        let rows = if draws.iter().any(backdrop::needs_full_source) {
            bounds.bottom - bounds.top
        } else {
            (65536 / width).max(1) as i64
        };
        let mut backdrop =
            Vec::with_capacity(width * (bounds.bottom - bounds.top).min(rows) as usize * 4);
        let mut sampler = gradient_map.map(|map| (map.palette().ramp_sampler(), map.strength()));
        for top in (bounds.top..bounds.bottom).step_by(rows as usize) {
            let band = Clip {
                top,
                bottom: (top + rows).min(bounds.bottom),
                ..bounds
            };
            let row_start = |y| y as usize * stride + bounds.left as usize * 4;
            backdrop.clear();
            for y in band.top..band.bottom {
                let start = row_start(y);
                let row = &mut self.rgba[start..start + width * 4];
                backdrop.extend_from_slice(row);
                row.fill(0);
            }
            self.replay_commands(draws, scale, band, replay);
            for (y, saved) in (band.top..band.bottom).zip(backdrop.chunks_exact(width * 4)) {
                let start = row_start(y);
                let pixels = self.rgba[start..start + width * 4].as_chunks_mut::<4>().0;
                if let Some((sample, strength)) = &mut sampler
                    && let Err(error) = map_colors(pixels, sample, *strength)
                {
                    for (y, saved) in (band.top..band.bottom).zip(backdrop.chunks_exact(width * 4))
                    {
                        let start = row_start(y);
                        self.rgba[start..start + width * 4].copy_from_slice(saved);
                    }
                    return Err(error);
                }
                for (pixel, &background) in pixels.iter_mut().zip(saved.as_chunks::<4>().0) {
                    if blend_mode == solor::BlendMode::Normal && alpha == 255 && pixel[3] == 255 {
                        continue;
                    }
                    let layer =
                        pixel.map(|v| ((u16::from(v) * u16::from(alpha) + 127) / 255) as u8);
                    *pixel = background;
                    blend_layer(pixel, layer, blend_mode);
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn composite_transformed_group(
        &mut self,
        draws: &[Draw],
        transform: Transform2D,
        alpha: u8,
        gradient_map: Option<&solor::GradientMap>,
        blend_mode: solor::BlendMode,
        scale: RasterScale,
        bounds: Clip,
        replay: &mut Replay<'_>,
    ) -> Result<()> {
        if blend_mode == solor::BlendMode::Normal
            && alpha == 255
            && gradient_map.is_none()
            && is_pure_translation(transform)
        {
            let mut shifted = draws.to_vec();
            if shift_draws(
                &mut shifted,
                Origin {
                    x: px(transform.tx),
                    y: px(transform.ty),
                },
            )
            .is_ok()
            {
                self.replay_commands(&shifted, scale, bounds, replay);
                return Ok(());
            }
        }
        let is_axis_scale_translate =
            transform.b == 0.0 && transform.c == 0.0 && transform.a > 0.0 && transform.d > 0.0;
        if blend_mode == solor::BlendMode::Normal
            && is_axis_scale_translate
            && gradient_map.is_none()
            && let Some(direct) = extract_direct_svg(draws)
        {
            let destination = scale.bounds(direct.origin, direct.size);
            let svg_viewport = SvgRaster::viewport(destination, direct.size, scale);
            if !destination.empty()
                && let Some(pixels) = replay
                    .svgs
                    .resolve_full(direct.asset, svg_viewport, false)?
            {
                let src_w = svg_viewport.right - svg_viewport.left;
                let src_h = svg_viewport.bottom - svg_viewport.top;
                let clipped = direct.clips.into_iter().fold(destination, |acc, clip| {
                    clip_to_content(acc, Some(clip), scale)
                });
                let allowed = Clip {
                    left: (clipped.left - svg_viewport.left).clamp(0, src_w),
                    top: (clipped.top - svg_viewport.top).clamp(0, src_h),
                    right: (clipped.right - svg_viewport.left).clamp(0, src_w),
                    bottom: (clipped.bottom - svg_viewport.top).clamp(0, src_h),
                };
                if allowed.empty() {
                    return Ok(());
                }
                let step_x = 1.0 / f64::from(transform.a);
                let step_y = 1.0 / f64::from(transform.d);
                let off_x =
                    (-f64::from(transform.tx) * scale.0) * step_x - svg_viewport.left as f64 - 0.5;
                let off_y =
                    (-f64::from(transform.ty) * scale.0) * step_y - svg_viewport.top as f64 - 0.5;
                blit_axis_scaled_premultiplied(
                    &mut self.rgba,
                    self.size.width as usize,
                    bounds,
                    &pixels,
                    src_w,
                    src_h,
                    allowed,
                    step_x,
                    step_y,
                    off_x,
                    off_y,
                    alpha,
                );
                return Ok(());
            }
        }
        let Some(inv) = transform.inverse() else {
            return Ok(());
        };
        let source_bounds = draw_bounds(draws, scale);
        if source_bounds.empty() {
            return Ok(());
        }
        let inv_bounds = transform_clip_bounds(bounds, inv, scale);
        let needed = if draws.iter().any(backdrop::needs_full_source) {
            source_bounds
        } else {
            Clip {
                left: inv_bounds.left.saturating_sub(1).max(source_bounds.left),
                top: inv_bounds.top.saturating_sub(1).max(source_bounds.top),
                right: inv_bounds.right.saturating_add(1).min(source_bounds.right),
                bottom: inv_bounds
                    .bottom
                    .saturating_add(1)
                    .min(source_bounds.bottom),
            }
        };
        if needed.empty() {
            return Ok(());
        }
        let ox = needed.left - 1;
        let oy = needed.top - 1;
        let ow = needed.right - needed.left + 2;
        let oh = needed.bottom - needed.top + 2;
        if ow <= 0 || oh <= 0 {
            return Ok(());
        }
        let offscreen_size = DeviceSize {
            width: ow.min(i64::from(u32::MAX)) as u32,
            height: oh.min(i64::from(u32::MAX)) as u32,
        };
        let shift_x = -(ox as f64 / scale.0) as f32;
        let shift_y = -(oy as f64 / scale.0) as f32;
        let mut shifted = draws.to_vec();
        shift_draws(
            &mut shifted,
            Origin {
                x: px(shift_x),
                y: px(shift_y),
            },
        )
        .map_err(Error::other)?;
        let mut offscreen = Self::cleared(offscreen_size, scale, 0, replay.pixel_budget)?;
        offscreen.replay_commands(&shifted, scale, Clip::canvas(offscreen_size), replay);

        let dx_dev = f64::from(shift_x) * scale.0;
        let dy_dev = f64::from(shift_y) * scale.0;
        if blend_mode == solor::BlendMode::Normal
            && is_axis_scale_translate
            && gradient_map.is_none()
        {
            let step_x = 1.0 / f64::from(transform.a);
            let step_y = 1.0 / f64::from(transform.d);
            let off_x = (-f64::from(transform.tx) * scale.0) * step_x + dx_dev - 0.5;
            let off_y = (-f64::from(transform.ty) * scale.0) * step_y + dy_dev - 0.5;
            blit_axis_scaled_premultiplied(
                &mut self.rgba,
                self.size.width as usize,
                bounds,
                &offscreen.rgba,
                ow,
                oh,
                Clip {
                    left: 0,
                    top: 0,
                    right: ow,
                    bottom: oh,
                },
                step_x,
                step_y,
                off_x,
                off_y,
                alpha,
            );
            return Ok(());
        }
        let dst_w = (bounds.right - bounds.left) as usize;
        let stride = self.size.width as usize * 4;
        let mut row_buf = vec![[0_u8; 4]; dst_w];
        let mut sampler = gradient_map.map(|map| (map.palette().ramp_sampler(), map.strength()));
        for y in bounds.top..bounds.bottom {
            let dly = (y as f64 + 0.5) / scale.0;
            for (col, x) in (bounds.left..bounds.right).enumerate() {
                let dlx = (x as f64 + 0.5) / scale.0;
                let (slx, sly) = inv.map_xy(dlx, dly);
                let fx = slx * scale.0 + dx_dev - 0.5;
                let fy = sly * scale.0 + dy_dev - 0.5;
                row_buf[col] = sample_bilinear_premultiplied(&offscreen.rgba, ow, oh, fx, fy);
            }
            if let Some((sample, strength)) = &mut sampler {
                map_colors(&mut row_buf, sample, *strength)?;
            }
            let start = y as usize * stride + bounds.left as usize * 4;
            let dst_pixels = self.rgba[start..start + dst_w * 4].as_chunks_mut::<4>().0;
            for (dst_pixel, &src_pixel) in dst_pixels.iter_mut().zip(&row_buf) {
                if src_pixel[3] == 0 {
                    continue;
                }
                let layer =
                    src_pixel.map(|v| ((u16::from(v) * u16::from(alpha) + 127) / 255) as u8);
                blend_layer(dst_pixel, layer, blend_mode);
            }
        }
        Ok(())
    }

    fn fill_box(
        &mut self,
        origin: Origin,
        size: Size,
        fill: &Fill,
        (corner_radii, curve): (Corners<Pixels>, solor::CornerCurve),
        scale: RasterScale,
        clip: Clip,
    ) -> Result<()> {
        let left = f64::from(origin.x) * scale.0;
        let top = f64::from(origin.y) * scale.0;
        let width = f64::from(size.width) * scale.0;
        let height = f64::from(size.height) * scale.0;
        let radii = corner_radii.map(|radius| f64::from(radius) * scale.0);
        let top_radius = radii.top_left.max(radii.top_right);
        let bottom_radius = radii.bottom_left.max(radii.bottom_right);
        let Some(mut brush) = brush(fill, origin, size, scale, clip)? else {
            return Ok(());
        };
        // Fully covered opaque spans can be retried serially if a worker is unavailable.
        #[cfg(not(target_arch = "wasm32"))]
        if let Brush::Gradient(_, GradientSpan::Opaque(linear)) = &brush
            && clip.left as f64 >= left
            && clip.right as f64 <= left + width
            && clip.top as f64 - top >= top_radius
            && height - ((clip.bottom - 1) as f64 - top) - 1.0 >= bottom_radius
            && parallel_gradient(
                linear,
                self.rgba.as_chunks_mut::<4>().0,
                self.size.width as usize,
                clip,
            )
        {
            return Ok(());
        }
        let stride = self.size.width as usize * 4;
        for y in clip.top..clip.bottom {
            let dy = y as f64 - top;
            let row_has_arcs = (top_radius > 0.0 && dy < top_radius)
                || (bottom_radius > 0.0 && height - dy - 1.0 < bottom_radius);
            let row_height = ((dy + 1.0).min(height) - dy.max(0.0)).clamp(0.0, 1.0);
            let row_start = y as usize * stride;
            let row = &mut self.rgba
                [row_start + clip.left as usize * 4..row_start + clip.right as usize * 4];
            let pixels = row.as_chunks_mut::<4>().0;
            let local_y = ((dy + 0.5) / scale.0) as f32;
            let local_x = |x: i64| ((x as f64 - left + 0.5) / scale.0) as f32;
            let mut solid_row;
            let brush = match &mut brush {
                Brush::Gradient(sample, GradientSpan::Vertical) => {
                    solid_row = Brush::Solid(sample(0.0, local_y).map_err(Error::other)?);
                    &mut solid_row
                }
                other => other,
            };
            // Between the corners a solid row has uniform coverage, even on a fractional edge.
            let (from, to) = if row_height == 1.0 || matches!(brush, Brush::Solid(_)) {
                let (inset_left, inset_right) =
                    if row_has_arcs && row_height == 1.0 && matches!(brush, Brush::Solid(_)) {
                        corner_insets(radii, curve, dy, height - dy - 1.0)
                    } else if row_has_arcs {
                        let inset = top_radius.max(bottom_radius);
                        (inset, inset)
                    } else {
                        (0.0, 0.0)
                    };
                let from = ((left + inset_left).ceil() as i64).clamp(clip.left, clip.right);
                let to = ((left + width - inset_right).floor() as i64).clamp(from, clip.right);
                (from, to)
            } else {
                (clip.left, clip.left)
            };
            let (leading, rest) = pixels.split_at_mut((from - clip.left) as usize);
            let (middle, trailing) = rest.split_at_mut((to - from) as usize);
            match brush {
                Brush::Solid(c) => {
                    let coverage = (row_height * 255.0).round() as u8;
                    blend_solid_span(middle, *c, coverage);
                }
                Brush::Checkerboard(pattern) => pattern.blend_span(middle, from, y, 255),
                Brush::Stripes(pattern) => pattern.blend_span(middle, from, y, 255),
                Brush::Points(p) => {
                    for (x, pixel) in (from..to).zip(middle) {
                        blend(pixel, p.sample(local_x(x), local_y), 255);
                    }
                }
                Brush::Region(image) => image.blend_span(middle, from, y, scale),
                Brush::Image(image) => image.blend_span(middle, from, y, [left, top], scale),
                Brush::Gradient(_, GradientSpan::Opaque(linear)) => linear
                    .write_span(from as u32, y as u32, middle)
                    .map_err(Error::other)?,
                Brush::Gradient(
                    _,
                    GradientSpan::Horizontal {
                        left: row_left,
                        row,
                    },
                ) => {
                    let offset = (from - *row_left) as usize;
                    let end = offset + middle.len();
                    for (pixel, &c) in middle.iter_mut().zip(&row[offset..end]) {
                        if c.alpha == 255 {
                            *pixel = [c.red, c.green, c.blue, 255];
                        } else {
                            blend(pixel, c, 255);
                        }
                    }
                }
                Brush::Gradient(sample, _) => {
                    for (x, pixel) in (from..to).zip(middle) {
                        let c = sample(local_x(x), local_y).map_err(Error::other)?;
                        if c.alpha == 255 {
                            *pixel = [c.red, c.green, c.blue, 255];
                        } else {
                            blend(pixel, c, 255);
                        }
                    }
                }
            }
            for (start, edge) in [(clip.left, leading), (to, trailing)] {
                for (x, pixel) in (start..).zip(edge) {
                    let dx = x as f64 - left;
                    let coverage = if row_has_arcs {
                        coverage(dx, dy, width, height, row_height, radii, curve)
                    } else {
                        rectangle_coverage(dx, width, row_height)
                    };
                    if coverage != 0 {
                        brush.blend_at(pixel, x, y, [left, top], scale, coverage)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn parallel_gradient(
    linear: &OpaqueLinearGradient<'_>,
    pixels: &mut [[u8; 4]],
    stride: usize,
    clip: Clip,
) -> bool {
    const MAX_WORKERS: usize = 8;
    const MIN_PIXELS_PER_WORKER: usize = 256 * 1024;
    let cols = clip.left as usize..clip.right as usize;
    let height = (clip.bottom - clip.top) as usize;
    let limit = (cols.len() * height / MIN_PIXELS_PER_WORKER)
        .min(MAX_WORKERS)
        .min(height);
    if limit < 2 {
        return false;
    }
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(limit);
    if workers == 1 {
        return false;
    }

    let top = clip.top as usize;
    let rows = &mut pixels[top * stride..clip.bottom as usize * stride];
    let band_rows = height.div_ceil(workers);
    let paint = |i: usize, band: &mut [[u8; 4]]| {
        let first = top + i * band_rows;
        (first..)
            .zip(band.chunks_exact_mut(stride))
            .all(|(y, row)| {
                linear
                    .write_span(clip.left as u32, y as u32, &mut row[cols.clone()])
                    .is_ok()
            })
    };
    let mut completed = [false; MAX_WORKERS];
    std::thread::scope(|scope| {
        let (first, rest) = rows.split_at_mut(band_rows * stride);
        let [caller, workers @ ..] = &mut completed;
        for (i, (band, done)) in rest.chunks_mut(band_rows * stride).zip(workers).enumerate() {
            if std::thread::Builder::new()
                .spawn_scoped(scope, move || *done = paint(i + 1, band))
                .is_err()
            {
                return;
            }
        }
        *caller = paint(0, first);
    });
    completed[..height.div_ceil(band_rows)]
        .iter()
        .all(|&done| done)
}

fn opaque_cover(draw: &Draw, scale: RasterScale, area: Clip) -> Result<Option<solor::Rgba>> {
    let Draw::Fill {
        fill: Fill::Solid(color),
        origin,
        size,
        corner_radii,
        ..
    } = draw
    else {
        return Ok(None);
    };
    if color.alpha != 255
        || draw
            .content_clip()
            .and_then(|c| c.rounded.as_deref())
            .is_some_and(|shapes| {
                shapes
                    .iter()
                    .any(|s| !CornerMask::new(s, scale).covers(area))
            })
    {
        return Ok(None);
    }
    let left = f64::from(origin.x) * scale.0;
    let top = f64::from(origin.y) * scale.0;
    let right = left + f64::from(size.width) * scale.0;
    let bottom = top + f64::from(size.height) * scale.0;
    let inset_x = (area.left as f64 - left).min(right - area.right as f64);
    let inset_y = (area.top as f64 - top).min(bottom - area.bottom as f64);
    if inset_x < 0.0 || inset_y < 0.0 {
        return Ok(None);
    }
    // Either central strip of a rounded rectangle has full coverage.
    let radius = corner_radii
        .top_left
        .max(corner_radii.top_right)
        .max(corner_radii.bottom_left)
        .max(corner_radii.bottom_right);
    if inset_x.max(inset_y) < f64::from(radius) * scale.0 {
        return Ok(None);
    }
    Ok((device_bounds(draw, scale)?.intersect(area) == area).then_some(*color))
}

// Fill coverage includes fractional edge pixels. Text is clipped to rounded layout edges.
pub(super) fn device_bounds(draw: &Draw, scale: RasterScale) -> Result<Clip> {
    let bounds = primitive_bounds(draw, scale)?;
    Ok(clip_to_content(bounds, draw.content_clip(), scale))
}

fn clip_to_content(
    mut bounds: Clip,
    clip: Option<&solor::ContentClip>,
    scale: RasterScale,
) -> Clip {
    if let Some(clip) = clip {
        if let Some(x) = &clip.x {
            bounds.left = bounds.left.max(scale.edge(f64::from(x.start)));
            bounds.right = bounds.right.min(scale.edge(f64::from(x.end)));
        }
        if let Some(y) = &clip.y {
            bounds.top = bounds.top.max(scale.edge(f64::from(y.start)));
            bounds.bottom = bounds.bottom.min(scale.edge(f64::from(y.end)));
        }
    }
    bounds
}

fn is_pure_translation(t: Transform2D) -> bool {
    (t.a - 1.0).abs() < 1e-6
        && t.b.abs() < 1e-6
        && t.c.abs() < 1e-6
        && (t.d - 1.0).abs() < 1e-6
        && t.tx.is_finite()
        && t.ty.is_finite()
}

pub(super) fn draw_bounds(draws: &[Draw], scale: RasterScale) -> Clip {
    let mut total: Option<Clip> = None;
    for draw in draws {
        if let Ok(bounds) = device_bounds(draw, scale)
            && !bounds.empty()
        {
            total = Some(total.map_or(bounds, |old| old.union(bounds)));
        }
    }
    total.unwrap_or(Clip {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    })
}

fn primitive_bounds(draw: &Draw, scale: RasterScale) -> Result<Clip> {
    match draw {
        Draw::ImageBatch { origin, batch, .. } => {
            image_batch::bounds(batch.instances(*origin, scale), scale)
        }
        Draw::ProgressiveBlur { origin, size, .. }
        | Draw::Pixelate { origin, size, .. }
        | Draw::Bloom { origin, size, .. }
        | Draw::LayerPair { origin, size, .. }
        | Draw::BackdropEffect { origin, size, .. } => Ok(scale.bounds(*origin, *size)),
        Draw::Masked { mask, content, .. } => {
            Ok(draw_bounds(content, scale).intersect(draw_bounds(mask, scale)))
        }
        Draw::Group {
            draws, transform, ..
        } => {
            let local = draw_bounds(draws, scale);
            Ok(match transform {
                Some(t) if !t.is_invertible() => Clip {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                Some(t) => transform_clip_bounds(local, *t, scale),
                None => local,
            })
        }
        Draw::Polygon {
            origin, contours, ..
        } => crate::path::PathBounds::new(*origin, contours, scale)?.clip(0.0),
        Draw::Polyline {
            origin,
            contours,
            width,
            ..
        } => crate::polyline::bounds(*origin, contours, *width, scale),
        Draw::Shadow {
            origin,
            size,
            corner_radii,
            shadow,
            ..
        } => Ok(BoxShadowGeometry::new(*origin, *size, *corner_radii, *shadow, scale).bounds()),
        Draw::Host { origin, size, .. }
        | Draw::Svg { origin, size, .. }
        | Draw::Text { origin, size, .. } => Ok(scale.bounds(*origin, *size)),
        Draw::WavyUnderline { origin, size, .. } => {
            box_bounds(*origin, *size, Corners::default(), scale)
        }
        Draw::Border {
            origin,
            size,
            paint,
            ..
        } => box_bounds(*origin, *size, paint.radii, scale),
        #[cfg(any(
            target_os = "android",
            all(target_arch = "wasm32", target_os = "unknown")
        ))]
        Draw::Fill {
            origin, size, fill, ..
        } if crate::underlay::is_cutout(fill) => Ok(scale.bounds(*origin, *size)),
        Draw::Fill {
            origin,
            size,
            corner_radii,
            ..
        }
        | Draw::BackdropBlur {
            origin,
            size,
            corner_radii,
            ..
        } => box_bounds(*origin, *size, *corner_radii, scale),
    }
}

fn box_bounds(
    origin: Origin,
    size: Size,
    corner_radii: Corners<Pixels>,
    scale: RasterScale,
) -> Result<Clip> {
    if !size.width.is_extent()
        || !size.height.is_extent()
        || [
            corner_radii.top_left,
            corner_radii.top_right,
            corner_radii.bottom_right,
            corner_radii.bottom_left,
        ]
        .iter()
        .any(|r| !r.is_extent())
    {
        return Err(Error::other("invalid fill extent"));
    }
    if size.width.get() == 0.0 || size.height.get() == 0.0 {
        return Ok(Clip::canvas(DeviceSize {
            width: 0,
            height: 0,
        }));
    }
    let left = f64::from(origin.x) * scale.0;
    let top = f64::from(origin.y) * scale.0;
    Ok(Clip {
        left: left.floor() as i64,
        right: (left + f64::from(size.width) * scale.0).ceil() as i64,
        top: top.floor() as i64,
        bottom: (top + f64::from(size.height) * scale.0).ceil() as i64,
    })
}

fn map_colors(
    mut row: &mut [[u8; 4]],
    sample: &mut impl FnMut(f32) -> std::result::Result<solor::Rgba, solor::GradientError>,
    strength: f32,
) -> Result<()> {
    while let Some(&source) = row.first() {
        let run = row.iter().take_while(|&&p| p == source).count();
        let (pixels, rest) = row.split_at_mut(run);
        row = rest;
        let [r, g, b, a] = source.map(u32::from);
        if a == 0 {
            continue;
        }
        let luminance = (2126 * r + 7152 * g + 722 * b) as f32 / (10000 * a) as f32;
        let color = sample(luminance).map_err(Error::other)?;
        if a == 255 && color.alpha == 255 && strength == 1.0 {
            pixels.fill([color.red, color.green, color.blue, 255]);
            continue;
        }
        let alpha = color.alpha as f32 * a as f32 / 255.0;
        let mapped = [color.red, color.green, color.blue, 255].map(|v| v as f32 * (alpha / 255.0));
        let result = std::array::from_fn(|i| {
            let original = f32::from(source[i]);
            (original + (mapped[i] - original) * strength).round() as u8
        });
        pixels.fill(result);
    }
    Ok(())
}

fn blend_layer(dst: &mut [u8; 4], src: [u8; 4], mode: solor::BlendMode) {
    match mode {
        solor::BlendMode::Normal => crate::pixels::blend_premultiplied(dst, src),
        solor::BlendMode::Screen => {
            for (dst, src) in dst.iter_mut().zip(src) {
                *dst = src + ((u16::from(*dst) * u16::from(255 - src) + 127) / 255) as u8;
            }
        }
        solor::BlendMode::SourceAtop => {
            let mask = u32::from(dst[3]);
            let remaining = u32::from(255 - src[3]);
            for (d, s) in dst[..3].iter_mut().zip(src) {
                *d = ((u32::from(s) * mask + u32::from(*d) * remaining + 127) / 255) as u8;
            }
        }
        solor::BlendMode::DestinationOut => {
            let remaining = u16::from(255 - src[3]);
            for channel in dst {
                *channel = ((u16::from(*channel) * remaining + 127) / 255) as u8;
            }
        }
        solor::BlendMode::Multiply
        | solor::BlendMode::Darken
        | solor::BlendMode::Lighten
        | solor::BlendMode::Overlay => {
            let sa = u32::from(src[3]);
            let da = u32::from(dst[3]);
            for (dst, src) in dst.iter_mut().zip(src) {
                let d = u32::from(*dst);
                let s = u32::from(src);
                let overlap = match mode {
                    solor::BlendMode::Darken => (s * da).min(d * sa),
                    solor::BlendMode::Lighten => (s * da).max(d * sa),
                    solor::BlendMode::Overlay if 2 * d <= da => 2 * d * s,
                    solor::BlendMode::Overlay => da * sa - 2 * (da - d) * (sa - s),
                    _ => s * d,
                };
                *dst = ((overlap + s * (255 - da) + d * (255 - sa) + 127) / 255) as u8;
            }
        }
    }
}

pub(super) fn common_prefix_len(old: &[Draw], new: &[Draw], start: usize) -> usize {
    let start = start.min(old.len()).min(new.len());
    start
        + old[start..]
            .iter()
            .zip(&new[start..])
            .take_while(|(a, b)| same_draw(a, b))
            .count()
}

fn include_fill_change(
    before: &Draw,
    after: &Draw,
    scale: RasterScale,
    canvas: Clip,
    damage: &mut Damage,
) -> Result<bool> {
    if let (
        Draw::ImageBatch {
            origin,
            clip,
            batch: a,
        },
        Draw::ImageBatch {
            origin: at,
            clip: other_clip,
            batch: b,
        },
    ) = (before, after)
        && clip == other_clip
        && a.image() == b.image()
        && a.sampling() == b.sampling()
    {
        let visible = clip_to_content(canvas, clip.as_deref(), scale);
        image_batch::include_changes(
            a.instances(*origin, scale),
            b.instances(*at, scale),
            scale,
            visible,
            damage,
        )?;
        return Ok(true);
    }
    let (
        Draw::Fill {
            origin,
            size,
            fill: old_fill,
            corner_curve: old_curve,
            corner_radii,
            clip,
        },
        Draw::Fill {
            origin: at,
            size: extent,
            fill: new_fill,
            corner_curve: new_curve,
            corner_radii: radii,
            clip: next_clip,
        },
    ) = (before, after)
    else {
        return Ok(false);
    };
    if origin != at
        || size != extent
        || corner_radii != radii
        || old_curve != new_curve
        || clip != next_clip
    {
        return Ok(false);
    }
    let (Fill::CustomImage(previous), Fill::CustomImage(next)) = (old_fill, new_fill) else {
        return Ok(false);
    };
    let Some(regions) = next.changed_regions_since(previous) else {
        return Ok(false);
    };
    let project = crate::bitmap::region_projection(next, *size, *origin, scale)?;
    let visible = device_bounds(after, scale)?.intersect(canvas);
    for &region in regions {
        damage.include(project(region).intersect(visible));
    }
    Ok(true)
}

fn include_draw_bounds(
    draw: &Draw,
    scale: RasterScale,
    canvas: Clip,
    area: &mut Damage,
) -> Result<()> {
    let bounds = device_bounds(draw, scale)?.intersect(canvas);
    if let Draw::Border {
        origin,
        size,
        paint,
        ..
    } = draw
    {
        for (fill, edge) in paint
            .visible_fills()
            .into_iter()
            .zip(border::edge_clips(*origin, *size, paint, scale, bounds))
        {
            if fill.is_some() {
                area.include(edge);
            }
        }
    } else {
        area.include(bounds);
    }
    Ok(())
}

fn include_changes(
    old: &[Draw],
    new: &[Draw],
    scale: RasterScale,
    canvas: Clip,
    area: &mut Damage,
    on_change: &mut dyn FnMut(usize, &Draw) -> Result<()>,
) -> Result<bool> {
    // Trim matching prefix and suffix, then use bounded lookahead to resynchronize after mid-slice
    // insertions/removals without shifting and dirtying unrelated trailing siblings.
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(before, after)| same_draw(before, after))
        .count();
    let rem_old = &old[prefix..];
    let rem_new = &new[prefix..];
    let suffix = rem_old
        .iter()
        .rev()
        .zip(rem_new.iter().rev())
        .take_while(|(before, after)| same_draw(before, after))
        .count();
    let old = &rem_old[..rem_old.len() - suffix];
    let new = &rem_new[..rem_new.len() - suffix];
    let mut changed = false;
    let mut oi = 0usize;
    let mut ni = 0usize;
    const LOOKAHEAD: usize = 16;

    while oi < old.len() && ni < new.len() {
        let a = &old[oi];
        let b = &new[ni];
        if same_draw(a, b) {
            oi += 1;
            ni += 1;
            continue;
        }
        let rem_o = old.len() - oi;
        let rem_n = new.len() - ni;
        let find_del = || -> Option<usize> {
            let max_k = (rem_o - 1).min(LOOKAHEAD);
            let mut single = None;
            for k in 1..=max_k {
                if same_draw(&old[oi + k], b) {
                    if oi + k + 1 < old.len() && ni + 1 < new.len() {
                        if same_draw(&old[oi + k + 1], &new[ni + 1]) {
                            return Some(k);
                        }
                    } else if rem_o != rem_n && k <= 4 {
                        single.get_or_insert(k);
                    }
                }
            }
            if rem_o != rem_n {
                // Fall back to a short single match if the matching draw sits near a subtree boundary.
                for k in 1..=max_k.min(4) {
                    if same_draw(&old[oi + k], b) {
                        return Some(k);
                    }
                }
            }
            single
        };
        let find_ins = || -> Option<usize> {
            let max_k = (rem_n - 1).min(LOOKAHEAD);
            let mut single = None;
            for k in 1..=max_k {
                if same_draw(a, &new[ni + k]) {
                    if oi + 1 < old.len() && ni + k + 1 < new.len() {
                        if same_draw(&old[oi + 1], &new[ni + k + 1]) {
                            return Some(k);
                        }
                    } else if rem_o != rem_n && k <= 4 {
                        single.get_or_insert(k);
                    }
                }
            }
            if rem_o != rem_n {
                for k in 1..=max_k.min(4) {
                    if same_draw(a, &new[ni + k]) {
                        return Some(k);
                    }
                }
            }
            single
        };
        match (find_del(), find_ins()) {
            (Some(kd), Some(ki)) => {
                if kd < ki || (kd == ki && rem_o > rem_n) {
                    changed = true;
                    for draw in &old[oi..oi + kd] {
                        include_draw_bounds(draw, scale, canvas, area)?;
                    }
                    oi += kd;
                    continue;
                } else {
                    changed = true;
                    for j in 0..ki {
                        on_change(prefix + ni + j, &new[ni + j])?;
                        include_draw_bounds(&new[ni + j], scale, canvas, area)?;
                    }
                    ni += ki;
                    continue;
                }
            }
            (Some(kd), None) => {
                changed = true;
                for draw in &old[oi..oi + kd] {
                    include_draw_bounds(draw, scale, canvas, area)?;
                }
                oi += kd;
                continue;
            }
            (None, Some(ki)) => {
                changed = true;
                for j in 0..ki {
                    on_change(prefix + ni + j, &new[ni + j])?;
                    include_draw_bounds(&new[ni + j], scale, canvas, area)?;
                }
                ni += ki;
                continue;
            }
            (None, None) => {}
        }
        if let (
            Draw::Group {
                clip,
                transform,
                alpha,
                gradient_map,
                blend_mode,
                draws,
            },
            Draw::Group {
                clip: other_clip,
                transform: other_transform,
                alpha: other,
                blend_mode: other_mode,
                gradient_map: other_map,
                draws: children,
            },
        ) = (a, b)
            && clip == other_clip
            && transform.is_none()
            && other_transform.is_none()
            && alpha == other
            && blend_mode == other_mode
            && gradient_map == other_map
        {
            if include_changes(draws, children, scale, canvas, area, &mut |_, _| Ok(()))? {
                changed = true;
                on_change(prefix + ni, b)?;
            }
            oi += 1;
            ni += 1;
            continue;
        }
        changed = true;
        on_change(prefix + ni, b)?;
        #[cfg(feature = "shader")]
        let covered = shader_damage::include(a, b, scale, canvas, area)?
            || border::include_fill_changes(a, b, scale, canvas, area)?
            || include_fill_change(a, b, scale, canvas, area)?;
        #[cfg(not(feature = "shader"))]
        let covered = border::include_fill_changes(a, b, scale, canvas, area)?
            || include_fill_change(a, b, scale, canvas, area)?;
        if !covered {
            include_draw_bounds(a, scale, canvas, area)?;
            include_draw_bounds(b, scale, canvas, area)?;
        }
        oi += 1;
        ni += 1;
    }

    if oi < old.len() || ni < new.len() {
        changed = true;
        for draw in &old[oi..] {
            include_draw_bounds(draw, scale, canvas, area)?;
        }
        for (j, draw) in new[ni..].iter().enumerate() {
            on_change(prefix + ni + j, draw)?;
            include_draw_bounds(draw, scale, canvas, area)?;
        }
    }
    Ok(changed)
}

fn transform_clip_bounds(bounds: Clip, transform: Transform2D, scale: RasterScale) -> Clip {
    if bounds.empty() {
        return Clip {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
    }
    let s = scale.0;
    let corners = [
        (bounds.left as f64 / s, bounds.top as f64 / s),
        (bounds.right as f64 / s, bounds.top as f64 / s),
        (bounds.right as f64 / s, bounds.bottom as f64 / s),
        (bounds.left as f64 / s, bounds.bottom as f64 / s),
    ];
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (x, y) in corners {
        let (tx, ty) = transform.map_xy(x, y);
        min_x = min_x.min(tx * s);
        max_x = max_x.max(tx * s);
        min_y = min_y.min(ty * s);
        max_y = max_y.max(ty * s);
    }
    Clip {
        left: (min_x.floor() as i64).saturating_sub(1),
        top: (min_y.floor() as i64).saturating_sub(1),
        right: (max_x.ceil() as i64).saturating_add(1),
        bottom: (max_y.ceil() as i64).saturating_add(1),
    }
}

fn sample_bilinear_premultiplied(rgba: &[u8], w: i64, h: i64, fx: f64, fy: f64) -> [u8; 4] {
    if fx <= -1.0 || fy <= -1.0 || fx >= w as f64 || fy >= h as f64 {
        return [0, 0, 0, 0];
    }
    let x0 = fx.floor() as i64;
    let y0 = fy.floor() as i64;
    let wx = fx - x0 as f64;
    let wy = fy - y0 as f64;
    let texel = |tx: i64, ty: i64| -> [u8; 4] {
        if tx < 0 || ty < 0 || tx >= w || ty >= h {
            return [0, 0, 0, 0];
        }
        let idx = ((ty * w + tx) as usize) * 4;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    };
    let p00 = texel(x0, y0);
    let p10 = texel(x0 + 1, y0);
    let p01 = texel(x0, y0 + 1);
    let p11 = texel(x0 + 1, y0 + 1);
    let w00 = (1.0 - wx) * (1.0 - wy);
    let w10 = wx * (1.0 - wy);
    let w01 = (1.0 - wx) * wy;
    let w11 = wx * wy;
    std::array::from_fn(|c| {
        let sum = f64::from(p00[c]) * w00
            + f64::from(p10[c]) * w10
            + f64::from(p01[c]) * w01
            + f64::from(p11[c]) * w11;
        sum.round().clamp(0.0, 255.0) as u8
    })
}

struct DirectSvg<'a> {
    origin: Origin,
    size: Size,
    asset: &'a solor::SvgAsset,
    clips: Vec<&'a solor::ContentClip>,
}

fn extract_direct_svg<'a>(draws: &'a [Draw]) -> Option<DirectSvg<'a>> {
    let mut current = draws;
    let mut clips = Vec::new();
    while let [
        Draw::Group {
            clip,
            transform: None,
            alpha: 255,
            gradient_map: None,
            blend_mode: solor::BlendMode::Normal,
            draws: inner,
        },
    ] = current
    {
        if let Some(clip) = clip {
            if clip.rounded.is_some() {
                return None;
            }
            clips.push(clip.as_ref());
        }
        current = inner;
    }
    let [
        Draw::Svg {
            clip,
            origin,
            size,
            asset,
            tint: None,
            rounded_clip: None,
        },
    ] = current
    else {
        return None;
    };
    if let Some(clip) = clip {
        if clip.rounded.is_some() {
            return None;
        }
        clips.push(clip.as_ref());
    }
    Some(DirectSvg {
        origin: *origin,
        size: *size,
        asset,
        clips,
    })
}

#[derive(Clone, Copy)]
struct SampleCol {
    x0: i64,
    wx_q: u32,
    interior: bool,
}

#[allow(clippy::too_many_arguments)]
fn blit_axis_scaled_premultiplied(
    dst_rgba: &mut [u8],
    dst_stride_px: usize,
    bounds: Clip,
    src_rgba: &[u8],
    src_w: i64,
    src_h: i64,
    allowed: Clip,
    step_x: f64,
    step_y: f64,
    off_x: f64,
    off_y: f64,
    alpha: u8,
) {
    let dst_w = (bounds.right - bounds.left) as usize;
    if dst_w == 0 || bounds.bottom <= bounds.top || allowed.empty() {
        return;
    }
    let mut cols = Vec::with_capacity(dst_w);
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    for x in bounds.left..bounds.right {
        let fx = (x as f64 + 0.5) * step_x + off_x;
        min_x = min_x.min(fx);
        max_x = max_x.max(fx);
        if fx <= allowed.left as f64 - 1.0 || fx >= allowed.right as f64 {
            cols.push(SampleCol {
                x0: -2,
                wx_q: 0,
                interior: false,
            });
        } else {
            let x0 = fx.floor() as i64;
            let wx_q = ((fx - x0 as f64) * 256.0).round().clamp(0.0, 256.0) as u32;
            let interior = x0 >= allowed.left && x0 + 1 < allowed.right;
            cols.push(SampleCol { x0, wx_q, interior });
        }
    }
    if max_x <= allowed.left as f64 - 1.0 || min_x >= allowed.right as f64 {
        return;
    }

    let first_interior = cols.iter().position(|c| c.interior).unwrap_or(dst_w);
    let last_interior = cols
        .iter()
        .rposition(|c| c.interior)
        .map_or(first_interior, |i| i + 1)
        .max(first_interior);
    let src_stride_px = src_w as usize;
    let dst_stride_bytes = dst_stride_px * 4;

    #[inline]
    fn write_pixel(dst_pixel: &mut [u8; 4], px_rgba: [u8; 4], alpha: u8) {
        if px_rgba[3] == 0 {
            return;
        }
        if alpha == 255 && px_rgba[3] == 255 {
            *dst_pixel = px_rgba;
        } else {
            let alpha16 = u16::from(alpha);
            let layer = if alpha == 255 {
                px_rgba
            } else {
                px_rgba.map(|v| ((u16::from(v) * alpha16 + 127) / 255) as u8)
            };
            crate::pixels::blend_premultiplied(dst_pixel, layer);
        }
    }

    #[inline]
    fn sample_checked(
        src: &[u8],
        src_stride_px: usize,
        allowed: Clip,
        tx: i64,
        ty: i64,
    ) -> [u8; 4] {
        if tx < allowed.left || ty < allowed.top || tx >= allowed.right || ty >= allowed.bottom {
            return [0, 0, 0, 0];
        }
        let idx = (ty as usize * src_stride_px + tx as usize) * 4;
        [src[idx], src[idx + 1], src[idx + 2], src[idx + 3]]
    }

    #[inline]
    fn bilerp_q8(
        p00: [u8; 4],
        p10: [u8; 4],
        p01: [u8; 4],
        p11: [u8; 4],
        wx: u32,
        wy: u32,
    ) -> [u8; 4] {
        let ix = 256 - wx;
        let iy = 256 - wy;
        let w00 = ix * iy;
        let w10 = wx * iy;
        let w01 = ix * wy;
        let w11 = wx * wy;
        [
            ((u32::from(p00[0]) * w00
                + u32::from(p10[0]) * w10
                + u32::from(p01[0]) * w01
                + u32::from(p11[0]) * w11
                + 32768)
                >> 16) as u8,
            ((u32::from(p00[1]) * w00
                + u32::from(p10[1]) * w10
                + u32::from(p01[1]) * w01
                + u32::from(p11[1]) * w11
                + 32768)
                >> 16) as u8,
            ((u32::from(p00[2]) * w00
                + u32::from(p10[2]) * w10
                + u32::from(p01[2]) * w01
                + u32::from(p11[2]) * w11
                + 32768)
                >> 16) as u8,
            ((u32::from(p00[3]) * w00
                + u32::from(p10[3]) * w10
                + u32::from(p01[3]) * w01
                + u32::from(p11[3]) * w11
                + 32768)
                >> 16) as u8,
        ]
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn blend_checked_span(
        dst_pixels: &mut [[u8; 4]],
        cols: &[SampleCol],
        src_rgba: &[u8],
        src_stride_px: usize,
        allowed: Clip,
        y0: i64,
        wy_q: u32,
        alpha: u8,
    ) {
        for (dst_pixel, &col) in dst_pixels.iter_mut().zip(cols) {
            if col.x0 < allowed.left - 1 {
                continue;
            }
            let p00 = sample_checked(src_rgba, src_stride_px, allowed, col.x0, y0);
            let p10 = sample_checked(src_rgba, src_stride_px, allowed, col.x0 + 1, y0);
            let p01 = sample_checked(src_rgba, src_stride_px, allowed, col.x0, y0 + 1);
            let p11 = sample_checked(src_rgba, src_stride_px, allowed, col.x0 + 1, y0 + 1);
            write_pixel(
                dst_pixel,
                bilerp_q8(p00, p10, p01, p11, col.wx_q, wy_q),
                alpha,
            );
        }
    }

    for y in bounds.top..bounds.bottom {
        let fy = (y as f64 + 0.5) * step_y + off_y;
        if fy <= allowed.top as f64 - 1.0 || fy >= allowed.bottom as f64 {
            continue;
        }
        let y0 = fy.floor() as i64;
        let wy_q = ((fy - y0 as f64) * 256.0).round().clamp(0.0, 256.0) as u32;
        let row_interior = y0 >= allowed.top && y0 + 1 < allowed.bottom && y0 + 1 < src_h;
        let start = y as usize * dst_stride_bytes + bounds.left as usize * 4;
        let dst_pixels = dst_rgba[start..start + dst_w * 4].as_chunks_mut::<4>().0;

        if row_interior {
            let row0 = &src_rgba[y0 as usize * src_stride_px * 4..];
            let row1 = &src_rgba[(y0 + 1) as usize * src_stride_px * 4..];

            blend_checked_span(
                &mut dst_pixels[..first_interior],
                &cols[..first_interior],
                src_rgba,
                src_stride_px,
                allowed,
                y0,
                wy_q,
                alpha,
            );

            for (dst_pixel, &col) in dst_pixels[first_interior..last_interior]
                .iter_mut()
                .zip(&cols[first_interior..last_interior])
            {
                let i0 = col.x0 as usize * 4;
                let p00 = [row0[i0], row0[i0 + 1], row0[i0 + 2], row0[i0 + 3]];
                let p10 = [row0[i0 + 4], row0[i0 + 5], row0[i0 + 6], row0[i0 + 7]];
                let p01 = [row1[i0], row1[i0 + 1], row1[i0 + 2], row1[i0 + 3]];
                let p11 = [row1[i0 + 4], row1[i0 + 5], row1[i0 + 6], row1[i0 + 7]];
                write_pixel(
                    dst_pixel,
                    bilerp_q8(p00, p10, p01, p11, col.wx_q, wy_q),
                    alpha,
                );
            }

            blend_checked_span(
                &mut dst_pixels[last_interior..],
                &cols[last_interior..],
                src_rgba,
                src_stride_px,
                allowed,
                y0,
                wy_q,
                alpha,
            );
        } else {
            blend_checked_span(
                dst_pixels,
                &cols,
                src_rgba,
                src_stride_px,
                allowed,
                y0,
                wy_q,
                alpha,
            );
        }
    }
}

fn rectangle_coverage(x: f64, width: f64, row_height: f64) -> u8 {
    let w = ((x + 1.0).min(width) - x.max(0.0)).clamp(0.0, 1.0);
    (w * row_height * 255.0).round() as u8
}

// Sample only the corner regions.
pub(super) fn coverage(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    row_height: f64,
    radii: Corners<f64>,
    curve: solor::CornerCurve,
) -> u8 {
    let right = width - x;
    let bottom = height - y;
    let touches = |dx: f64, dy: f64, r: f64| r > 0.0 && dx < r && dy < r;
    if !touches(x, y, radii.top_left)
        && !touches(right - 1.0, y, radii.top_right)
        && !touches(right - 1.0, bottom - 1.0, radii.bottom_right)
        && !touches(x, bottom - 1.0, radii.bottom_left)
    {
        return rectangle_coverage(x, width, row_height);
    }

    let inside_corner = |dx: f64, dy: f64, r: f64| curve.contains(dx, dy, r);
    // Moving inward along either axis can only increase corner coverage.
    // Test the extremes of the same sample grid before counting boundary samples.
    let all_corners = |left, top, right, bottom| {
        inside_corner(left, top, radii.top_left)
            && inside_corner(right, top, radii.top_right)
            && inside_corner(right, bottom, radii.bottom_right)
            && inside_corner(left, bottom, radii.bottom_left)
    };
    let (left_min, top_min, right_min, bottom_min) =
        (x + 0.125, y + 0.125, right - 0.875, bottom - 0.875);
    if left_min >= 0.0
        && top_min >= 0.0
        && right_min >= 0.0
        && bottom_min >= 0.0
        && all_corners(left_min, top_min, right_min, bottom_min)
    {
        return 255;
    }
    if !all_corners(x + 0.875, y + 0.875, right - 0.125, bottom - 0.125) {
        return 0;
    }
    let mut inside = 0;
    for sy in [0.125, 0.375, 0.625, 0.875] {
        for sx in [0.125, 0.375, 0.625, 0.875] {
            let (left, top, right, bottom) = (x + sx, y + sy, right - sx, bottom - sy);
            inside += u16::from(
                left >= 0.0
                    && right >= 0.0
                    && top >= 0.0
                    && bottom >= 0.0
                    && all_corners(left, top, right, bottom),
            );
        }
    }
    ((inside * 255 + 8) / 16) as u8
}
