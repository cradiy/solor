//! Rasterize the border ring as disjoint spans so translucent joins composite once.
use super::{Brush, SampleGradient, brush};
use crate::pixels::{Surface, blend_premultiplied, blend_solid_span};
use solor::{
    Draw, Fill, ImageCache,
    layout::{Origin, Size},
    raster::{Clip, Damage, RasterScale},
    style::BorderPaint,
};
use std::io::Result;

mod pattern;
use pattern::Pattern;

use solor::raster::RoundedBox;

#[derive(Clone, Copy)]
struct Event {
    x: i64,
    side: usize,
    delta: f64,
}

fn span_events(events: &mut Vec<Event>, side: usize, from: f64, to: f64, weight: f64, clip: Clip) {
    let from = from.max(clip.left as f64);
    let to = to.min(clip.right as f64);
    if from >= to {
        return;
    }
    for (edge, change) in [(from, weight), (to, -weight)] {
        let x = edge.floor() as i64;
        let fraction = edge - x as f64;
        events.push(Event {
            x,
            side,
            delta: change * (1.0 - fraction),
        });
        if fraction > 0.0 {
            events.push(Event {
                x: x + 1,
                side,
                delta: change * fraction,
            });
        }
    }
}

struct Ring {
    outer: RoundedBox,
    inner: RoundedBox,
    widths: [f64; 4],
    patterns: [Option<Pattern>; 4],
}

