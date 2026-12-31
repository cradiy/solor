use std::io::{Error, Result};

use solor::raster::DEFAULT_CPU_PIXEL_BUDGET;
use solor::raster::glyphs::{GlyphContent, GlyphMask as Image, GlyphRasterizer};

use crate::frame::Frame;
use crate::glyph_masks::GlyphMasks;
pub use solor::raster::{Clip, DeviceSize, RasterScale};

/// A tightly packed RGBA8 image in device pixels.
pub struct Surface {
    /// Physical extent of the image.
    pub size: DeviceSize,
    /// Premultiplied RGBA bytes in top-to-bottom row order.
    pub rgba: Vec<u8>,
}

impl Surface {
    /// Draws the clipped frame at unit scale.
    pub fn draw(frame: &Frame, size: DeviceSize, clip: Clip) -> Result<Self> {
        Self::draw_scaled(frame, size, clip, RasterScale::ONE, None)
    }

    /// Draws the clipped frame at unit scale using cached glyph masks.
    pub fn draw_cached(
        frame: &Frame,
        size: DeviceSize,
        clip: Clip,
        cache: &mut GlyphMasks,
    ) -> Result<Self> {
        Self::draw_scaled(frame, size, clip, RasterScale::ONE, Some(cache))
    }

    /// Rasterizes a clipped frame into a fresh surface at the given device scale.
    pub fn draw_scaled(
        frame: &Frame,
        size: DeviceSize,
        clip: Clip,
        scale: RasterScale,
        cache: Option<&mut GlyphMasks>,
    ) -> Result<Self> {
        Self::raster(frame, size, clip, (0, 0), scale, cache)
    }

    /// The caller supplies a nonempty region inside the validated destination.
    pub(super) fn patch(
        frame: &Frame,
        area: Clip,
        scale: RasterScale,
        cache: &mut GlyphMasks,
    ) -> Result<Self> {
        let size = DeviceSize {
            width: (area.right - area.left) as u32,
            height: (area.bottom - area.top) as u32,
        };
        Self::raster(
            frame,
            size,
            Clip::canvas(size),
            (area.left, area.top),
            scale,
            Some(cache),
        )
    }

    /// Rasterizes a device-pixel crop at the given scale and destination offset.
    fn raster(
        frame: &Frame,
        size: DeviceSize,
        clip: Clip,
        origin: (i64, i64),
        scale: RasterScale,
        cache: Option<&mut GlyphMasks>,
    ) -> Result<Self> {
        let mut surface = Self::cleared(size, scale, 255, Some(DEFAULT_CPU_PIXEL_BUDGET))?;
        // Sample a device-pixel crop of the document at the current scale.
        let origin = (
            origin.0,
            origin
                .1
                .saturating_add(scale.edge(f64::from(frame.scroll_y))),
        );
        let viewport = Clip::canvas(size).intersect(clip);
        let mut glyphs = GlyphRasterizer::default();
        let mut text = TextRaster::new(scale, origin, cache, &mut glyphs);
        for draw in &frame.draws {
            text.draw(
                &mut surface,
                draw.origin,
                draw.allocated,
                (&draw.paragraph, None),
                &draw.color.into(),
                viewport,
            )?;
        }
        Ok(surface)
    }

    pub(super) fn cleared(
        size: DeviceSize,
        scale: RasterScale,
        clear_byte: u8,
        budget: Option<u64>,
    ) -> Result<Self> {
        let bytes = Self::byte_len(size, scale, budget)?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(bytes).map_err(Error::other)?;
        rgba.resize(bytes, clear_byte);
        Ok(Self { size, rgba })
    }

