//! Numeric and categorical coordinate scales plus automatic nice-tick generation.
use solor::SharedString;

const MAX_TICKS: usize = 32;

/// Closed finite numeric range `[min, max]` for an axis domain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericDomain {
    /// Lower bound of the domain.
    pub min: f64,
    /// Upper bound of the domain.
    pub max: f64,
}

impl NumericDomain {
    /// Creates a domain from two finite bounds, ordering them automatically.
    pub fn new(a: f64, b: f64) -> Option<Self> {
        if !a.is_finite() || !b.is_finite() {
            return None;
        }
        Some(if a <= b {
            Self { min: a, max: b }
        } else {
            Self { min: b, max: a }
        })
    }

    /// Computes the bounding domain of all finite values in `values`.
    pub fn from_values(values: impl IntoIterator<Item = f64>) -> Option<Self> {
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        let mut any = false;
        for value in values {
            if value.is_finite() {
                min = min.min(value);
                max = max.max(value);
                any = true;
            }
        }
        any.then_some(Self { min, max })
    }

    /// Returns the union covering both `self` and `other`.
    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    /// Non-negative distance between `min` and `max`.
    pub fn span(self) -> f64 {
        (self.max - self.min).max(0.0)
    }

    /// Expands this domain to ensure `0.0` is included.
    pub fn include_zero(self) -> Self {
        Self {
            min: self.min.min(0.0),
            max: self.max.max(0.0),
        }
    }

    /// Ensures the domain has non-zero span by expanding collapsed bounds cleanly.
    pub fn normalize(self) -> Self {
        if self.span() > f64::EPSILON {
            return self;
        }
        let v = self.min;
        if v.abs() < 1e-9 {
            Self {
                min: -1.0,
                max: 1.0,
            }
        } else if v > 0.0 {
            Self {
                min: 0.0,
                max: v * 1.2,
            }
        } else {
            Self {
                min: v * 1.2,
                max: 0.0,
            }
        }
    }

    /// Adds proportional headroom (`fraction` of span) to both ends of the domain.
    pub fn padded(self, fraction: f64) -> Self {
        let norm = self.normalize();
        let pad = norm.span() * fraction.max(0.0);
        let min = if self.min == 0.0 && norm.min == 0.0 {
            0.0
        } else {
            norm.min - pad
        };
        let max = if self.max == 0.0 && norm.max == 0.0 {
            0.0
        } else {
            norm.max + pad
        };
        Self { min, max }.normalize()
    }
}

fn nice_number(range: f64, round: bool) -> f64 {
    if !range.is_finite() || range <= 0.0 {
        return 1.0;
    }
    let exponent = range.log10().floor();
    let fraction = range / 10.0_f64.powf(exponent);
    let nice_fraction = if round {
        if fraction < 1.5 {
            1.0
        } else if fraction < 3.0 {
            2.0
        } else if fraction < 7.0 {
            5.0
        } else {
            10.0
        }
    } else if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice_fraction * 10.0_f64.powf(exponent)
}

/// Generates clean, human-readable tick positions spanning `[min, max]`.
pub fn nice_ticks(min: f64, max: f64, target_count: usize) -> Vec<f64> {
    let Some(domain) = NumericDomain::new(min, max).map(NumericDomain::normalize) else {
        return vec![0.0, 1.0];
    };
    let count = target_count.clamp(2, MAX_TICKS);
    let span = nice_number(domain.span(), false);
    let step = nice_number(span / (count - 1) as f64, true);
    if !step.is_finite() || step <= 0.0 {
        return vec![domain.min, domain.max];
    }

    let start_idx = (domain.min / step).floor() as i64;
    let end_idx = (domain.max / step).ceil() as i64;
    let mut ticks =
        Vec::with_capacity(((end_idx - start_idx + 1).clamp(2, MAX_TICKS as i64)) as usize);
    let mut idx = start_idx;
    while idx <= end_idx && ticks.len() < MAX_TICKS {
        let mut value = (idx as f64) * step;
        if value.abs() < step * 1e-6 {
            value = 0.0;
        }
        ticks.push(value);
        idx += 1;
    }
    if ticks.len() < 2 {
        return vec![domain.min, domain.max];
    }
    ticks
}

