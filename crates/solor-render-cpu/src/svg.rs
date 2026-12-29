use crate::{pixels::Surface, rounded_clip::CornerMask};
use solor::raster::svg::SvgRaster;
use solor::{SvgAsset, raster::Clip};
use std::{collections::VecDeque, io::Result, rc::Rc};

pub(super) struct Viewport {
    pub bounds: Clip,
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
    entries: VecDeque<Entry>,
    bytes: usize,
}

const SVG_CACHE_BUDGET: usize = 16 * 1024 * 1024;

impl SvgCache {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.bytes = 0;
    }

    fn resolve(&mut self, region: SvgRaster, monochrome: bool) -> Result<Rc<Vec<u8>>> {
        if let Some(entry) = self
            .entries
            .iter()
            .find(|e| e.region == region && e.monochrome == monochrome)
        {
            return Ok(Rc::clone(&entry.pixels));
        }
        let pixels = Rc::new(if monochrome {
            region.mask()?
        } else {
            region.rgba()?
        });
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
        monochrome: bool,
    ) -> Result<Option<Rc<Vec<u8>>>> {
        if viewport.empty() {
            return Ok(None);
        }
        let width = usize::try_from(viewport.right.abs_diff(viewport.left)).ok();
        let height = usize::try_from(viewport.bottom.abs_diff(viewport.top)).ok();
        let pixel_bytes = if monochrome { 1 } else { 4 };
        let Some(bytes) = width
            .zip(height)
            .and_then(|(w, h)| w.checked_mul(h))
            .and_then(|px| px.checked_mul(pixel_bytes))
        else {
            return Ok(None);
        };
        if bytes > SVG_CACHE_BUDGET {
            return Ok(None);
        }
        let region = SvgRaster::new(asset, viewport, viewport)?;
        self.resolve(region, monochrome).map(Some)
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
            visible,
            corners,
        } = viewport;
        let monochrome = tint.is_some();
        let (pixels, raster_origin, stride) =
            if let Some(full) = self.resolve_full(asset, viewport, monochrome)? {
                (
                    full,
                    (viewport.left, viewport.top),
                    (viewport.right - viewport.left) as usize,
                )
            } else {
                let region = SvgRaster::new(asset, viewport, visible)?;
                let stride = region.size().width as usize;
                let pixels = self.resolve(region, monochrome)?;
                (pixels, (visible.left, visible.top), stride)
            };
        let width = (damage.right - damage.left) as usize;
        let mut masked = Vec::new();
        for y in damage.top..damage.bottom {
            let dest = (y as usize * surface.size.width as usize + damage.left as usize) * 4;
            let row = surface.rgba[dest..dest + width * 4].as_chunks_mut::<4>().0;
            let start =
                (y - raster_origin.1) as usize * stride + (damage.left - raster_origin.0) as usize;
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
                    let src = &pixels[start + from..start + to];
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
                    let src = pixels[(start + from) * 4..(start + to) * 4]
                        .as_chunks::<4>()
                        .0;
                    for ((dst, &src), x) in dest.iter_mut().zip(src).zip(span) {
                        let src = if let Some(mask) = mask {
                            let alpha = mask.coverage(x, y);
                            src.map(|v| multiply_alpha(v, alpha))
                        } else {
                            src
                        };
                        crate::pixels::blend_premultiplied(dst, src);
                    }
                }
            }
        }
        Ok(())
    }
}
