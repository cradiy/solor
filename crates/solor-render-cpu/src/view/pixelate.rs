use super::*;

impl Surface {
    pub(super) fn draw_pixelated(
        &mut self,
        content: &[Draw],
        geometry: (Origin, Size),
        settings: solor::Pixelate,
        bounds: Clip,
        scale: RasterScale,
        replay: &mut Replay<'_>,
    ) -> Result<()> {
        let (origin, size) = geometry;
        let domain = scale
            .bounds(origin, size)
            .intersect(Clip::canvas(self.size));
        let source = Self::capture_region(content, domain, scale, replay)?;
        let center = |index: i64, origin: Pixels, extent: Pixels| {
            let origin = f64::from(origin);
            let extent = f64::from(extent);
            let cell = f64::from(settings.cell_size);
            let local = ((index as f64 + 0.5) / scale.0 - origin).max(0.);
            // At a rounded-up edge, select the last nonempty cell.
            let block = (local / cell).floor().min((extent / cell).ceil() - 1.);
            let start = block * cell;
            let center = start + 0.5 * cell.min(extent - start);
            let inset = (0.5 / scale.0).min(extent * 0.5);
            ((origin + center.clamp(inset, extent - inset)) * scale.0).floor() as i64
        };
        let source_pixels = source.rgba.as_chunks::<4>().0;
        let sample = |x: i64, y: i64| {
            if !(domain.left..domain.right).contains(&x)
                || !(domain.top..domain.bottom).contains(&y)
            {
                return [0; 4];
            }
            source_pixels[(y - domain.top) as usize * source.size.width as usize
                + (x - domain.left) as usize]
        };
        let columns: Vec<_> = (bounds.left..bounds.right)
            .map(|x| center(x, origin.x, size.width))
            .collect();
        let dest = self.rgba.as_chunks_mut::<4>().0;
        for y in bounds.top..bounds.bottom {
            let sy = center(y, origin.y, size.height);
            for (x, &sx) in (bounds.left..bounds.right).zip(&columns) {
                let block = sample(sx, sy);
                let original = sample(x, y);
                let mixed = std::array::from_fn(|c| {
                    let v = f32::from(original[c]);
                    (v + settings.strength * (f32::from(block[c]) - v)).round() as u8
                });
                crate::pixels::blend_premultiplied(
                    &mut dest[y as usize * self.size.width as usize + x as usize],
                    mixed,
                );
            }
        }
        Ok(())
    }
}
