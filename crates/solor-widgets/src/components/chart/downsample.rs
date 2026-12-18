//! High-throughput LTTB downsampling, binary visible-range slicing, NaN-gap splitting,
//! curve subdivision, and frame geometry caching for charts.
use std::{ops::Range, rc::Rc};

use solor::{layout::Origin, px};

use super::data::{ChartPoint, CurveMode};

/// Splits `points` into contiguous slices of finite `(x, y)` coordinates separated by `NaN` gaps.
pub fn split_finite_runs(points: &[ChartPoint]) -> Vec<&[ChartPoint]> {
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, pt) in points.iter().enumerate() {
        if pt.is_finite() {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(s) = start.take() {
            runs.push(&points[s..idx]);
        }
    }
    if let Some(s) = start {
        runs.push(&points[s..]);
    }
    runs
}

/// Checks whether finite `x` values in `points` are non-decreasing (allowing fast binary search).
pub(crate) fn is_sorted_by_x(points: &[ChartPoint]) -> bool {
    let mut prev = f64::NEG_INFINITY;
    for pt in points {
        if pt.x.is_finite() {
            if pt.x < prev {
                return false;
            }
            prev = pt.x;
        }
    }
    true
}

/// Returns the subslice index range covering `[x_min, x_max]` plus one neighbor on each side
/// assuming `points` is already sorted ascending by finite `x` (`O(log N)` without scanning).
pub(crate) fn visible_slice_indices_sorted(
    points: &[ChartPoint],
    x_min: f64,
    x_max: f64,
) -> Range<usize> {
    if points.is_empty() || !x_min.is_finite() || !x_max.is_finite() {
        return 0..points.len();
    }
    let lo_bound = x_min.min(x_max);
    let hi_bound = x_min.max(x_max);
    let first_ge = points.partition_point(|p| p.x.is_finite() && p.x < lo_bound);
    let after_le = points.partition_point(|p| !p.x.is_finite() || p.x <= hi_bound);
    let start = first_ge.saturating_sub(1);
    let end = (after_le + 1).min(points.len());
    if start >= end { 0..0 } else { start..end }
}

/// Returns the subslice index range covering `[x_min, x_max]` plus one neighbor on each side
/// so polylines and filled areas clip cleanly across viewport boundaries.
///
/// Uses `O(log N)` binary search when `points` is sorted ascending by `x`, falling back safely
/// to the full range for unsorted sequences.
pub fn visible_slice_indices(points: &[ChartPoint], x_min: f64, x_max: f64) -> Range<usize> {
    if points.is_empty() || !x_min.is_finite() || !x_max.is_finite() || !is_sorted_by_x(points) {
        return 0..points.len();
    }
    visible_slice_indices_sorted(points, x_min, x_max)
}

/// Downsamples `points` into a caller-owned scratch buffer `out`, skipping gap scanning when
/// `has_nan` is known to be `Some(false)`.
pub(crate) fn lttb_downsample_into(
    points: &[ChartPoint],
    target: usize,
    has_nan: Option<bool>,
    out: &mut Vec<ChartPoint>,
) {
    out.clear();
    if points.is_empty() || target == 0 {
        return;
    }
    if points.len() <= target || target < 3 {
        out.extend_from_slice(points);
        return;
    }
    if has_nan == Some(false) {
        out.reserve(target);
        downsample_finite_run(points, target, out);
        return;
    }
    let runs = split_finite_runs(points);
    if runs.is_empty() {
        return;
    }
    let total_finite: usize = runs.iter().map(|r| r.len()).sum();
    if total_finite <= target {
        out.extend_from_slice(points);
        return;
    }

    out.reserve(target + runs.len());
    let run_count = runs.len();
    let mut remaining_budget = target;

    for (run_idx, run) in runs.iter().enumerate() {
        if run_idx > 0 {
            out.push(ChartPoint::gap(run[0].x));
        }
        let share = if run_idx + 1 == run_count {
            remaining_budget
        } else {
            let proportional = ((run.len() as f64 / total_finite as f64) * target as f64)
                .round()
                .max(2.0) as usize;
            proportional.min(remaining_budget)
        };
        remaining_budget = remaining_budget.saturating_sub(share);

        if run.len() <= share || share < 3 {
            let capped = share.min(run.len());
            if capped == 0 {
                continue;
            }
            if capped == 1 {
                out.push(run[0]);
            } else if capped == run.len() {
                out.extend_from_slice(run);
            } else {
                out.push(run[0]);
                out.push(run[run.len() - 1]);
            }
        } else {
            downsample_finite_run(run, share, out);
        }
    }
}

/// Downsamples `points` to at most `target` representative points using Largest-Triangle-Three-Buckets
/// (LTTB), preserving `NaN` gaps and the endpoints and local extrema of each contiguous finite run.
pub fn lttb_downsample(points: &[ChartPoint], target: usize) -> Vec<ChartPoint> {
    let mut out = Vec::new();
    lttb_downsample_into(points, target, None, &mut out);
    out
}