    fn byte_len(size: DeviceSize, scale: RasterScale, budget: Option<u64>) -> Result<usize> {
        if !scale.0.is_finite() || scale.0 <= 0.0 {
            return Err(Error::other("invalid raster scale"));
        }
        let pixels = u64::from(size.width) * u64::from(size.height);
        if pixels == 0 {
            return Err(Error::other("empty CPU surface"));
        }
        if let Some(limit) = budget
            && pixels > limit
        {
            return Err(Error::other(format!(
                "CPU surface requires {pixels} pixels, budget is {limit}"
            )));
        }
        usize::try_from(pixels)
            .ok()
            .and_then(|n| n.checked_mul(4))
            .filter(|bytes| *bytes <= isize::MAX as usize)
            .ok_or_else(|| Error::other("RGBA surface exceeds addressable memory"))
    }

    pub(super) fn reset(
        &mut self,
        size: DeviceSize,
        scale: RasterScale,
        clear_byte: u8,
        budget: Option<u64>,
    ) -> Result<()> {
        let bytes = Self::byte_len(size, scale, budget)?;
        // Every pixel will be repainted. Resize the allocation without preserving old rows.
        self.rgba.clear();
        if bytes < self.rgba.capacity() {
            self.rgba.shrink_to(bytes);
        } else {
            self.rgba.try_reserve_exact(bytes).map_err(Error::other)?;
        }
        self.rgba.resize(bytes, clear_byte);
        self.size = size;
        Ok(())
    }

    fn composite(
        &mut self,
        mask: &Image,
        x: i64,
        y: i64,
        clip: Clip,
        paint: &mut impl crate::mask::MaskPainter,
    ) -> Result<()> {
        self.composite_mask(
            &mask.data,
            Clip {
                left: x,
                top: y,
                right: x.saturating_add(i64::from(mask.placement.width)),
                bottom: y.saturating_add(i64::from(mask.placement.height)),
            },
            clip,
            paint,
        )
    }