impl Ring {
    fn row_events(&self, y: i64, active: [bool; 4], clip: Clip, events: &mut Vec<Event>) {
        let row = y as f64;
        let [left, top, right, bottom] = self.outer.bounds;
        let [t, r, b, l] = self.widths;
        // Split at horizontal edges as well as quarter pixels to retain thin fractional rules.
        let mut cuts = [
            row,
            row + 0.25,
            row + 0.5,
            row + 0.75,
            row + 1.0,
            top,
            bottom,
            top + t,
            bottom - b,
        ];
        cuts[5..]
            .iter_mut()
            .for_each(|v| *v = v.clamp(row, row + 1.0));
        cuts.sort_unstable_by(f64::total_cmp);
        for pair in cuts.windows(2) {
            let weight = pair[1] - pair[0];
            if weight == 0.0 {
                continue;
            }
            let sy = (pair[0] + pair[1]) * 0.5;
            let Some((start, end)) = self.outer.span(sy) else {
                continue;
            };
            let (hole_l, hole_r) = self.inner.span(sy).unwrap_or((end, end));
            let ratio = |distance: f64, width: f64| {
                if width > 0.0 {
                    distance / width
                } else {
                    f64::INFINITY
                }
            };
            let upper = ratio(sy - top, t);
            let lower = ratio(bottom - sy, b);
            let middle = if upper <= lower { 0 } else { 2 };
            let depth = upper.min(lower);
            let split = if l + r > 0.0 {
                left + (right - left) * l / (l + r)
            } else {
                left
            };
            let x1 = if l > 0.0 {
                (left + l * depth).min(split)
            } else {
                left
            };
            let x2 = if r > 0.0 {
                (right - r * depth).max(split)
            } else {
                right
            };
            for (side, a, z) in [
                (3, start, x1.min(end)),
                (middle, x1.max(start), x2.min(end)),
                (1, x2.max(start), end),
            ] {
                if active[side] {
                    for (from, to) in [(a, z.min(hole_l)), (a.max(hole_r), z)] {
                        if let Some(pattern) = &self.patterns[side] {
                            pattern.spans(
                                from.max(clip.left as f64),
                                to.min(clip.right as f64),
                                sy,
                                |start, end, coverage| {
                                    span_events(events, side, start, end, weight * coverage, clip)
                                },
                            );
                        } else {
                            span_events(events, side, from, to, weight, clip);
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn edge_clips(
    origin: Origin,
    size: Size,
    paint: &BorderPaint,
    scale: RasterScale,
    clip: Clip,
) -> [Clip; 4] {
    let [x, y] = [origin.x, origin.y].map(|v| f64::from(v) * scale.0);
    let [w, h] = [size.width, size.height].map(f64::from);
    let r = paint.radii.fit_to(size);
    let b = paint.widths;
    let top = b.top.max(r.top_left).max(r.top_right);
    let right = b.right.max(r.top_right).max(r.bottom_right);
    let bottom = b.bottom.max(r.bottom_right).max(r.bottom_left);
    let left = b.left.max(r.bottom_left).max(r.top_left);
    [
        Clip {
            bottom: clip
                .bottom
                .min((y + f64::from(top) * scale.0).ceil() as i64),
            ..clip
        },
        Clip {
            left: clip
                .left
                .max((x + (w - f64::from(right)) * scale.0).floor() as i64),
            ..clip
        },
        Clip {
            top: clip
                .top
                .max((y + (h - f64::from(bottom)) * scale.0).floor() as i64),
            ..clip
        },
        Clip {
            right: clip
                .right
                .min((x + f64::from(left) * scale.0).ceil() as i64),
            ..clip
        },
    ]
}

pub(super) fn include_fill_changes(
    before: &Draw,
    after: &Draw,
    scale: RasterScale,
    canvas: Clip,
    damage: &mut Damage,
) -> Result<bool> {
    let (
        Draw::Border {
            origin,
            size,
            paint,
            clip,
        },
        Draw::Border {
            origin: at,
            size: extent,
            paint: next,
            clip: next_clip,
        },
    ) = (before, after)
    else {
        return Ok(false);
    };
    if origin != at
        || size != extent
        || clip != next_clip
        || paint.widths != next.widths
        || paint.styles != next.styles
        || paint.radii != next.radii
        || paint.corner_curve != next.corner_curve
    {
        return Ok(false);
    }
    let visible = super::device_bounds(after, scale)?.intersect(canvas);
    let edges = edge_clips(*origin, *size, next, scale, visible);
    let fills = paint.visible_fills().into_iter().zip(next.visible_fills());
    for ((old, new), edge) in fills.zip(edges) {
        if edge.empty() || old == new {
            continue;
        }
        #[cfg(feature = "shader")]
        if let (Some(Fill::Shader(a)), Some(Fill::Shader(b))) = (old, new)
            && let Some(regions) = super::shader_damage::changed_regions(a, b)
        {
            let origin = [origin.x, origin.y].map(|v| f64::from(v) * scale.0);
            for region in regions {
                damage.include(
                    super::shader_damage::project(origin, *size, scale, region).intersect(edge),
                );
            }
            continue;
        }
        damage.include(edge);
    }
    Ok(true)
}

impl Surface {
    pub(super) fn draw_border(
        &mut self,
        origin: Origin,
        size: Size,
        paint: &BorderPaint,
        scale: RasterScale,
        clip: Clip,
        images: &mut ImageCache,
    ) -> Result<()> {
        let left = f64::from(origin.x) * scale.0;
        let top = f64::from(origin.y) * scale.0;
        let right = left + f64::from(size.width) * scale.0;
        let bottom = top + f64::from(size.height) * scale.0;
        let w = &paint.widths;
        let [t, r, b, l] = [w.top, w.right, w.bottom, w.left].map(|v| f64::from(v) * scale.0);
        let radii = paint.radii.fit_to(size).map(|v| f64::from(v) * scale.0);
        let radii = [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ];
        let outer = RoundedBox {
            curve: paint.corner_curve,
            bounds: [left, top, right, bottom],
            corners: radii.map(|v| [v, v]),
        };
        let inner = RoundedBox {
            curve: paint.corner_curve,
            bounds: [left + l, top + t, right - r, bottom - b],
            corners: std::array::from_fn(|i| {
                let (x, y) = [(l, t), (r, t), (r, b), (l, b)][i];
                [(radii[i] - x).max(0.0), (radii[i] - y).max(0.0)]
            }),
        };

        let s = paint.styles;
        let styles = [s.top, s.right, s.bottom, s.left];
        let fills = paint.visible_fills();
        let clips = edge_clips(origin, size, paint, scale, clip);
        // A straight, single-sided solid rule uses the ordinary rectangular fill rasterizer.
        if radii == [0.0; 4]
            && [t, r, b, l]
                .into_iter()
                .filter(|width| *width > 0.0)
                .count()
                == 1
            && let Some(i) = fills.iter().position(|f| f.is_some())
            && styles[i] == solor::style::BorderStyle::Solid
            && let Some(fill @ Fill::Solid(_)) = fills[i]
        {
            let mut at = origin;
            let mut extent = size;
            match i {
                0 => extent.height = w.top.min(size.height),
                1 => {
                    extent.width = w.right.min(size.width);
                    at.x += size.width - extent.width;
                }
                2 => {
                    extent.height = w.bottom.min(size.height);
                    at.y += size.height - extent.height;
                }
                _ => extent.width = w.left.min(size.width),
            }
            if !clips[i].empty() {
                self.fill_box(at, extent, fill, Default::default(), scale, clips[i])?;
            }
            return Ok(());
        }
        let mut resolved = [const { None }; 4];
        for (i, fill) in fills.into_iter().enumerate() {
            if !clips[i].empty()
                && let Some(fill) = fill
            {
                resolved[i] = images.resolve_for_paint(fill);
            }
        }
        let mut brushes = [const { None }; 4];
        for (i, fill) in resolved.iter().enumerate() {
            if let Some(fill) = fill {
                brushes[i] = brush(fill, origin, size, scale, clips[i])?;
            }
        }
        let active = std::array::from_fn(|i| brushes[i].is_some());
        let Some(rows) = clips
            .into_iter()
            .zip(active)
            .filter_map(|(clip, enabled)| enabled.then_some(clip))
            .reduce(Clip::union)
        else {
            return Ok(());
        };
        let mut events = Vec::with_capacity(64);
        let widths = [t, r, b, l];
        let patterns = std::array::from_fn(|i| Pattern::new(i, styles[i], &outer, widths, radii));
        let ring = Ring {
            patterns,
            outer,
            inner,
            widths,
        };
        // Beyond both horizontal borders and the corner arcs, the hole separates
        // the two straight sides. Their coverage repeats until the bottom arcs.
        let straight_rows = if ring.inner.bounds[0] < ring.inner.bounds[2]
            && ring.patterns[1].is_none()
            && ring.patterns[3].is_none()
        {
            let first = (top + t.max(radii[0]).max(radii[1])).ceil() as i64;
            let end = (bottom - b.max(radii[2]).max(radii[3])).floor() as i64;
            first..end.min(rows.bottom)
        } else {
            0..0
        };
        for y in rows.top..rows.bottom {
            if y == rows.top || y <= straight_rows.start || y >= straight_rows.end {
                events.clear();
                ring.row_events(y, active, clip, &mut events);
                events.sort_unstable_by_key(|e| e.x);
            }
            let mut weights = [0.0_f64; 4];
            let mut from = clip.left;
            for event in &events {
                if event.x > from {
                    let cover = weights.map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u32);
                    let active = cover.iter().position(|&v| v != 0);
                    if let Some(side) = active {
                        let start = (y as usize * self.size.width as usize + from as usize) * 4;
                        let pixels = self.rgba[start..start + (event.x - from) as usize * 4]
                            .as_chunks_mut::<4>()
                            .0;
                        paint_span(
                            pixels,
                            &mut brushes,
                            cover,
                            side,
                            (from, y),
                            [left, top],
                            scale,
                        )?;
                    }
                }
                weights[event.side] += event.delta;
                from = event.x;
            }
        }
        Ok(())
    }
}

fn paint_span<F: SampleGradient>(
    pixels: &mut [[u8; 4]],
    brushes: &mut [Option<Brush<'_, F>>],
    cover: [u32; 4],
    first: usize,
    (from, y): (i64, i64),
    origin: [f64; 2],
    scale: RasterScale,
) -> Result<()> {
    if cover[first + 1..].iter().all(|v| *v == 0) {
        let brush = brushes[first].as_mut().unwrap();
        let coverage = ((cover[first] + 128) / 257) as u8;
        if let Brush::Solid(c) = brush {
            blend_solid_span(pixels, *c, coverage);
        } else {
            for (x, pixel) in (from..).zip(pixels) {
                brush.blend_at(pixel, x, y, origin, scale, coverage)?;
            }
        }
        return Ok(());
    }
    for (x, pixel) in (from..).zip(pixels) {
        let mut channels = [0u32; 4];
        for (side, &weight) in cover.iter().enumerate().filter(|(_, v)| **v > 0) {
            let mut src = [0; 4];
            brushes[side]
                .as_mut()
                .unwrap()
                .blend_at(&mut src, x, y, origin, scale, 255)?;
            for (sum, c) in channels.iter_mut().zip(src) {
                *sum += weight * u32::from(c);
            }
        }
        blend_premultiplied(
            pixel,
            channels.map(|v| ((v + 32767) / 65535).min(255) as u8),
        );
    }
    Ok(())
}