fn downsample_finite_run(data: &[ChartPoint], threshold: usize, out: &mut Vec<ChartPoint>) {
    let n = data.len();
    debug_assert!(n > threshold && threshold >= 3);

    out.push(data[0]);
    let every = (n - 2) as f64 / (threshold - 2) as f64;
    let mut a_idx = 0usize;

    for i in 0..(threshold - 2) {
        let avg_start = (((i + 1) as f64) * every).floor() as usize + 1;
        let avg_end = ((((i + 2) as f64) * every).floor() as usize + 1).min(n);
        let (mut avg_x, mut avg_y, mut avg_len) = (0.0_f64, 0.0_f64, 0usize);
        for pt in &data[avg_start..avg_end] {
            avg_x += pt.x;
            avg_y += pt.y;
            avg_len += 1;
        }
        if avg_len > 0 {
            avg_x /= avg_len as f64;
            avg_y /= avg_len as f64;
        } else {
            let fallback = data[(n - 1).min(avg_start)];
            avg_x = fallback.x;
            avg_y = fallback.y;
        }

        let range_offs = ((i as f64) * every).floor() as usize + 1;
        let range_to = ((((i + 1) as f64) * every).floor() as usize + 1).min(n - 1);
        let point_a = data[a_idx];
        let ax = point_a.x;
        let ay = point_a.y;
        let dx_avg = ax - avg_x;
        let dy_avg = avg_y - ay;
        let base_c = -(dx_avg * ay + dy_avg * ax);

        let mut max_area = -1.0_f64;
        let mut next_a_idx = range_offs;
        for (offset, pt) in data[range_offs..range_to].iter().enumerate() {
            let area = (dx_avg * pt.y + dy_avg * pt.x + base_c).abs();
            if area > max_area {
                max_area = area;
                next_a_idx = range_offs + offset;
            }
        }
        out.push(data[next_a_idx]);
        a_idx = next_a_idx;
    }

    out.push(data[n - 1]);
}

/// Converts anchor sample points in local pixel space into polyline vertices according to `curve`.
pub fn build_polyline_points(points: &[Origin], curve: CurveMode) -> Rc<[Origin]> {
    if points.len() <= 1 || curve == CurveMode::Linear {
        return Rc::from(points);
    }
    match curve {
        CurveMode::Linear => Rc::from(points),
        CurveMode::StepAfter => {
            let mut out = Vec::with_capacity(points.len() * 2 - 1);
            out.push(points[0]);
            for pair in points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                out.push(Origin { x: b.x, y: a.y });
                out.push(b);
            }
            Rc::from(out)
        }
        CurveMode::StepBefore => {
            let mut out = Vec::with_capacity(points.len() * 2 - 1);
            out.push(points[0]);
            for pair in points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                out.push(Origin { x: a.x, y: b.y });
                out.push(b);
            }
            Rc::from(out)
        }
        CurveMode::Smooth => build_monotone_cubic(points),
    }
}

fn build_monotone_cubic(points: &[Origin]) -> Rc<[Origin]> {
    let n = points.len();
    if n < 3 {
        return Rc::from(points);
    }

    let substeps = if n > 160 { 4 } else { 7 };
    let mut slopes = Vec::with_capacity(n - 1);
    let mut dx = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let d = (points[i + 1].x.get() - points[i].x.get()) as f64;
        let dy = (points[i + 1].y.get() - points[i].y.get()) as f64;
        dx.push(d);
        slopes.push(if d.abs() > 1e-6 { dy / d } else { 0.0 });
    }

    let mut tangents = vec![0.0_f64; n];
    tangents[0] = slopes[0];
    tangents[n - 1] = slopes[n - 2];
    for i in 1..(n - 1) {
        if slopes[i - 1] * slopes[i] <= 0.0 {
            tangents[i] = 0.0;
        } else {
            let d0 = dx[i - 1];
            let d1 = dx[i];
            if (d0 + d1).abs() > 1e-6 {
                tangents[i] = (3.0 * (d0 + d1))
                    / ((2.0 * d1 + d0) / slopes[i - 1] + (d1 + 2.0 * d0) / slopes[i]);
            }
        }
    }

    // Fritsch-Carlson overshoot clamping
    for i in 0..(n - 1) {
        let s = slopes[i];
        if s.abs() < 1e-9 {
            tangents[i] = 0.0;
            tangents[i + 1] = 0.0;
        } else {
            let a = tangents[i] / s;
            let b = tangents[i + 1] / s;
            let mag2 = a * a + b * b;
            if mag2 > 9.0 {
                let tau = 3.0 / mag2.sqrt();
                tangents[i] = tau * a * s;
                tangents[i + 1] = tau * b * s;
            }
        }
    }

    let mut out = Vec::with_capacity((n - 1) * substeps + 1);
    out.push(points[0]);
    for i in 0..(n - 1) {
        let x0 = f64::from(points[i].x.get());
        let y0 = f64::from(points[i].y.get());
        let x1 = f64::from(points[i + 1].x.get());
        let y1 = f64::from(points[i + 1].y.get());
        let h = x1 - x0;
        let m0 = tangents[i];
        let m1 = tangents[i + 1];
        for step in 1..=substeps {
            let t = step as f64 / substeps as f64;
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            let x = x0 + h * t;
            let y = h00 * y0 + h10 * h * m0 + h01 * y1 + h11 * h * m1;
            out.push(Origin {
                x: px(x as f32),
                y: px(y as f32),
            });
        }
    }
    Rc::from(out)
}