    fn composite_color(
        &mut self,
        rgba: &[u8],
        extent: Clip,
        clip: Clip,
        opacity: u8,
    ) -> Result<()> {
        let area = clip.intersect(extent);
        if area.empty() || opacity == 0 {
            return Ok(());
        }
        let pitch = (extent.right - extent.left) as usize;
        let expected = pitch
            .checked_mul((extent.bottom - extent.top) as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        if expected != Some(rgba.len()) {
            return Err(Error::other("invalid color glyph buffer length"));
        }
        for py in area.top..area.bottom {
            let src_offset =
                ((py - extent.top) as usize * pitch + (area.left - extent.left) as usize) * 4;
            let len = (area.right - area.left) as usize;
            let dst_offset = (py as usize * self.size.width as usize + area.left as usize) * 4;
            let dst_row = self.rgba[dst_offset..dst_offset + len * 4]
                .as_chunks_mut::<4>()
                .0;
            let src_row = rgba[src_offset..src_offset + len * 4].as_chunks::<4>().0;
            if opacity == 255 {
                for (dst, &src) in dst_row.iter_mut().zip(src_row) {
                    blend_premultiplied(dst, src);
                }
            } else {
                let alpha = u32::from(opacity);
                for (dst, &src) in dst_row.iter_mut().zip(src_row) {
                    if src[3] != 0 {
                        *dst = source_over(*dst, scale_pixel(src, alpha));
                    }
                }
            }
        }
        Ok(())
    }

    fn composite_mask(
        &mut self,
        mask: &[u8],
        extent: Clip,
        clip: Clip,
        paint: &mut impl crate::mask::MaskPainter,
    ) -> Result<()> {
        let area = clip.intersect(extent);
        if area.empty() {
            return Ok(());
        }
        let pitch = (extent.right - extent.left) as usize;
        for py in area.top..area.bottom {
            let offset = (py - extent.top) as usize * pitch + (area.left - extent.left) as usize;
            let len = (area.right - area.left) as usize;
            let dst = (py as usize * self.size.width as usize + area.left as usize) * 4;
            paint.paint_row(
                self.rgba[dst..dst + len * 4].as_chunks_mut::<4>().0,
                &mask[offset..offset + len],
                area.left,
                py,
            )?;
        }
        Ok(())
    }
}

const CHANNEL_PAIR: u32 = 0x00ff00ff;

#[inline]
pub(super) fn blend(pixel: &mut [u8; 4], color: solor::Rgba, coverage: u8) {
    let alpha = (u32::from(coverage) * u32::from(color.alpha) + 127) / 255;
    let src = u32::from_le_bytes([color.red, color.green, color.blue, 255]);
    let dst = u32::from_le_bytes(*pixel);
    let pair = |s, d| {
        divide_channel_pair(
            (s & CHANNEL_PAIR) * alpha + (d & CHANNEL_PAIR) * (255 - alpha) + 0x007f007f,
        )
    };
    *pixel = (pair(src, dst) | (pair(src >> 8, dst >> 8) << 8)).to_le_bytes();
}

pub(super) fn blend_premultiplied(dst: &mut [u8; 4], src: [u8; 4]) {
    match src[3] {
        0 => {}
        255 => *dst = src,
        alpha => {
            let inverse = u16::from(255 - alpha);
            for (dst, src) in dst.iter_mut().zip(src) {
                *dst = src + ((u16::from(*dst) * inverse + 127) / 255) as u8;
            }
        }
    }
}

// Solid spans share one effective alpha across all their destination pixels.
#[inline(never)]
pub(super) fn blend_solid_span(pixels: &mut [[u8; 4]], color: solor::Rgba, coverage: u8) {
    let alpha = (u16::from(coverage) * u16::from(color.alpha) + 127) / 255;
    if alpha == 0 {
        return;
    }
    if alpha == 255 {
        pixels.fill([color.red, color.green, color.blue, 255]);
        return;
    }

    let alpha = u32::from(alpha);
    let inverse = 255 - alpha;
    let source =
        |low, high| (u32::from(low) * alpha + 127) | ((u32::from(high) * alpha + 127) << 16);
    let red_blue = source(color.red, color.blue);
    let green_alpha = source(color.green, 255);
    for pixel in pixels {
        let rgba = u32::from_le_bytes(*pixel);
        let even = (rgba & CHANNEL_PAIR) * inverse + red_blue;
        let odd = ((rgba >> 8) & CHANNEL_PAIR) * inverse + green_alpha;
        *pixel = (divide_channel_pair(even) | (divide_channel_pair(odd) << 8)).to_le_bytes();
    }
}

fn scale_pixel(pixel: [u8; 4], factor: u32) -> u32 {
    let rgba = u32::from_le_bytes(pixel);
    let pair = |channels| divide_channel_pair((channels & CHANNEL_PAIR) * factor + 0x007f007f);
    pair(rgba) | (pair(rgba >> 8) << 8)
}

#[inline]
pub(super) fn source_over(dst: [u8; 4], src: u32) -> [u8; 4] {
    (src + scale_pixel(dst, 255 - (src >> 24))).to_le_bytes()
}

// The capture and destination are both premultiplied. Round after each
// multiplication so masking agrees with drawing the intermediate RGBA8 layer.
pub(super) fn blend_masked_span(dst: &mut [[u8; 4]], src: &[[u8; 4]], mask: &[[u8; 4]]) {
    for ((dst, &src), mask) in dst.iter_mut().zip(src).zip(mask) {
        let source = scale_pixel(src, u32::from(mask[3]));
        *dst = source_over(*dst, source);
    }
}

#[inline(always)]
fn divide_channel_pair(value: u32) -> u32 {
    // Each 16-bit lane is at most 255 * 255 + 127. Dividing by 255
    // uses an exact bias and shift without a carry between lanes.
    let biased = value + 0x00010001;
    ((biased + ((biased >> 8) & CHANNEL_PAIR)) >> 8) & CHANNEL_PAIR
}

pub(super) struct TextRaster<'a> {
    glyphs: &'a mut GlyphRasterizer,
    scratch: Image,
    scale: RasterScale,
    origin: (i64, i64),
    cache: Option<&'a mut GlyphMasks>,
}