/// Formats a numeric axis or tooltip value cleanly without negative-zero artifacts.
pub fn format_tick_value(value: f64, step: f64) -> SharedString {
    if !value.is_finite() {
        return SharedString::from_static("—");
    }
    let clean = if value.abs() < 1e-12 { 0.0 } else { value };
    let abs = clean.abs();
    if abs >= 1_000_000_000.0 {
        return trim_suffix_float(clean / 1_000_000_000.0, "B").into();
    }
    if abs >= 1_000_000.0 {
        return trim_suffix_float(clean / 1_000_000.0, "M").into();
    }
    if abs >= 10_000.0 {
        return trim_suffix_float(clean / 1_000.0, "K").into();
    }
    let step_abs = if step.is_finite() && step.abs() > 0.0 {
        step.abs()
    } else {
        1.0
    };
    let decimals = if step_abs >= 1.0 {
        0
    } else {
        ((-step_abs.log10()).ceil().max(0.0) as usize).min(4)
    };
    if decimals == 0 && (clean - clean.round()).abs() < 1e-6 {
        format!("{:.0}", clean).into()
    } else if decimals == 0 {
        format!("{clean:.1}").into()
    } else {
        let s = format!("{clean:.decimals$}");
        trim_decimal_zeros(s).into()
    }
}

fn trim_suffix_float(scaled: f64, suffix: &str) -> String {
    let raw = if (scaled - scaled.round()).abs() < 0.05 {
        format!("{:.0}", scaled)
    } else {
        trim_decimal_zeros(format!("{scaled:.1}"))
    };
    format!("{raw}{suffix}")
}

fn trim_decimal_zeros(mut s: String) -> String {
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

const LOG_MIN_POSITIVE: f64 = 1e-12;

/// Continuous numeric mapping mode for a chart axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AxisScaleKind {
    /// Standard uniform linear mapping.
    #[default]
    Linear,
    /// Base-10 logarithmic mapping for strictly positive magnitudes.
    Log,
}

/// Generates clean base-10 logarithmic tick positions covering `[min, max]`.
pub fn log_ticks(min: f64, max: f64, target_count: usize) -> Vec<f64> {
    let lo = if min.is_finite() {
        min.max(LOG_MIN_POSITIVE)
    } else {
        1.0
    };
    let hi = if max.is_finite() && max > lo {
        max
    } else {
        lo * 10.0
    };
    let e_min = lo.log10().floor() as i32;
    let e_max = hi.log10().ceil() as i32;
    let decades = (e_max - e_min).max(1) as usize;
    let cap = target_count.clamp(2, MAX_TICKS);

    let mut ticks = Vec::new();
    if decades <= 2 && cap >= 4 {
        for e in e_min..=e_max {
            let base = 10.0_f64.powi(e);
            for mult in [1.0, 2.0, 5.0] {
                let v = base * mult;
                if v >= lo * 0.999 && v <= hi * 1.001 {
                    ticks.push(v);
                    if ticks.len() >= MAX_TICKS {
                        return ticks;
                    }
                }
            }
        }
    } else {
        let step = decades.div_ceil(cap).max(1) as i32;
        let mut e = e_min;
        while e <= e_max && ticks.len() < MAX_TICKS {
            ticks.push(10.0_f64.powi(e));
            e += step;
        }
    }
    if ticks.len() < 2 { vec![lo, hi] } else { ticks }
}

/// Generates axis ticks for either linear or base-10 logarithmic scales.
pub fn axis_ticks(domain: NumericDomain, target_count: usize, kind: AxisScaleKind) -> Vec<f64> {
    match kind {
        AxisScaleKind::Linear => nice_ticks(domain.min, domain.max, target_count),
        AxisScaleKind::Log => log_ticks(domain.min, domain.max, target_count),
    }
}

pub(crate) fn pad_axis_domain(
    raw: NumericDomain,
    include_zero: bool,
    explicit_min: Option<f64>,
    explicit_max: Option<f64>,
    kind: AxisScaleKind,
) -> NumericDomain {
    match kind {
        AxisScaleKind::Linear => {
            let mut d = raw;
            if include_zero {
                d = d.include_zero();
            }
            let padded = d.padded(0.06);
            let min = explicit_min.unwrap_or(padded.min);
            let max = explicit_max.unwrap_or(padded.max);
            NumericDomain::new(min, max).map_or(
                NumericDomain { min: 0.0, max: 1.0 },
                NumericDomain::normalize,
            )
        }
        AxisScaleKind::Log => {
            let min_pos = raw.min.max(LOG_MIN_POSITIVE);
            let max_pos = if raw.max <= min_pos {
                min_pos * 10.0
            } else {
                raw.max
            };
            let lo_log = min_pos.log10();
            let hi_log = max_pos.log10();
            let pad = (hi_log - lo_log).max(0.25) * 0.05;
            let min = explicit_min
                .unwrap_or_else(|| 10.0_f64.powf(lo_log - pad))
                .max(LOG_MIN_POSITIVE);
            let mut max = explicit_max.unwrap_or_else(|| 10.0_f64.powf(hi_log + pad));
            if max <= min {
                max = min * 10.0;
            }
            NumericDomain { min, max }
        }
    }
}

