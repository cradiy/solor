//! Static, reactive, and bounded-stream data sources for charts.
use std::sync::Arc;

use anyhow::Result;
use solor::{
    Context, PaintContext, Pixels, ReadContext, Rgba, SharedString, Signal, StrokeDash,
    keyboard::KeyDownContext,
    pointer::{PointerDownContext, ScrollContext},
};

/// Read-only signal access shared across [`ReadContext`], [`Context`], [`PaintContext`], and
/// event handler contexts when inspecting [`ChartStream`] or [`super::ChartViewportState`].
pub trait ChartReadContext {
    /// Reads a [`Signal`] value within this reactive context.
    fn read_sig<T: 'static>(&self, signal: Signal<T>) -> Result<&T>;
}

impl ChartReadContext for ReadContext<'_> {
    fn read_sig<T: 'static>(&self, signal: Signal<T>) -> Result<&T> {
        Ok(self.read(signal)?)
    }
}

impl ChartReadContext for Context<'_> {
    fn read_sig<T: 'static>(&self, signal: Signal<T>) -> Result<&T> {
        self.read(signal)
    }
}

impl ChartReadContext for PaintContext<'_> {
    fn read_sig<T: 'static>(&self, signal: Signal<T>) -> Result<&T> {
        self.read(signal)
    }
}

impl ChartReadContext for PointerDownContext<'_> {
    fn read_sig<T: 'static>(&self, signal: Signal<T>) -> Result<&T> {
        self.read(signal)
    }
}

impl ChartReadContext for ScrollContext<'_> {
    fn read_sig<T: 'static>(&self, signal: Signal<T>) -> Result<&T> {
        self.read(signal)
    }
}

impl ChartReadContext for KeyDownContext<'_> {
    fn read_sig<T: 'static>(&self, signal: Signal<T>) -> Result<&T> {
        self.read(signal)
    }
}

/// Interpolation mode used when connecting sampled points in [`crate::LineChart`] and [`crate::AreaChart`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CurveMode {
    /// Straight line segments connecting consecutive points.
    #[default]
    Linear,
    /// Monotone cubic Hermite spline (Fritsch-Carlson) that preserves extrema without overshoot.
    Smooth,
    /// Horizontal-then-vertical step keeping each value until the next x position.
    StepAfter,
    /// Vertical-then-horizontal step jumping immediately at the start of each interval.
    StepBefore,
}

/// One two-dimensional `(x, y)` datum plotted by [`crate::LineChart`] and [`crate::AreaChart`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartPoint {
    /// Horizontal numeric value (index, timestamp, or scalar domain coordinate).
    pub x: f64,
    /// Vertical numeric value (`f64::NAN` marks a gap breaking lines and areas).
    pub y: f64,
}

impl ChartPoint {
    /// Creates a finite or gap data point at `(x, y)`.
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Creates a gap marker at `x` (`y = f64::NAN`) that breaks continuous lines and areas.
    pub const fn gap(x: f64) -> Self {
        Self { x, y: f64::NAN }
    }

    /// Returns `true` when both coordinates are finite numbers.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ChartStreamInner {
    points: Vec<ChartPoint>,
    max_points: usize,
    revision: u64,
}

/// Bounded sliding-window stream handle for high-frequency live chart updates.
///
/// Backed by a contiguous buffer so binary slicing and LTTB downsampling operate directly on slices
/// with amortized `O(1)` eviction.
#[derive(Clone, Copy, Debug)]
pub struct ChartStream {
    state: Signal<ChartStreamInner>,
}

impl ChartStream {
    /// Creates an empty [`ChartStream`] retaining at most `max_points` recent samples.
    pub fn new(cx: &mut Context<'_>, max_points: usize) -> Self {
        Self::with_points(cx, max_points, [])
    }

