//! Rasterization of a visible region of a scaled SVG.
mod region;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) mod web;
mod zoom;
pub(crate) use zoom::Zoom;

use super::{Clip, DeviceSize, RasterScale};
use crate::{
    SvgAsset,
    element::svg::SvgDocument,
    layout::{Origin, Size},
};
use resvg::tiny_skia::{Pixmap, Transform};
use rustc_hash::FxHashMap;
use std::{
    cell::{Cell, RefCell},
    hash::{Hash, Hasher},
    io::{Error, Result},
    rc::Rc,
    sync::{Arc, Weak},
};

/// Maximum cached crop area, including margins. Larger visible regions omit margins.
pub const SVG_CACHE_PIXELS: u64 = 4 * 1024 * 1024;
const PREVIEW_PIXELS: u64 = 1024 * 1024;

/// Renderer constraints used to select the same crop on a worker as on the render thread.
#[derive(Clone, Copy)]
pub struct SvgRasterLimits {
    /// Area available for cached premultiplied color rasters, in pixels.
    pub color: u64,
    /// Area available for cached coverage masks, in pixels.
    pub mask: u64,
    /// Maximum width or height of a cached raster.
    pub dimension: u32,
}

impl Default for SvgRasterLimits {
    fn default() -> Self {
        Self {
            color: SVG_CACHE_PIXELS,
            mask: SVG_CACHE_PIXELS,
            dimension: u32::MAX,
        }
    }
}

#[derive(Default)]
struct Feedback {
    limits: Cell<SvgRasterLimits>,
    last: RefCell<Option<(Request, crate::Instant)>>,
    cost: Cell<std::time::Duration>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Request {
    raster: SvgRaster,
    mask: bool,
}

/// Window raster state for a single presentation.
#[derive(Default)]
pub struct PreparedSvg {
    feedback: Option<Rc<Feedback>>,
    ready: Option<Box<Ready>>,
}

#[derive(Default)]
struct Ready {
    rasters: FxHashMap<Request, Rc<Vec<u8>>>,
}

impl PreparedSvg {
    /// A frame may replay the same crop into several damage rectangles, even when
    /// the raster is too large for the persistent cache.
    pub fn resolve(&self, raster: &SvgRaster, mask: bool) -> Result<Rc<Vec<u8>>> {
        let render = || raster.rasterize(mask).map(Rc::new);
        let Some(feedback) = &self.feedback else {
            return render();
        };
        let request = Request {
            raster: raster.clone(),
            mask,
        };
        let pixels = if let Some(pixels) = self
            .ready
            .as_ref()
            .and_then(|ready| ready.rasters.get(&request))
        {
            Rc::clone(pixels)
        } else {
            let start = crate::Instant::now();
            let pixels = render()?;
            feedback.cost.set(start.elapsed());
            pixels
        };
        *feedback.last.borrow_mut() = Some((request, crate::Instant::now()));
        Ok(pixels)
    }
}

impl crate::ViewFrame {
    /// Reports the active preview's raster limits and takes any matching background result.
    pub fn take_prepared_svg(&self, limits: impl FnOnce() -> SvgRasterLimits) -> PreparedSvg {
        let prepared = self.zoom.take();
        if let Some(feedback) = &prepared.feedback {
            feedback.limits.set(limits());
        }
        prepared
    }
}

#[derive(Clone)]
struct Tree(Weak<SvgDocument>);

impl PartialEq for Tree {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}
impl Eq for Tree {}
impl Hash for Tree {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.as_ptr().hash(state);
    }
}

/// Identifies pixels of a parsed SVG at one viewport size without retaining its source tree.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SvgRaster {
    tree: Tree,
    viewport: [u64; 2],
    offset: [u64; 2],
    width: u32,
    height: u32,
}

/// Pixel storage and the mapping from the destination to its texels.
pub struct SvgRegion {
    /// Cache key, independent of where the artwork is drawn.
    pub raster: SvgRaster,
    /// Device position of the raster's top left edge.
    pub origin: [f64; 2],
    /// Texels per device pixel. Exact draws map one to one.
    pub density: [f64; 2],
}

