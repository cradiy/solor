use super::*;
use solor::BlurEdge;

struct Tap {
    offset: i64,
    weight: f32,
}

fn kernel(radius: f64) -> Vec<Tap> {
    if radius < 0.5 {
        return Vec::new();
    }
    let count = radius.ceil().min(24.) as i32;
    let mut taps: Vec<Tap> = Vec::with_capacity((2 * count + 1) as usize);
    let mut total = 0.;
    for i in -count..=count {
        let t = f64::from(i) / f64::from(count);
        let offset = (0.5 + t * radius).floor() as i64;
        let weight = (-4.5 * t * t).exp() as f32;
        total += weight;
        if let Some(tap) = taps.last_mut()
            && tap.offset == offset
        {
            tap.weight += weight;
        } else {
            taps.push(Tap { offset, weight });
        }
    }
    for tap in &mut taps {
        tap.weight /= total;
    }
    taps
}

fn filtered(taps: &[Tap], sample: impl Fn(i64) -> [u8; 4]) -> [u8; 4] {
    let mut sum = [0.; 4];
    for tap in taps {
        let color = sample(tap.offset);
        for c in 0..4 {
            sum[c] += f32::from(color[c]) * tap.weight;
        }
    }
    sum.map(|v| v.round() as u8)
}

impl Surface {
    pub(super) fn draw_progressive_blur(
        &mut self,
        content: &[Draw],
        geometry: (Origin, Size),
        settings: solor::ProgressiveBlur,
        bounds: Clip,
        scale: RasterScale,
        replay: &mut Replay<'_>,
    ) -> Result<()> {
        let (origin, size) = geometry;
        let full = scale.bounds(origin, size);
        let region = full.intersect(Clip::canvas(self.size));
        let mut source = Self::capture_region(content, region, scale, replay)?;
        let pixels = source.rgba.as_chunks_mut::<4>().0;
        let width = source.size.width as usize;
        let rows = matches!(settings.edge, BlurEdge::Top | BlurEdge::Bottom);
        let reverse = matches!(settings.edge, BlurEdge::Bottom | BlurEdge::Right);
        let (start, end, along, across, stride, step, base, length) = if rows {
            (
                region.top,
                region.bottom,
                region.left..region.right,
                full.left..full.right,
                width,
                1,
                origin.y,
                size.height,
            )
        } else {
            (
                region.left,
                region.right,
                region.top..region.bottom,
                full.top..full.bottom,
                1,
                width,
                origin.x,
                size.width,
            )
        };
        let extent = f64::from(settings.extent) * scale.0;
        let maximum = f64::from(settings.radius) * scale.0;
        let base = f64::from(base) * scale.0;
        let length = f64::from(length) * scale.0;
        let kernels: Vec<_> = (start..end)
            .map(|depth| {
                let p = depth as f64 + 0.5 - base;
                let distance = if reverse { length - p } else { p };
                let t = (distance / extent).clamp(0., 1.);
                kernel(maximum * (1. - t) * (1. - t) * (1. + 2. * t))
            })
            .collect();
        // The first pass only reads its own row (or column). Keep one line of scratch.
        let mut line = Vec::with_capacity((along.end - along.start) as usize);
        for (d, taps) in kernels
            .iter()
            .enumerate()
            .filter(|(_, taps)| !taps.is_empty())
        {
            line.clear();
            line.extend(
                (0..(along.end - along.start) as usize).map(|i| pixels[d * stride + i * step]),
            );
            for (i, coord) in along.clone().enumerate() {
                pixels[d * stride + i * step] = filtered(taps, |offset| {
                    let p = coord
                        .saturating_add(offset)
                        .clamp(across.start, across.end - 1);
                    if along.contains(&p) {
                        line[(p - along.start) as usize]
                    } else {
                        [0; 4]
                    }
                });
            }
        }
        let depth_bounds = if rows {
            full.top..full.bottom
        } else {
            full.left..full.right
        };
        let dest = self.rgba.as_chunks_mut::<4>().0;
        for y in bounds.top..bounds.bottom {
            for x in bounds.left..bounds.right {
                let (d, coord) = if rows { (y, x) } else { (x, y) };
                let i = (coord - along.start) as usize * step;
                let taps = &kernels[(d - start) as usize];
                let color = if taps.is_empty() {
                    pixels[(d - start) as usize * stride + i]
                } else {
                    filtered(taps, |offset| {
                        let p = d
                            .saturating_add(offset)
                            .clamp(depth_bounds.start, depth_bounds.end - 1);
                        if (start..end).contains(&p) {
                            pixels[(p - start) as usize * stride + i]
                        } else {
                            [0; 4]
                        }
                    })
                };
                crate::pixels::blend_premultiplied(
                    &mut dest[y as usize * self.size.width as usize + x as usize],
                    color,
                );
            }
        }
        Ok(())
    }
}