    /// Creates a [`ChartStream`] seeded with `initial` points and capacity `max_points`.
    pub fn with_points(
        cx: &mut Context<'_>,
        max_points: usize,
        initial: impl IntoIterator<Item = ChartPoint>,
    ) -> Self {
        let cap = max_points.max(1);
        let mut points: Vec<ChartPoint> = initial.into_iter().collect();
        if points.len() > cap {
            let drop_count = points.len() - cap;
            points.drain(..drop_count);
        }
        Self {
            state: cx.signal(ChartStreamInner {
                points,
                max_points: cap,
                revision: 0,
            }),
        }
    }

    /// Appends one `point`, evicting the oldest sample when `max_points` is exceeded.
    pub fn push(&self, cx: &mut Context<'_>, point: ChartPoint) -> Result<()> {
        self.extend(cx, std::iter::once(point))
    }

    /// Appends a batch of `points` in a single reactive update, evicting older samples as needed.
    pub fn extend(
        &self,
        cx: &mut Context<'_>,
        points: impl IntoIterator<Item = ChartPoint>,
    ) -> Result<()> {
        let mut next = cx.read(self.state)?.clone();
        let before = next.points.len();
        next.points.extend(points);
        if next.points.len() == before {
            return Ok(());
        }
        if next.points.len() > next.max_points {
            let excess = next.points.len() - next.max_points;
            next.points.drain(..excess);
        }
        next.revision = next.revision.wrapping_add(1);
        cx.set(self.state, next)
    }

    /// Clears all buffered samples and increments the stream revision.
    pub fn clear(&self, cx: &mut Context<'_>) -> Result<()> {
        let mut next = cx.read(self.state)?.clone();
        if next.points.is_empty() {
            return Ok(());
        }
        next.points.clear();
        next.revision = next.revision.wrapping_add(1);
        cx.set(self.state, next)
    }

    /// Number of retained samples currently in the stream.
    pub fn len(&self, cx: &impl ChartReadContext) -> Result<usize> {
        Ok(cx.read_sig(self.state)?.points.len())
    }

    /// Returns `true` when the stream buffer contains no samples.
    pub fn is_empty(&self, cx: &impl ChartReadContext) -> Result<bool> {
        Ok(cx.read_sig(self.state)?.points.is_empty())
    }

    /// Monotonic revision counter bumped on every mutating append or clear.
    pub fn revision(&self, cx: &impl ChartReadContext) -> Result<u64> {
        Ok(cx.read_sig(self.state)?.revision)
    }

    pub(crate) fn read_slice_and_revision<'a>(
        &self,
        cx: &'a impl ChartReadContext,
    ) -> Result<(&'a [ChartPoint], u64)> {
        let inner = cx.read_sig(self.state)?;
        Ok((&inner.points, inner.revision))
    }
}

/// Data source backing a [`ChartSeries`], supporting static buffers, signals, and live streams.
#[derive(Clone, Debug)]
pub enum ChartDataSource {
    /// Immutable shared point slice.
    Static(Arc<[ChartPoint]>),
    /// Reactive point slice signal.
    Signal(Signal<Arc<[ChartPoint]>>),
    /// Bounded sliding-window stream handle.
    Stream(ChartStream),
}

impl ChartDataSource {
    pub(crate) fn read<'a>(
        &'a self,
        cx: &'a impl ChartReadContext,
    ) -> Result<(&'a [ChartPoint], u64)> {
        match self {
            Self::Static(slice) => Ok((slice.as_ref(), 0)),
            Self::Signal(sig) => {
                let slice = cx.read_sig(*sig)?;
                // Encode pointer + length as a fast change stamp for Signal slices.
                let stamp = ((slice.as_ptr() as usize as u64) << 16) ^ (slice.len() as u64);
                Ok((slice.as_ref(), stamp))
            }
            Self::Stream(stream) => stream.read_slice_and_revision(cx),
        }
    }
}

impl From<Vec<ChartPoint>> for ChartDataSource {
    fn from(points: Vec<ChartPoint>) -> Self {
        Self::Static(Arc::from(points))
    }
}

impl From<Arc<[ChartPoint]>> for ChartDataSource {
    fn from(points: Arc<[ChartPoint]>) -> Self {
        Self::Static(points)
    }
}