// Moving one edge changes the visible span even when the texels stay fixed.
fn crop_span(span: u64, limit: u32, divisions: u64) -> u64 {
    let span = span.min(u64::from(limit));
    let step = span.div_ceil(divisions).next_power_of_two();
    span.next_multiple_of(step).min(u64::from(limit))
}

impl SvgRegion {
    /// Reuses a preview at the same resolution when it still covers the
    /// visible rectangle and the surrounding linear sampling footprint.
    pub fn reuse_preview(&mut self, cached: &SvgRaster, visible: Clip) -> bool {
        if self.density == [1.; 2]
            || cached.tree != self.raster.tree
            || cached.viewport != self.raster.viewport
            || cached.size() != self.raster.size()
        {
            return false;
        }
        if cached.offset == self.raster.offset {
            return true;
        }
        let mut origin = self.origin;
        for (i, start, end, len) in [
            (0, visible.left, visible.right, cached.width),
            (1, visible.top, visible.bottom, cached.height),
        ] {
            let shift = cached.offset[i] as f64 - self.raster.offset[i] as f64;
            let density = self.density[i];
            origin[i] += shift / density;
            if (cached.offset[i] > 0 && (start as f64 - origin[i]) * density < 1.)
                || (cached.offset[i] + u64::from(len) < cached.viewport[i]
                    && (end as f64 - origin[i]) * density > f64::from(len) - 1.)
            {
                return false;
            }
        }
        self.origin = origin;
        self.raster.offset = cached.offset;
        true
    }

    /// Selects a region for a draw, including a stable sampling margin for panning.
    pub fn select(
        asset: &SvgAsset,
        (origin, size): (Origin, Size),
        scale: RasterScale,
        visible: Clip,
        target: DeviceSize,
        cache_pixels: u64,
        max_dimension: u32,
    ) -> Result<Self> {
        if let Some(bounds) = Self::preview_bounds(asset, (origin, size), scale)
            && let Some(region) =
                Self::preview(asset, bounds, visible, target, cache_pixels, max_dimension)
        {
            return Ok(region);
        }
        let viewport = SvgRaster::viewport(scale.bounds(origin, size), size, scale);
        let source = SvgRaster::source(
            asset,
            viewport,
            visible,
            target,
            cache_pixels,
            max_dimension,
        );
        Ok(Self {
            raster: SvgRaster::new(asset, viewport, source)?,
            origin: [source.left as f64, source.top as f64],
            density: [1.; 2],
        })
    }

    /// Returns unsnapped device-space `[x, y, width, height]` for eligible zoom previews.
    pub fn preview_bounds(
        asset: &SvgAsset,
        (origin, size): (Origin, Size),
        scale: RasterScale,
    ) -> Option<[f64; 4]> {
        if !asset.zoom_preview {
            return None;
        }
        let tree = asset.tree();
        let width = f64::from(size.width) * scale.0;
        let height = f64::from(size.height) * scale.0;
        if width.min(height) < 16. || !tree.filters().is_empty() || !tree.masks().is_empty() {
            return None;
        }
        Some([
            f64::from(origin.x) * scale.0,
            f64::from(origin.y) * scale.0,
            width,
            height,
        ])
    }