impl<'a> TextRaster<'a> {
    pub(super) fn new(
        scale: RasterScale,
        origin: (i64, i64),
        cache: Option<&'a mut GlyphMasks>,
        glyphs: &'a mut GlyphRasterizer,
    ) -> Self {
        Self {
            glyphs,
            scratch: Image::new(),
            scale,
            origin,
            cache,
        }
    }

    pub(super) fn draw(
        &mut self,
        surface: &mut Surface,
        at: solor::layout::Origin,
        allocated: solor::layout::Size,
        (paragraph, span): (&solor::text::Paragraph, Option<&solor::text::GlyphSpan>),
        color: &solor::Ink,
        viewport: Clip,
    ) -> Result<()> {
        let scale = self.scale;
        let origin = self.origin;
        let device = scale.bounds(at, allocated);
        let bounds = viewport.intersect(Clip {
            left: device.left.saturating_sub(origin.0),
            top: device.top.saturating_sub(origin.1),
            right: device.right.saturating_sub(origin.0),
            bottom: device.bottom.saturating_sub(origin.1),
        });
        if bounds.empty() || matches!(color, solor::Ink::Solid(c) if c.alpha == 0) {
            return Ok(());
        }
        let (paint_origin, paint_size) = span
            .and_then(|s| s.gradient_box(at))
            .map_or((at, allocated), |b| (b.origin, b.size));
        let mut paint =
            crate::mask::painter(color, paint_origin, paint_size, scale, origin, bounds)?;
        let document_clip = Clip {
            left: bounds.left.saturating_add(origin.0),
            right: bounds.right.saturating_add(origin.0),
            top: bounds.top.saturating_add(origin.1),
            bottom: bounds.bottom.saturating_add(origin.1),
        };
        if let Some(raster) = &paragraph.platform_raster {
            let clip = span.map_or(document_clip, |s| {
                paragraph.platform_span_clip(s, at, scale, document_clip)
            });
            if clip.empty() {
                return Ok(());
            }
            return raster.rasterize(at, scale, clip, &mut |extent, mask| {
                let pixels = (extent.right - extent.left)
                    .checked_mul(extent.bottom - extent.top)
                    .and_then(|len| usize::try_from(len).ok());
                if extent.empty() || extent.intersect(clip) != extent || pixels != Some(mask.len())
                {
                    return Err(Error::other("invalid platform text mask"));
                }
                surface.composite_mask(
                    mask,
                    Clip {
                        left: extent.left - origin.0,
                        right: extent.right - origin.0,
                        top: extent.top - origin.1,
                        bottom: extent.bottom - origin.1,
                    },
                    bounds,
                    &mut paint,
                )
            });
        }
        let color_opacity = match color {
            solor::Ink::Solid(c) => c.alpha,
            _ => 255,
        };
        self.glyphs.visit(
            paragraph,
            span,
            at,
            scale,
            document_clip,
            |key, [x, y], rasterize| {
                let mask = match self.cache.as_deref_mut() {
                    Some(cache) => cache.resolve(key, &mut self.scratch, rasterize)?,
                    None => {
                        rasterize(&mut self.scratch)?;
                        &self.scratch
                    }
                };
                let left = x
                    .saturating_sub(origin.0)
                    .saturating_add(i64::from(mask.placement.left));
                let top = y
                    .saturating_sub(origin.1)
                    .saturating_sub(i64::from(mask.placement.top));
                match mask.content {
                    GlyphContent::Color => surface.composite_color(
                        &mask.data,
                        Clip {
                            left,
                            top,
                            right: left.saturating_add(i64::from(mask.placement.width)),
                            bottom: top.saturating_add(i64::from(mask.placement.height)),
                        },
                        bounds,
                        color_opacity,
                    ),
                    _ => surface.composite(mask, left, top, bounds, &mut paint),
                }
            },
        )
    }
}

#[cfg(test)]
#[path = "../tests/unit/blend.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/unit/pixels.rs"]
mod pixel_tests;