/// Linear or base-10 logarithmic mapping between a [`NumericDomain`] and pixel range `[range_start, range_end]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericScale {
    /// Clamped numeric input domain.
    pub domain: NumericDomain,
    /// Pixel coordinate mapped from `domain.min`.
    pub range_start: f32,
    /// Pixel coordinate mapped from `domain.max`.
    pub range_end: f32,
    /// Continuous mapping mode (`Linear` or `Log`).
    pub kind: AxisScaleKind,
}

impl NumericScale {
    /// Creates a scale mapping `domain` to `[range_start, range_end]` using `kind`.
    pub fn new(
        domain: NumericDomain,
        range_start: f32,
        range_end: f32,
        kind: AxisScaleKind,
    ) -> Self {
        let clamped = match kind {
            AxisScaleKind::Linear => domain.normalize(),
            AxisScaleKind::Log => {
                let min = domain.min.max(LOG_MIN_POSITIVE);
                let max = if domain.max <= min {
                    min * 10.0
                } else {
                    domain.max
                };
                NumericDomain { min, max }
            }
        };
        Self {
            domain: clamped,
            range_start,
            range_end,
            kind,
        }
    }

    /// Maps `value` to a normalized `0.0..=1.0` fraction across this axis domain.
    pub fn value_to_fraction(self, value: f64) -> f64 {
        if !value.is_finite() {
            return 0.5;
        }
        match self.kind {
            AxisScaleKind::Linear => {
                let span = self.domain.span();
                if span <= f64::EPSILON {
                    0.5
                } else {
                    (value - self.domain.min) / span
                }
            }
            AxisScaleKind::Log => {
                let lo = self.domain.min.log10();
                let hi = self.domain.max.log10();
                let span = (hi - lo).max(f64::EPSILON);
                let v = value.max(LOG_MIN_POSITIVE);
                (v.log10() - lo) / span
            }
        }
    }

    /// Maps a numeric domain value into local pixel coordinates.
    pub fn value_to_px(self, value: f64) -> f32 {
        let t = self.value_to_fraction(value);
        (f64::from(self.range_start) + t * f64::from(self.range_end - self.range_start)) as f32
    }

    /// Inverse-maps a local pixel coordinate back into the numeric domain.
    pub fn px_to_value(self, px_pos: f32) -> f64 {
        let px_span = f64::from(self.range_end - self.range_start);
        if px_span.abs() <= f64::EPSILON || !px_pos.is_finite() {
            return self.domain.min;
        }
        let t = (f64::from(px_pos) - f64::from(self.range_start)) / px_span;
        match self.kind {
            AxisScaleKind::Linear => self.domain.min + t * self.domain.span(),
            AxisScaleKind::Log => {
                let lo = self.domain.min.log10();
                let hi = self.domain.max.log10();
                10.0_f64.powf(lo + t * (hi - lo))
            }
        }
    }
}

/// Linear mapping between a continuous [`NumericDomain`] and pixel range `[range_start, range_end]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearScale {
    /// Numeric input domain.
    pub domain: NumericDomain,
    /// Pixel coordinate mapped from `domain.min`.
    pub range_start: f32,
    /// Pixel coordinate mapped from `domain.max`.
    pub range_end: f32,
}

impl LinearScale {
    /// Creates a linear scale mapping `domain` to `[range_start, range_end]`.
    pub fn new(domain: NumericDomain, range_start: f32, range_end: f32) -> Self {
        Self {
            domain: domain.normalize(),
            range_start,
            range_end,
        }
    }

    /// Maps a numeric domain value into local pixel coordinates.
    pub fn value_to_px(self, value: f64) -> f32 {
        let span = self.domain.span();
        if span <= f64::EPSILON || !value.is_finite() {
            return (self.range_start + self.range_end) * 0.5;
        }
        let t = (value - self.domain.min) / span;
        (f64::from(self.range_start) + t * f64::from(self.range_end - self.range_start)) as f32
    }

    /// Inverse-maps a local pixel coordinate back into the numeric domain.
    pub fn px_to_value(self, px_pos: f32) -> f64 {
        let px_span = f64::from(self.range_end - self.range_start);
        if px_span.abs() <= f64::EPSILON || !px_pos.is_finite() {
            return self.domain.min;
        }
        let t = (f64::from(px_pos) - f64::from(self.range_start)) / px_span;
        self.domain.min + t * self.domain.span()
    }
}