    fn preview(
        asset: &SvgAsset,
        [x, y, width, height]: [f64; 4],
        visible: Clip,
        target: DeviceSize,
        cache_pixels: u64,
        max_dimension: u32,
    ) -> Option<Self> {
        // Two levels per octave. Keep the continuous mapping separate from the
        // integer cache key so a zoom around a fixed point stays anchored.
        let extent = width.max(height);
        let base = 2f64.powi((extent as u64).checked_ilog2()? as i32);
        let level = if extent < base * 1.5 {
            base * 0.75
        } else {
            base
        };
        struct Window {
            full: f64,
            span: f64,
            margin: f64,
            len: f64,
        }
        let window = |size: f64, start: i64, end: i64, limit: u32| {
            let full = (level * size / extent).round();
            let span = start.abs_diff(end);
            let bucket = crop_span(span, limit, 4) as f64;
            let margin = (bucket / 16.).ceil().max(4.);
            let len = full.min((0.75 * bucket + 2. * margin).ceil());
            Window {
                full,
                span: span as f64,
                margin,
                len,
            }
        };
        let horizontal = window(width, visible.left, visible.right, target.width);
        let vertical = window(height, visible.top, visible.bottom, target.height);
        // Bound the work of a level change to one megapixel, including the pan margin.
        let (w, h) = (horizontal.len, vertical.len);
        let pixels = cache_pixels.min(PREVIEW_PIXELS);
        let fit = (pixels as f64 / (w * h))
            .sqrt()
            .min(f64::from(max_dimension) / w.max(h))
            .min(1.);
        let axis = |origin: f64, size: f64, start: i64, window: Window| {
            let span = window.span;
            let full = (window.full * fit).floor() as i64;
            let len = (window.len * fit).floor() as i64;
            let margin = (window.margin * fit).floor().max(1.);
            // Snapping shifts the center by at most half a step. Use both
            // margins, leaving room for rounding and linear sampling.
            let step = (2. * margin - 4.).max(margin);
            let density = full as f64 / size;
            if len < 1 || (len < full && (len as f64) < span * density + step + 2.) {
                return None;
            }
            // Project the scroll fraction onto the widest span at this level.
            // Zooming about the same point keeps that fraction fixed.
            let offset = if full == len {
                0
            } else {
                let anchor = (start as f64 - origin) / (size - span);
                let travel = (full - len) as f64;
                let snap = ((anchor - 0.5) * (travel + step + 2.) / step).round() * step;
                ((travel / 2. + snap) as i64).clamp(0, full - len)
            };
            Some((
                full,
                offset,
                offset + len,
                origin + offset as f64 / density,
                density,
            ))
        };
        let (w, left, right, x, dx) = axis(x, width, visible.left, horizontal)?;
        let (h, top, bottom, y, dy) = axis(y, height, visible.top, vertical)?;
        let viewport = Clip {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let crop = Clip {
            left,
            top,
            right,
            bottom,
        };
        Some(Self {
            raster: SvgRaster::new(asset, viewport, crop).ok()?,
            origin: [x, y],
            density: [dx, dy],
        })
    }
}

impl SvgRaster {
    /// Keeps the raster extent independent of the fractional scroll offset.
    /// Clip drawing to the rounded destination, which can be one pixel smaller.
    pub fn viewport(destination: Clip, size: Size, scale: RasterScale) -> Clip {
        let width = (f64::from(size.width) * scale.0).ceil() as i64;
        let height = (f64::from(size.height) * scale.0).ceil() as i64;
        // At a half pixel across zero, rounding the two edges away from zero
        // adds a pixel. Keep the positive edge and discard the offscreen surplus.
        let left = destination
            .left
            .max(destination.right.saturating_sub(width));
        let top = destination
            .top
            .max(destination.bottom.saturating_sub(height));
        Clip {
            left,
            top,
            right: left.saturating_add(width),
            bottom: top.saturating_add(height),
        }
    }

    /// Keeps ordinary artwork whole across scroll clips. For magnified artwork,
    /// align a small pan margin to the SVG's own pixel grid at the exact zoom.
    fn source(
        asset: &SvgAsset,
        viewport: Clip,
        visible: Clip,
        target: DeviceSize,
        cache_pixels: u64,
        max_dimension: u32,
    ) -> Clip {
        let area = |r: Clip| {
            r.left
                .abs_diff(r.right)
                .saturating_mul(r.top.abs_diff(r.bottom))
        };
        let fits = |r: Clip| {
            area(r) <= cache_pixels
                && r.left.abs_diff(r.right).max(r.top.abs_diff(r.bottom))
                    <= u64::from(max_dimension)
        };
        let target_pixels = u64::from(target.width) * u64::from(target.height);
        let tree = asset.tree();
        if !tree.filters().is_empty() || !tree.masks().is_empty() {
            return if fits(viewport) { viewport } else { visible };
        }
        if area(viewport) <= target_pixels.saturating_mul(2) && fits(viewport) {
            return viewport;
        }
        let axis = |start: i64, end: i64, origin: i64, far: i64, limit: u32| {
            let span = start.abs_diff(end);
            // Anchor a partially visible edge to the artwork, rounding only the crop.
            if start == origin || end == far {
                let extra = crop_span(span, limit, 8).saturating_sub(span) as i64;
                return if start == origin {
                    (start, end.saturating_add(extra))
                } else {
                    (start.saturating_sub(extra), end)
                };
            }
            let step = (span / 16).max(1);
            let shift = start.abs_diff(origin) % step;
            (
                start.saturating_sub(shift as i64),
                end.saturating_add((step - 1 - shift) as i64),
            )
        };
        let (left, right) = axis(
            visible.left,
            visible.right,
            viewport.left,
            viewport.right,
            target.width,
        );
        let (top, bottom) = axis(
            visible.top,
            visible.bottom,
            viewport.top,
            viewport.bottom,
            target.height,
        );
        let window = viewport.intersect(Clip {
            left,
            top,
            right,
            bottom,
        });
        if fits(window) { window } else { visible }
    }

