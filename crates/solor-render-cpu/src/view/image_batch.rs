use super::{
    Clip, Corners, Damage, Error, Fill, Origin, RasterScale, Result, Size, Surface, box_bounds,
};
use solor::{ImageAsset, ImageBatch, ImageSampling};

type Instance = (Origin, Size, Clip);

pub(super) fn bounds(
    mut items: impl Iterator<Item = Instance>,
    scale: RasterScale,
) -> Result<Clip> {
    let (at, size, _) = items
        .next()
        .ok_or_else(|| Error::other("empty image batch"))?;
    let first = box_bounds(at, size, Corners::default(), scale)?;
    items.try_fold(first, |bounds, (at, size, _)| {
        Ok(bounds.union(box_bounds(at, size, Corners::default(), scale)?))
    })
}

// Trim stable instances on either side of an edit, including insertions and removals.
pub(super) fn include_changes<I>(
    old: I,
    new: I,
    scale: RasterScale,
    visible: Clip,
    damage: &mut Damage,
) -> Result<()>
where
    I: ExactSizeIterator<Item = Instance> + DoubleEndedIterator + Clone,
{
    let prefix = old
        .clone()
        .zip(new.clone())
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = old
        .clone()
        .skip(prefix)
        .rev()
        .zip(new.clone().skip(prefix).rev())
        .take_while(|(a, b)| a == b)
        .count();
    for items in [old, new] {
        let changed = items.len() - prefix - suffix;
        if changed != 0 {
            damage.include(bounds(items.skip(prefix).take(changed), scale)?.intersect(visible));
        }
    }
    Ok(())
}

impl Surface {
    pub(super) fn draw_image_batch(
        &mut self,
        batch: &ImageBatch,
        origin: Origin,
        scale: RasterScale,
        bounds: Clip,
    ) -> Result<()> {
        let mut columns = [0usize; 128];
        for (at, size, source) in batch.instances(origin, scale) {
            let area = box_bounds(at, size, Corners::default(), scale)?.intersect(bounds);
            if area.empty() {
                continue;
            }
            let left = f64::from(at.x) * scale.0;
            let top = f64::from(at.y) * scale.0;
            if left.fract() == 0.
                && top.fract() == 0.
                && f64::from(size.width) * scale.0 == (source.right - source.left) as f64
                && f64::from(size.height) * scale.0 == (source.bottom - source.top) as f64
            {
                let image = batch.image();
                let stride = image.dimensions().width as usize;
                let dst_stride = self.size.width as usize;
                let pixels = self.rgba.as_chunks_mut::<4>().0;
                let width = (area.right - area.left) as usize;
                let x = (source.left + area.left - left as i64) as usize;
                for y in area.top..area.bottom {
                    let src = (source.top + y - top as i64) as usize * stride + x;
                    let dst = y as usize * dst_stride + area.left as usize;
                    crate::bitmap::blend_image_row(
                        &mut pixels[dst..dst + width],
                        &image.pixels()[src..src + width],
                        image.is_opaque(),
                    );
                }
            } else if batch.sampling() == ImageSampling::Nearest
                && let Some(offsets) = columns.get_mut(..(area.right - area.left) as usize)
            {
                self.draw_nearest(batch.image(), (at, size, source), scale, area, offsets);
            } else {
                let fill = batch.region(source).map_err(Error::other)?;
                self.fill_box(
                    at,
                    size,
                    &Fill::Image(fill),
                    (Corners::default(), Default::default()),
                    scale,
                    area,
                )?;
            }
        }

        Ok(())
    }

    // Small sprites share column scratch across the batch. Only the outside
    // pixels need fractional coverage, even when a repair clips the sprite.
    fn draw_nearest(
        &mut self,
        image: &ImageAsset,
        (at, size, source): Instance,
        scale: RasterScale,
        area: Clip,
        columns: &mut [usize],
    ) {
        let left = f64::from(at.x) * scale.0;
        let top = f64::from(at.y) * scale.0;
        let width = f64::from(size.width) * scale.0;
        let height = f64::from(size.height) * scale.0;
        let src_w = (source.right - source.left) as usize;
        let src_h = (source.bottom - source.top) as usize;
        let sx = src_w as f64 / f64::from(size.width);
        let sy = src_h as f64 / f64::from(size.height);
        let from = (left.ceil() as i64).clamp(area.left, area.right);
        let to = ((left + width).floor() as i64).clamp(from, area.right);
        let start = (from - area.left) as usize;
        let end = (to - area.left) as usize;
        for (x, col) in (area.left..).zip(columns.iter_mut()) {
            *col = (((x as f64 + 0.5 - left) / scale.0 * sx) as usize).min(src_w - 1);
        }
        let stride = image.dimensions().width as usize;
        let pixels = self.rgba.as_chunks_mut::<4>().0;
        for y in area.top..area.bottom {
            let dy = y as f64 - top;
            let row_height = ((dy + 1.0).min(height) - dy.max(0.0)).clamp(0.0, 1.0);
            let row = (((dy + 0.5) / scale.0 * sy) as usize).min(src_h - 1);
            let index = (source.top as usize + row) * stride + source.left as usize;
            let src = &image.pixels()[index..index + src_w];
            let dst = y as usize * self.size.width as usize + area.left as usize;
            let dst = &mut pixels[dst..dst + columns.len()];
            let edge = |i: usize, pixel: &mut [u8; 4]| {
                let dx = (area.left + i as i64) as f64 - left;
                let coverage = super::rectangle_coverage(dx, width, row_height);
                crate::bitmap::blend_sample(pixel, src[columns[i]], coverage);
            };
            if row_height != 1.0 {
                for (i, pixel) in dst.iter_mut().enumerate() {
                    edge(i, pixel);
                }
                continue;
            }
            if start != 0 {
                edge(0, &mut dst[0]);
            }
            for (pixel, &x) in dst[start..end].iter_mut().zip(&columns[start..end]) {
                crate::pixels::blend_premultiplied(pixel, src[x]);
            }
            if end < dst.len() {
                edge(end, &mut dst[end]);
            }
        }
    }
}