/// Discrete categorical band scale subdividing a pixel span into equal-width bands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandScale {
    /// Total number of discrete bands.
    pub count: usize,
    /// Start pixel coordinate of the axis span.
    pub range_start: f32,
    /// End pixel coordinate of the axis span.
    pub range_end: f32,
    /// Normalized inner padding between adjacent bands (`0.0..1.0`).
    pub padding_inner: f32,
    /// Normalized outer padding before the first and after the last band (`0.0..1.0`).
    pub padding_outer: f32,
}

impl BandScale {
    /// Creates a band scale over `count` items across `[range_start, range_end]`.
    pub fn new(count: usize, range_start: f32, range_end: f32) -> Self {
        Self {
            count,
            range_start,
            range_end,
            padding_inner: 0.24,
            padding_outer: 0.14,
        }
    }

    /// Sets inner and outer normalized padding ratios (`0.0..=0.85`).
    pub fn padding(mut self, inner: f32, outer: f32) -> Self {
        self.padding_inner = inner.clamp(0.0, 0.85);
        self.padding_outer = outer.clamp(0.0, 0.85);
        self
    }

    fn step_and_width(self) -> (f32, f32, f32) {
        if self.count == 0 {
            return (0.0, 0.0, self.range_start);
        }
        let span = (self.range_end - self.range_start).abs();
        let n = self.count as f32;
        let denom = (n - self.padding_inner + 2.0 * self.padding_outer).max(1e-4);
        let step = span / denom;
        let band_width = (step * (1.0 - self.padding_inner)).max(0.0);
        let start_edge = self.range_start.min(self.range_end) + step * self.padding_outer;
        (step, band_width, start_edge)
    }

    /// Leading pixel edge of band `index`.
    pub fn band_start(self, index: usize) -> f32 {
        let (step, _, start_edge) = self.step_and_width();
        start_edge + (index.min(self.count.saturating_sub(1)) as f32) * step
    }

    /// Usable width of each band in logical pixels.
    pub fn band_width(self) -> f32 {
        self.step_and_width().1
    }

    /// Step distance between consecutive band starts in logical pixels.
    pub fn step(self) -> f32 {
        self.step_and_width().0
    }

    /// Center pixel coordinate of band `index`.
    pub fn center(self, index: usize) -> f32 {
        self.band_start(index) + self.band_width() * 0.5
    }

    /// Returns the closest band index at `px_pos` within the axis span.
    pub fn index_at_px(self, px_pos: f32) -> Option<usize> {
        if self.count == 0 || !px_pos.is_finite() {
            return None;
        }
        let (step, width, start_edge) = self.step_and_width();
        if step <= f32::EPSILON {
            return Some(0);
        }
        let rel = px_pos - (start_edge + width * 0.5);
        let idx = (rel / step).round();
        Some((idx.clamp(0.0, (self.count - 1) as f32)) as usize)
    }
}

/// Discrete point scale positioning `count` samples evenly across a pixel span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointScale {
    /// Total number of discrete sample points.
    pub count: usize,
    /// Start pixel coordinate of the axis span.
    pub range_start: f32,
    /// End pixel coordinate of the axis span.
    pub range_end: f32,
    /// Normalized outer padding ratio before the first and after the last point.
    pub padding: f32,
}

impl PointScale {
    /// Creates a point scale across `[range_start, range_end]`.
    pub fn new(count: usize, range_start: f32, range_end: f32) -> Self {
        Self {
            count,
            range_start,
            range_end,
            padding: 0.25,
        }
    }

    /// Pixel coordinate of sample `index`.
    pub fn point_px(self, index: usize) -> f32 {
        let min_p = self.range_start.min(self.range_end);
        let max_p = self.range_start.max(self.range_end);
        if self.count <= 1 {
            return (min_p + max_p) * 0.5;
        }
        let span = max_p - min_p;
        let denom = (self.count as f32 - 1.0) + 2.0 * self.padding;
        let step = span / denom.max(1e-4);
        min_p + (self.padding + index.min(self.count - 1) as f32) * step
    }

    /// Returns the nearest sample index for a local pixel position `px_pos`.
    pub fn index_at_px(self, px_pos: f32) -> Option<usize> {
        if self.count == 0 || !px_pos.is_finite() {
            return None;
        }
        if self.count == 1 {
            return Some(0);
        }
        let min_p = self.range_start.min(self.range_end);
        let max_p = self.range_start.max(self.range_end);
        let span = max_p - min_p;
        if span <= f32::EPSILON {
            return Some(0);
        }
        let denom = (self.count as f32 - 1.0) + 2.0 * self.padding;
        let step = span / denom.max(1e-4);
        let rel = (px_pos - min_p) / step - self.padding;
        Some((rel.round().clamp(0.0, (self.count - 1) as f32)) as usize)
    }
}