    /// Only complete rasters with a live source can be reused across arbitrary clips.
    pub fn reusable(&self) -> bool {
        self.viewport == [u64::from(self.width), u64::from(self.height)]
            && self.tree.0.strong_count() != 0
    }

    /// Selects a nonempty device-pixel rectangle within the scaled viewport.
    pub fn new(asset: &SvgAsset, viewport: Clip, visible: Clip) -> Result<Self> {
        if visible.empty() || viewport.intersect(visible) != visible {
            return Err(Error::other("invalid SVG raster region"));
        }
        let extent = |a: i64, b: i64| u32::try_from(a.abs_diff(b)).map_err(Error::other);
        Ok(Self {
            tree: Tree(Arc::downgrade(&asset.document)),
            viewport: [
                viewport.right.abs_diff(viewport.left),
                viewport.bottom.abs_diff(viewport.top),
            ],
            offset: [
                visible.left.abs_diff(viewport.left),
                visible.top.abs_diff(viewport.top),
            ],
            width: extent(visible.left, visible.right)?,
            height: extent(visible.top, visible.bottom)?,
        })
    }

    /// Size of the visible region in device pixels.
    pub fn size(&self) -> DeviceSize {
        DeviceSize {
            width: self.width,
            height: self.height,
        }
    }

    fn rasterize(&self, mask: bool) -> Result<Vec<u8>> {
        let document = self
            .tree
            .0
            .upgrade()
            .ok_or_else(|| Error::other("SVG source released"))?;
        let asset = SvgAsset::from_document(document);
        render_crop(asset.tree(), self.viewport, self.offset, self.size(), mask)
    }

    /// Rasterizes alpha coverage, one byte per device pixel.
    pub fn mask(&self) -> Result<Vec<u8>> {
        self.rasterize(true)
    }

    /// Rasterizes source colors as premultiplied RGBA8.
    pub fn rgba(&self) -> Result<Vec<u8>> {
        self.rasterize(false)
    }
}

fn render_crop(
    tree: &usvg::Tree,
    viewport: [u64; 2],
    offset: [u64; 2],
    size: DeviceSize,
    mask: bool,
) -> Result<Vec<u8>> {
    let mut pixmap = Pixmap::new(size.width, size.height)
        .ok_or_else(|| Error::other("invalid SVG raster extent"))?;
    let source = tree.size();
    let transform = Transform::from_row(
        viewport[0] as f32 / source.width(),
        0.,
        0.,
        viewport[1] as f32 / source.height(),
        -(offset[0] as f32),
        -(offset[1] as f32),
    );
    // Filters and masks can depend on content beyond the cropped group.
    let cropped = viewport != [u64::from(size.width), u64::from(size.height)];
    if cropped && tree.filters().is_empty() && tree.masks().is_empty() {
        region::render(tree, transform, &mut pixmap);
    } else {
        resvg::render(tree, transform, &mut pixmap.as_mut());
    }
    if mask {
        Ok(pixmap.pixels().iter().map(|p| p.alpha()).collect())
    } else {
        Ok(pixmap.take())
    }
}