impl From<&[ChartPoint]> for ChartDataSource {
    fn from(points: &[ChartPoint]) -> Self {
        Self::Static(Arc::from(points))
    }
}

impl From<Signal<Arc<[ChartPoint]>>> for ChartDataSource {
    fn from(signal: Signal<Arc<[ChartPoint]>>) -> Self {
        Self::Signal(signal)
    }
}

impl From<ChartStream> for ChartDataSource {
    fn from(stream: ChartStream) -> Self {
        Self::Stream(stream)
    }
}

/// One named numeric data series rendered inside [`crate::LineChart`] or [`crate::AreaChart`].
#[derive(Clone, Debug)]
pub struct ChartSeries {
    /// Display name shown in the legend and tooltip.
    pub name: SharedString,
    /// Backing static or reactive sequence of points.
    pub data: ChartDataSource,
    /// Optional explicit color overriding the theme categorical palette.
    pub color: Option<Rgba>,
    /// Optional stroke thickness override in logical pixels.
    pub stroke_width: Option<Pixels>,
    /// Optional repeating dash pattern for the series line.
    pub dash: Option<StrokeDash>,
    /// Optional per-series override showing data point dots.
    pub show_dots: Option<bool>,
    /// Optional fill opacity override (`0.0..=1.0`) used by [`crate::AreaChart`].
    pub fill_opacity: Option<f32>,
}

impl ChartSeries {
    /// Creates a chart series named `name` backed by `data`.
    pub fn new(name: impl Into<SharedString>, data: impl Into<ChartDataSource>) -> Self {
        Self {
            name: name.into(),
            data: data.into(),
            color: None,
            stroke_width: None,
            dash: None,
            show_dots: None,
            fill_opacity: None,
        }
    }

    /// Overrides the series color from the theme palette.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }

    /// Overrides the stroke thickness for this series.
    pub fn stroke_width(mut self, width: Pixels) -> Self {
        self.stroke_width = Some(width);
        self
    }

    /// Applies an explicit [`StrokeDash`] pattern to this series line.
    pub fn dash(mut self, dash: StrokeDash) -> Self {
        self.dash = Some(dash);
        self
    }

    /// Applies a repeating `dash` / `gap` pattern to this series line.
    pub fn dashed(mut self, dash: Pixels, gap: Pixels) -> Self {
        self.dash = Some(StrokeDash::new(dash, gap));
        self
    }

    /// Overrides whether data point markers are drawn for this series.
    pub fn show_dots(mut self, show: bool) -> Self {
        self.show_dots = Some(show);
        self
    }

    /// Overrides top fill opacity (`0.0..=1.0`) when plotted in [`crate::AreaChart`].
    pub fn fill_opacity(mut self, opacity: f32) -> Self {
        self.fill_opacity = Some(opacity.clamp(0.0, 1.0));
        self
    }
}

/// Static or reactive category labels backing a [`crate::BarChart`].
#[derive(Clone, Debug)]
pub enum BarCategories {
    /// Fixed shared label slice.
    Static(Arc<[SharedString]>),
    /// Reactive label slice signal.
    Signal(Signal<Arc<[SharedString]>>),
}

impl BarCategories {
    pub(crate) fn read<'a>(&'a self, cx: &'a impl ChartReadContext) -> Result<&'a [SharedString]> {
        match self {
            Self::Static(slice) => Ok(slice.as_ref()),
            Self::Signal(sig) => Ok(cx.read_sig(*sig)?.as_ref()),
        }
    }
}

impl From<Vec<SharedString>> for BarCategories {
    fn from(labels: Vec<SharedString>) -> Self {
        Self::Static(Arc::from(labels))
    }
}

impl From<Vec<&str>> for BarCategories {
    fn from(labels: Vec<&str>) -> Self {
        let mapped: Vec<SharedString> = labels.into_iter().map(|s| s.to_owned().into()).collect();
        Self::Static(Arc::from(mapped))
    }
}

impl From<Vec<String>> for BarCategories {
    fn from(labels: Vec<String>) -> Self {
        let mapped: Vec<SharedString> = labels.into_iter().map(Into::into).collect();
        Self::Static(Arc::from(mapped))
    }
}

