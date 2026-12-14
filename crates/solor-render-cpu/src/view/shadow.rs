//! Scanline convolution of rounded boxes with a compact three-box blur kernel.
use crate::pixels::Clip;
use solor::raster::{BoxShadowGeometry, RoundedBox};
use std::ops::Range;

type Span = (f64, f64);
const EMPTY: Span = (0., 0.);

fn overlap((a, b): Span, (c, d): Span) -> f64 {
    (b.min(d) - a.max(c)).max(0.)
}

pub(super) fn interpolates(geometry: &BoxShadowGeometry) -> bool {
    geometry.blur >= 14.0 && !geometry.inset
}

pub(super) fn rasterize<F: FnMut(Range<i64>, i64, i64, u8)>(
    geometry: &BoxShadowGeometry,
    clip: Clip,
    mut emit: F,
) {
    // Every nonempty horizontal chord contains this interval. In the caster,
    // allow room for the entire blur kernel on both sides of a pixel.
    let chord = |shape: &RoundedBox| {
        let [tl, tr, br, bl] = shape.corners;
        (
            shape.bounds[0] + tl[0].max(bl[0]),
            shape.bounds[2] - tr[0].max(br[0]),
        )
    };
    let base = chord(&geometry.base);
    let caster = chord(&geometry.caster);
    let margin = 1.5 * geometry.blur;
    let uniform_left = base.0.max(caster.0 + margin).ceil() as i64;
    let uniform_right = base.1.min(caster.1 - margin).floor() as i64;
    let top_r = geometry.base.corners[0][1]
        .max(geometry.base.corners[1][1])
        .max(1.0);
    let bot_r = geometry.base.corners[2][1]
        .max(geometry.base.corners[3][1])
        .max(1.0);
    let wide_blur = geometry.blur >= 2.;
    let interpolate_skirt = interpolates(geometry);

    // Rows share a profile only while the base has straight sides and the
    // full blur footprint stays between the caster's rounded corners.
    let [tl, tr, br, bl] = geometry.caster.corners;
    let mid_top = (geometry.base.bounds[1] + top_r)
        .max(geometry.caster.bounds[1] + tl[1].max(tr[1]) + margin)
        .ceil() as i64;
    let mid_bottom = (geometry.base.bounds[3] - bot_r)
        .min(geometry.caster.bounds[3] - bl[1].max(br[1]) - margin)
        .floor() as i64;
    let mut next_y = clip.top;
    while next_y < clip.bottom {
        let y = next_y;
        next_y = if wide_blur && y >= mid_top && y < mid_bottom {
            mid_bottom
                .min(clip.bottom)
                .min(y.saturating_add(i64::from(u8::MAX) + 1))
        } else {
            y + 1
        };
        let row = y as f64;
        let needs_subrows = !wide_blur
            || (row + 1.0 > geometry.base.bounds[1] && row < geometry.base.bounds[1] + top_r)
            || (row + 1.0 > geometry.base.bounds[3] - bot_r && row < geometry.base.bounds[3]);

        let mut bands = [Band::default(); 8];
        let mut count = 0;
        if needs_subrows {
            let mut cuts = [
                row,
                row + 0.25,
                row + 0.5,
                row + 0.75,
                row + 1.,
                geometry.base.bounds[1],
                geometry.base.bounds[3],
                geometry.caster.bounds[1],
                geometry.caster.bounds[3],
            ];
            for sy in &mut cuts[5..] {
                *sy = sy.clamp(row, row + 1.);
            }
            cuts.sort_unstable_by(f64::total_cmp);
            for pair in cuts.windows(2).filter(|p| p[0] < p[1]) {
                let sy = (pair[0] + pair[1]) * 0.5;
                let base_span = geometry.base.span(sy).unwrap_or(EMPTY);
                let caster_span = geometry.caster.span(sy).unwrap_or(EMPTY);
                if count > 0
                    && bands[count - 1].base == base_span
                    && bands[count - 1].caster == caster_span
                {
                    bands[count - 1].bottom = pair[1];
                } else {
                    bands[count] = Band {
                        top: pair[0],
                        bottom: pair[1],
                        base: base_span,
                        caster: caster_span,
                        soft: None,
                    };
                    count += 1;
                }
            }
        } else {
            let sy = row + 0.5;
            let base_span = geometry.base.span(sy).unwrap_or(EMPTY);
            let caster_span = geometry.caster.span(sy).unwrap_or(EMPTY);
            bands[0] = Band {
                top: row,
                bottom: row + 1.,
                base: base_span,
                caster: caster_span,
                soft: None,
            };
            count = 1;
        }
        let bands = &mut bands[..count];
        let mut solid_left = f64::NEG_INFINITY;
        let mut solid_right = f64::INFINITY;
        let mut base_min_x = f64::INFINITY;
        let mut base_max_x = f64::NEG_INFINITY;
        for band in &mut *bands {
            let (left, right) = band.base;
            solid_left = solid_left.max(left);
            solid_right = solid_right.min(right);
            if left < right {
                base_min_x = base_min_x.min(left);
                base_max_x = base_max_x.max(right);
            }
            if geometry.blur > 0. {
                band.soft = Some(BlurRow::new(
                    &geometry.caster,
                    band.top,
                    band.bottom,
                    geometry.blur,
                ));
            }
        }
        // Only pixels fully inside or outside the silhouette can share a
        // whole-row kernel. At the edge each band needs its own vertical weights.
        let full_row;
        let whole = if let [band] = &*bands {
            band.soft.as_ref()
        } else if wide_blur {
            full_row = BlurRow::new(&geometry.caster, row, row + 1., geometry.blur);
            Some(&full_row)
        } else {
            None
        };
        let interior = (solid_left, solid_right);
        let has_base_x = base_min_x < base_max_x;
        let alpha_at = |x: i64| {
            let pixel = (x as f64, x as f64 + 1.);
            if let Some(soft) = whole {
                let outside = pixel.1 <= base_min_x || pixel.0 >= base_max_x;
                let inside = pixel.0 >= interior.0 && pixel.1 <= interior.1;
                if outside || inside {
                    if geometry.inset != inside {
                        return 0;
                    }
                    let ink = soft.coverage(pixel, geometry.blur);
                    return (255. * if inside { 1. - ink } else { ink }).round() as u8;
                }
            }
            let coverage: f64 = bands
                .iter()
                .map(|b| b.coverage(pixel, geometry.blur, geometry.inset))
                .sum();
            (coverage * 255.).round() as u8
        };
        let run_exact = |emit: &mut F, rx0: i64, rx1: i64| {
            for x in rx0..rx1 {
                let alpha = alpha_at(x);
                if alpha > 0 {
                    emit(y..next_y, x, x + 1, alpha);
                }
            }
        };
        let run_interp = |emit: &mut F, rx0: i64, rx1: i64, soft: &BlurRow| {
            if rx0 >= rx1 {
                return;
            }
            // Grid points may fall under the box. Interpolate the unmasked shadow.
            let sample = |x: i64| {
                (soft.coverage((x as f64, x as f64 + 1.), geometry.blur) * 255.).round() as u8
            };
            let mut gx = rx0 & !3;
            let mut a0 = sample(gx);
            while gx < rx1 {
                let gx_next = gx + 4;
                let a1 = sample(gx_next);
                if a0 != 0 || a1 != 0 {
                    let s0 = gx.max(rx0);
                    let s1 = gx_next.min(rx1);
                    for x in s0..s1 {
                        let k = (x - gx) as i32;
                        let alpha = ((i32::from(a0) * (4 - k) + i32::from(a1) * k + 2) >> 2) as u8;
                        if alpha > 0 {
                            emit(y..next_y, x, x + 1, alpha);
                        }
                    }
                }
                gx = gx_next;
                a0 = a1;
            }
        };
        let mut run = |start: i64, end: i64| {
            if start >= end {
                return;
            }
            let from = uniform_left.clamp(start, end);
            let to = uniform_right.clamp(from, end);
            if from < to {
                emit(y..next_y, from, to, alpha_at(from));
            }
            for (seg0, seg1) in [(start, from), (to, end)] {
                if seg0 >= seg1 {
                    continue;
                }
                let Some(soft) = whole.filter(|_| interpolate_skirt) else {
                    run_exact(&mut emit, seg0, seg1);
                    continue;
                };
                if !has_base_x {
                    run_interp(&mut emit, seg0, seg1, soft);
                } else {
                    let exact_lo = (base_min_x.floor() as i64).clamp(seg0, seg1);
                    let exact_hi = (base_max_x.ceil() as i64).clamp(exact_lo, seg1);
                    run_interp(&mut emit, seg0, exact_lo, soft);
                    run_exact(&mut emit, exact_lo, exact_hi);
                    run_interp(&mut emit, exact_hi, seg1, soft);
                }
            }
        };
        // A rounded box is convex. Inside the common chord, even the full
        // blur footprint is inside the inset shadow's transparent hole.
        if geometry.inset {
            let upper = geometry.caster.span(row - margin).unwrap_or(EMPTY);
            let lower = geometry.caster.span(row + 1. + margin).unwrap_or(EMPTY);
            solid_left = upper.0.max(lower.0) + margin;
            solid_right = upper.1.min(lower.1) - margin;
        }
        let left = solid_left.ceil() as i64;
        let right = solid_right.floor() as i64;
        if left < right {
            run(clip.left, clip.right.min(left));
            run(clip.left.max(right), clip.right);
        } else {
            run(clip.left, clip.right);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Band {
    top: f64,
    bottom: f64,
    base: Span,
    caster: Span,
    soft: Option<BlurRow>,
}

impl Band {
    fn coverage(&self, pixel: Span, blur: f64, inset: bool) -> f64 {
        let ink = |left: f64, right: f64| {
            if left >= right {
                0.
            } else if let Some(row) = &self.soft {
                row.coverage((left, right), blur)
            } else {
                overlap((left, right), self.caster)
            }
        };
        let start = pixel.0.max(self.base.0);
        let end = pixel.1.min(self.base.1);
        let area = if inset {
            (end - start).max(0.) - ink(start, end)
        } else if start >= end {
            ink(pixel.0, pixel.1)
        } else {
            ink(pixel.0, start) + ink(end, pixel.1)
        };
        (self.bottom - self.top) * area
    }
}

// The sum of three unit-width box filters has standard deviation 0.5 and support [-1.5,1.5].
fn cdf(x: f64) -> f64 {
    let t = x.abs();
    let tail = if t >= 1.5 {
        0.
    } else if t >= 0.5 {
        (1.5 - t).powi(3) / 6.
    } else {
        0.5 - 0.75 * t + t.powi(3) / 3.
    };
    if x < 0. { tail } else { 1. - tail }
}

// Integral of the kernel CDF with respect to physical distance, for fractional pixel coverage.
fn integrated(x: f64, blur: f64) -> f64 {
    let t = x.abs() / blur;
    if t >= 1.5 {
        return x.max(0.);
    }
    let tail = ((1.5 - t).powi(4) - 3. * (0.5 - t).max(0.).powi(4)) / 24.;
    x.max(0.) + blur * tail
}

// Integrate an edge over the visible part of a pixel. For broad kernels
// the midpoint also avoids subtracting nearly equal antiderivatives.
fn edge_integral(d: f64, length: f64, blur: f64) -> f64 {
    if d >= 1.5 * blur {
        length
    } else if d + length <= -1.5 * blur {
        0.
    } else if blur >= 4. * length {
        length * cdf((d + 0.5 * length) / blur)
    } else {
        integrated(d + length, blur) - integrated(d, blur)
    }
}

#[derive(Clone, Copy)]
struct BlurRow {
    spans: [(Span, f64); 12],
    count: usize,
}

impl BlurRow {
    fn new(shape: &RoundedBox, y0: f64, y1: f64, blur: f64) -> Self {
        let mut row = Self {
            spans: [(EMPTY, 0.); 12],
            count: 0,
        };
        let top = shape.bounds[1].max(y0 - 1.5 * blur);
        let bottom = shape.bounds[3].min(y1 + 1.5 * blur);
        if top >= bottom {
            return row;
        }
        let steps = if shape.corners == [[0.; 2]; 4] {
            1
        } else if blur >= 4.0 {
            6
        } else {
            row.spans.len()
        };
        let step = (bottom - top) / steps as f64;
        let cumulative = |at: f64| edge_integral(at - y1, y1 - y0, blur) / (y1 - y0);
        let mut previous = cumulative(top);
        for index in 0..steps {
            let sy = top + (index as f64 + 0.5) * step;
            let next = cumulative(top + (index + 1) as f64 * step);
            if let Some(span) = shape.span(sy) {
                if row.count > 0 && row.spans[row.count - 1].0 == span {
                    row.spans[row.count - 1].1 += next - previous;
                } else {
                    row.spans[row.count] = (span, next - previous);
                    row.count += 1;
                }
            }
            previous = next;
        }
        row
    }

    fn coverage(&self, (x, end): Span, blur: f64) -> f64 {
        self.spans[..self.count]
            .iter()
            .map(|&((l, r), weight)| {
                if end <= l - 1.5 * blur || x >= r + 1.5 * blur {
                    0.
                } else {
                    weight
                        * (edge_integral(x - l, end - x, blur)
                            - edge_integral(x - r, end - x, blur))
                }
            })
            .sum()
    }
}
