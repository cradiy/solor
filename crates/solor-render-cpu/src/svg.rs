use crate::{pixels::Surface, rounded_clip::CornerMask};
use solor::raster::svg::{PreparedSvg, SVG_CACHE_PIXELS, SvgRaster, SvgRegion};
use solor::{
    SvgAsset,
    layout::{Origin, Size},
    raster::{Clip, RasterScale},
};
use std::{collections::VecDeque, io::Result, rc::Rc};

pub(super) struct Viewport {
    pub bounds: (Origin, Size),
    pub scale: RasterScale,
    pub visible: Clip,
    pub corners: Option<CornerMask>,
}

fn multiply_alpha(value: u8, alpha: u8) -> u8 {
    ((u16::from(value) * u16::from(alpha) + 127) / 255) as u8
}

struct Entry {
    region: SvgRaster,
    monochrome: bool,
    pixels: Rc<Vec<u8>>,
}

#[derive(Default)]
pub(super) struct SvgCache {
    pub(super) prepared: PreparedSvg,
    entries: VecDeque<Entry>,
    bytes: usize,
}

const SVG_CACHE_BUDGET: usize = (SVG_CACHE_PIXELS * 4) as usize;

impl SvgCache {
    pub(super) fn contains(&self, raster: &SvgRaster, mask: bool) -> bool {
        self.cached(mask, |cached| cached == raster).is_some()
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.bytes = 0;
    }

    fn cached(
        &self,
        monochrome: bool,
        mut matches: impl FnMut(&SvgRaster) -> bool,
    ) -> Option<&Rc<Vec<u8>>> {
        self.entries
            .iter()
            .rev()
            .find(|e| e.monochrome == monochrome && matches(&e.region))
            .map(|e| &e.pixels)
    }

    fn rasterize(&mut self, region: SvgRaster, monochrome: bool) -> Result<Rc<Vec<u8>>> {
        let pixels = self.prepared.resolve(&region, monochrome)?;
        let bytes = pixels.capacity();
        if bytes <= SVG_CACHE_BUDGET {
            while self.entries.len() >= 128 || self.bytes + bytes > SVG_CACHE_BUDGET {
                let oldest = self.entries.pop_front().expect("nonempty SVG cache");
                self.bytes -= oldest.pixels.capacity();
            }
            self.entries.push_back(Entry {
                region,
                monochrome,
                pixels: Rc::clone(&pixels),
            });
            self.bytes += bytes;
        }
        Ok(pixels)
    }

    pub(super) fn resolve_full(
        &mut self,
        asset: &SvgAsset,
        viewport: Clip,
    ) -> Result<Option<Rc<Vec<u8>>>> {
        let width = viewport.right.abs_diff(viewport.left);
        let height = viewport.bottom.abs_diff(viewport.top);
        if viewport.empty() || width.saturating_mul(height) > SVG_CACHE_PIXELS {
            return Ok(None);
        }
        let region = SvgRaster::new(asset, viewport, viewport)?;
        if let Some(pixels) = self.cached(false, |cached| *cached == region) {
            return Ok(Some(Rc::clone(pixels)));
        }
        self.rasterize(region, false).map(Some)
    }

    pub(super) fn draw(
        &mut self,
        surface: &mut Surface,
        asset: &SvgAsset,
        mut tint: Option<impl crate::mask::MaskPainter>,
        viewport: Viewport,
        damage: Clip,
    ) -> Result<()> {
        let Viewport {
            bounds: viewport,
            scale,
            visible,
            corners,
        } = viewport;
        let mut region = SvgRegion::select(
            asset,
            viewport,
            scale,
            visible,
            surface.size,
            SVG_CACHE_PIXELS,
            u32::MAX,
        )?;
        let monochrome = tint.is_some();
        let size = region.raster.size();
        let pixels = match self.cached(monochrome, |cached| {
            *cached == region.raster || region.reuse_preview(cached, visible)
        }) {
            Some(pixels) => Rc::clone(pixels),
            None => self.rasterize(region.raster, monochrome)?,
        };
        let width = (damage.right - damage.left) as usize;
        let mut masked = Vec::new();
        let mut paint = |y, src: &[u8], opaque| {
            let dest = (y as usize * surface.size.width as usize + damage.left as usize) * 4;
            let row = surface.rgba[dest..dest + width * 4].as_chunks_mut::<4>().0;
            let full = damage.left..damage.right;
            let inner = corners
                .as_ref()
                .map_or(full.clone(), |c| c.interior(y, full));
            for (span, mask) in [
                (damage.left..inner.start, corners.as_ref()),
                (inner.clone(), None),
                (inner.end..damage.right, corners.as_ref()),
            ] {
                if span.is_empty() {
                    continue;
                }
                let from = (span.start - damage.left) as usize;
                let to = (span.end - damage.left) as usize;
                let dest = &mut row[from..to];
                if let Some(paint) = &mut tint {
                    let src = &src[from..to];
                    let alpha = if let Some(mask) = mask {
                        masked.clear();
                        masked.extend(
                            src.iter()
                                .zip(span.clone())
                                .map(|(&a, x)| multiply_alpha(a, mask.coverage(x, y))),
                        );
                        &masked[..]
                    } else {
                        src
                    };
                    paint.paint_row(dest, alpha, span.start, y)?;
                } else {
                    let src = src[from * 4..to * 4].as_chunks::<4>().0;
                    if let Some(mask) = mask {
                        for ((dst, &src), x) in dest.iter_mut().zip(src).zip(span) {
                            let alpha = mask.coverage(x, y);
                            crate::pixels::blend_premultiplied(
                                dst,
                                src.map(|v| multiply_alpha(v, alpha)),
                            );
                        }
                    } else {
                        crate::bitmap::blend_image_row(dest, src, opaque);
                    }
                }
            }
            Ok(())
        };
        if region.density != [1.; 2] {
            let draw = if monochrome {
                crate::bitmap::scaled_rows::<1>
            } else {
                crate::bitmap::scaled_rows::<4>
            };
            return draw(&pixels, size, region.origin, region.density, damage, paint);
        }
        let [left, top] = region.origin.map(|x| x as i64);
        let channels = if monochrome { 1 } else { 4 };
        for y in damage.top..damage.bottom {
            let start = (y - top) as usize * size.width as usize + (damage.left - left) as usize;
            let row = &pixels[start * channels..(start + width) * channels];
            if !crate::bitmap::empty_row(row) {
                paint(y, row, false)?;
            }
        }
        Ok(())
    }
}