impl From<Arc<[SharedString]>> for BarCategories {
    fn from(labels: Arc<[SharedString]>) -> Self {
        Self::Static(labels)
    }
}

impl From<Signal<Arc<[SharedString]>>> for BarCategories {
    fn from(signal: Signal<Arc<[SharedString]>>) -> Self {
        Self::Signal(signal)
    }
}

/// Static or reactive numeric bar values aligned by index with [`BarCategories`].
#[derive(Clone, Debug)]
pub enum BarValues {
    /// Fixed shared numeric slice.
    Static(Arc<[f64]>),
    /// Reactive numeric slice signal.
    Signal(Signal<Arc<[f64]>>),
}

impl BarValues {
    pub(crate) fn read<'a>(&'a self, cx: &'a impl ChartReadContext) -> Result<&'a [f64]> {
        match self {
            Self::Static(slice) => Ok(slice.as_ref()),
            Self::Signal(sig) => Ok(cx.read_sig(*sig)?.as_ref()),
        }
    }
}

impl From<Vec<f64>> for BarValues {
    fn from(values: Vec<f64>) -> Self {
        Self::Static(Arc::from(values))
    }
}

impl From<&[f64]> for BarValues {
    fn from(values: &[f64]) -> Self {
        Self::Static(Arc::from(values))
    }
}

impl From<Arc<[f64]>> for BarValues {
    fn from(values: Arc<[f64]>) -> Self {
        Self::Static(values)
    }
}

impl From<Signal<Arc<[f64]>>> for BarValues {
    fn from(signal: Signal<Arc<[f64]>>) -> Self {
        Self::Signal(signal)
    }
}

/// One named series of categorical bars rendered by [`crate::BarChart`].
#[derive(Clone, Debug)]
pub struct BarSeries {
    /// Display name shown in the legend and tooltip.
    pub name: SharedString,
    /// Numeric values aligned with category indices.
    pub values: BarValues,
    /// Optional explicit color overriding the theme categorical palette.
    pub color: Option<Rgba>,
}

impl BarSeries {
    /// Creates a bar series named `name` with `values`.
    pub fn new(name: impl Into<SharedString>, values: impl Into<BarValues>) -> Self {
        Self {
            name: name.into(),
            values: values.into(),
            color: None,
        }
    }

    /// Overrides the bar fill color from the theme palette.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }
}

/// Axis along which a [`ChartReferenceLine`] is positioned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReferenceAxis {
    /// Horizontal threshold line positioned at a value on the Y axis.
    #[default]
    Y,
    /// Vertical marker line positioned at a value on the X axis.
    X,
}

/// Annotated threshold or marker line overlaid on a chart plot area.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartReferenceLine {
    /// Axis coordinate where the reference line is drawn.
    pub value: f64,
    /// Target axis (`Y` horizontal or `X` vertical).
    pub axis: ReferenceAxis,
    /// Optional pill label displayed alongside the reference line.
    pub label: Option<SharedString>,
    /// Optional explicit line color overriding `ChartStyle::reference_line_color`.
    pub color: Option<Rgba>,
    /// Optional dash pattern (`None` falls back to a clean dashed stroke).
    pub dash: Option<StrokeDash>,
}

impl ChartReferenceLine {
    /// Creates a horizontal reference line at Y coordinate `value`.
    pub fn y(value: f64) -> Self {
        Self {
            value,
            axis: ReferenceAxis::Y,
            label: None,
            color: None,
            dash: None,
        }
    }

    /// Creates a vertical reference line at X coordinate `value`.
    pub fn x(value: f64) -> Self {
        Self {
            value,
            axis: ReferenceAxis::X,
            label: None,
            color: None,
            dash: None,
        }
    }

    /// Attaches a display label badge along the reference line.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Overrides the reference line color.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }

    /// Applies an explicit [`StrokeDash`] pattern to the reference line.
    pub fn dash(mut self, dash: StrokeDash) -> Self {
        self.dash = Some(dash);
        self
    }
}
