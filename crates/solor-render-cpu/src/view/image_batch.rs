use super::{
    Clip, Corners, Damage, Error, Fill, Origin, RasterScale, Result, Size, Surface, box_bounds,
};
use solor::ImageBatch;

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
                    );
                }
            } else {
                let fill = batch.region(source).map_err(Error::other)?;
                self.fill_box(
                    at,
                    size,
                    &Fill::Image(fill),
                    Corners::default(),
                    scale,
                    area,
                )?;
            }
        }

        Ok(())
    }
}
