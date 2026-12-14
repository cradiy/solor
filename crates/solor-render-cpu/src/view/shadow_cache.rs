use super::shadow::{interpolates, rasterize};
use crate::pixels::{Clip, Surface, blend, blend_solid_span};
use solor::{Rgba, raster::BoxShadowGeometry};

// Runs store effective opacity, never destination pixels. The same mask can
// move across a changing backdrop or be tinted with a different RGB color.
struct Run {
    y: u16,
    start: u16,
    end: u16,
    alpha: u8,
}

#[derive(PartialEq)]
struct MaskKey {
    base: [f64; 4],
    caster: [f64; 4],
    base_corners: [[f64; 2]; 4],
    caster_corners: [[f64; 2]; 4],
    blur: f64,
    inset: bool,
    alpha: u8,
    phase: i64,
}

impl MaskKey {
    fn new(geometry: &BoxShadowGeometry, bounds: Clip) -> Self {
        let relative = |[l, t, r, b]: [f64; 4]| {
            let x = bounds.left as f64;
            let y = bounds.top as f64;
            [l - x, t - y, r - x, b - y]
        };
        Self {
            base: relative(geometry.base.bounds),
            caster: relative(geometry.caster.bounds),
            base_corners: geometry.base.corners,
            caster_corners: geometry.caster.corners,
            blur: geometry.blur,
            inset: geometry.inset,
            alpha: geometry.color.alpha,
            // Broad outer shadows interpolate on a device-aligned four-pixel grid.
            phase: if interpolates(geometry) {
                bounds.left & 3
            } else {
                0
            },
        }
    }
}

struct Entry {
    key: MaskKey,
    runs: Option<Box<[Run]>>,
    min_runs: usize,
    used: bool,
}

fn paint_mask(runs: &[Run], surface: &mut Surface, bounds: Clip, clip: Clip, mut color: Rgba) {
    color.alpha = 255;
    let top = clip.top - bounds.top;
    let first = runs.partition_point(|run| i64::from(run.y) < top);
    for run in &runs[first..] {
        let y = bounds.top + i64::from(run.y);
        if y >= clip.bottom {
            break;
        }
        let start = (bounds.left + i64::from(run.start)).max(clip.left);
        let end = (bounds.left + i64::from(run.end)).min(clip.right);
        if start < end {
            paint_span(surface, y, start, end, color, run.alpha);
        }
    }
}

#[derive(Default)]
pub(super) struct ShadowCache {
    entries: Vec<Entry>,
    remaining: usize,
}

impl ShadowCache {
    pub(super) fn begin_frame(&mut self, pixel_budget: Option<u64>) {
        // One byte per budgeted surface pixel, capped per renderer.
        const MAX_BYTES: u64 = 2 * 1024 * 1024;
        self.remaining =
            pixel_budget.unwrap_or(MAX_BYTES).min(MAX_BYTES) as usize / size_of::<Run>();
        self.entries.retain_mut(|entry| {
            let count = entry.runs.as_deref().map_or(0, <[Run]>::len);
            if !entry.used || count > self.remaining {
                return false;
            }
            self.remaining -= count;
            entry.used = false;
            true
        });
    }

    pub(super) fn draw(&mut self, geometry: &BoxShadowGeometry, surface: &mut Surface, clip: Clip) {
        let color = geometry.color;
        if color.alpha == 0 {
            return;
        }
        let direct = |surface: &mut Surface| {
            rasterize(geometry, clip, |y, start, end, alpha| {
                if opacity(alpha, color) != 0 {
                    paint_span(surface, y, start, end, color, alpha)
                }
            });
        };
        let bounds = geometry.bounds();
        let width = bounds.right.saturating_sub(bounds.left);
        let height = bounds.bottom.saturating_sub(bounds.top);
        if geometry.blur == 0.
            || (self.remaining == 0 && self.entries.is_empty())
            || width > u16::MAX.into()
            || height > u16::MAX.into()
        {
            return direct(surface);
        }
        let key = MaskKey::new(geometry, bounds);
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.key == key) else {
            direct(surface);
            if self.entries.len() < 64 && self.remaining > 0 {
                self.entries.push(Entry {
                    key,
                    runs: None,
                    min_runs: 1,
                    used: true,
                });
            }
            return;
        };
        entry.used = true;
        if let Some(runs) = &entry.runs {
            return paint_mask(runs, surface, bounds, clip, color);
        }
        // Only capture on reuse, and avoid expanding small damage repairs.
        let visible = (clip.right - clip.left) * (clip.bottom - clip.top);
        if visible * 2 < width * height || self.remaining < entry.min_runs {
            return direct(surface);
        }
        let mut runs: Vec<Run> = Vec::new();
        rasterize(geometry, bounds, |y, start, end, coverage| {
            let alpha = opacity(coverage, color);
            if alpha == 0 {
                return;
            }
            let y = (y - bounds.top) as u16;
            let start = (start - bounds.left) as u16;
            let end = (end - bounds.left) as u16;
            if let Some(last) = runs.last_mut()
                && last.y == y
                && last.end == start
                && last.alpha == alpha
            {
                last.end = end;
            } else {
                // Flush an oversized mask in batches without repeating convolution.
                if runs.len() == self.remaining {
                    paint_mask(&runs, surface, bounds, clip, color);
                    runs.clear();
                    entry.min_runs = self.remaining + 1;
                }
                runs.push(Run {
                    y,
                    start,
                    end,
                    alpha,
                });
            }
        });
        paint_mask(&runs, surface, bounds, clip, color);
        if entry.min_runs <= self.remaining {
            self.remaining -= runs.len();
            entry.runs = Some(runs.into_boxed_slice());
        }
    }
}

fn opacity(coverage: u8, color: Rgba) -> u8 {
    ((u16::from(coverage) * u16::from(color.alpha) + 127) / 255) as u8
}

#[inline]
fn paint_span(surface: &mut Surface, y: i64, start: i64, end: i64, color: Rgba, alpha: u8) {
    let offset = y as usize * surface.size.width as usize;
    let pixels = surface.rgba.as_chunks_mut::<4>().0;
    if end == start + 1 {
        blend(&mut pixels[offset + start as usize], color, alpha);
    } else {
        blend_solid_span(
            &mut pixels[offset + start as usize..offset + end as usize],
            color,
            alpha,
        );
    }
}
