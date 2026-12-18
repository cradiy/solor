//! Static, reactive, and bounded-stream data sources for charts.
use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use anyhow::Result;
use solor::{
    Context, Fill, PaintContext, Pixels, ReadContext, Rgba, SharedString, Signal, StrokeDash,
    keyboard::KeyDownContext,
    pointer::{PointerDownContext, ScrollContext},
};

use super::downsample::visible_slice_indices_sorted;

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

pub(crate) const INDEX_BLOCK_SIZE: usize = 256;

#[derive(Clone, Copy, Debug)]
pub(crate) struct BlockExtremes {
    pub y_min: f64,
    pub y_max: f64,
    pub has_finite_y: bool,
}

impl BlockExtremes {
    const EMPTY: Self = Self {
        y_min: f64::INFINITY,
        y_max: f64::NEG_INFINITY,
        has_finite_y: false,
    };

    #[inline]
    fn push_y(&mut self, y: f64) {
        if y.is_finite() {
            self.y_min = self.y_min.min(y);
            self.y_max = self.y_max.max(y);
            self.has_finite_y = true;
        }
    }
}

/// Precomputed per-series structural metadata and 256-point block Y extrema enabling
/// `O(log N)` binary visible slicing, `O(N/256)` Y-domain queries, and zero-rescan `LTTB`.
#[derive(Clone, Debug)]
pub(crate) struct SeriesIndex {
    pub len: usize,
    pub is_sorted_by_x: bool,
    pub has_nan: bool,
    pub x_min: f64,
    pub x_max: f64,
    pub has_finite_x: bool,
    pub last_finite_x: f64,
    pub blocks: Vec<BlockExtremes>,
}

impl SeriesIndex {
    pub fn build(points: &[ChartPoint]) -> Self {
        let mut idx = Self {
            len: 0,
            is_sorted_by_x: true,
            has_nan: false,
            x_min: f64::INFINITY,
            x_max: f64::NEG_INFINITY,
            has_finite_x: false,
            last_finite_x: f64::NEG_INFINITY,
            blocks: Vec::with_capacity(points.len().div_ceil(INDEX_BLOCK_SIZE)),
        };
        idx.extend_tail(points, 0);
        idx
    }

    pub fn extend_tail(&mut self, all_points: &[ChartPoint], old_len: usize) {
        debug_assert_eq!(self.len, old_len);
        for (i, pt) in all_points.iter().enumerate().skip(old_len) {
            if !pt.is_finite() {
                self.has_nan = true;
            }
            if pt.x.is_finite() {
                if pt.x < self.last_finite_x {
                    self.is_sorted_by_x = false;
                }
                self.last_finite_x = pt.x;
                self.x_min = self.x_min.min(pt.x);
                self.x_max = self.x_max.max(pt.x);
                self.has_finite_x = true;
            }
            let block_idx = i / INDEX_BLOCK_SIZE;
            if block_idx >= self.blocks.len() {
                self.blocks.push(BlockExtremes::EMPTY);
            }
            self.blocks[block_idx].push_y(pt.y);
        }
        self.len = all_points.len();
    }

    #[inline]
    pub fn visible_range(&self, points: &[ChartPoint], x_min: f64, x_max: f64) -> Range<usize> {
        if points.is_empty() || !self.is_sorted_by_x {
            return 0..points.len();
        }
        visible_slice_indices_sorted(points, x_min, x_max)
    }

    pub fn y_extrema_in_range(
        &self,
        full_storage: &[ChartPoint],
        active_offset: usize,
        range_in_active: Range<usize>,
    ) -> Option<(f64, f64)> {
        let g_start = (active_offset + range_in_active.start).min(full_storage.len());
        let g_end = (active_offset + range_in_active.end).min(full_storage.len());
        if g_start >= g_end {
            return None;
        }
        if self.blocks.len() != full_storage.len().div_ceil(INDEX_BLOCK_SIZE) {
            let mut y_min = f64::INFINITY;
            let mut y_max = f64::NEG_INFINITY;
            let mut found = false;
            for pt in &full_storage[g_start..g_end] {
                if pt.y.is_finite() {
                    y_min = y_min.min(pt.y);
                    y_max = y_max.max(pt.y);
                    found = true;
                }
            }
            return found.then_some((y_min, y_max));
        }

        let mut y_min = f64::INFINITY;
        let mut y_max = f64::NEG_INFINITY;
        let mut found = false;

        let first_block_start = g_start.div_ceil(INDEX_BLOCK_SIZE) * INDEX_BLOCK_SIZE;
        let head_end = first_block_start.min(g_end);
        for pt in &full_storage[g_start..head_end] {
            if pt.y.is_finite() {
                y_min = y_min.min(pt.y);
                y_max = y_max.max(pt.y);
                found = true;
            }
        }
        if head_end >= g_end {
            return found.then_some((y_min, y_max));
        }

        let start_block = head_end / INDEX_BLOCK_SIZE;
        let end_block = g_end / INDEX_BLOCK_SIZE;
        for blk in &self.blocks[start_block..end_block] {
            if blk.has_finite_y {
                y_min = y_min.min(blk.y_min);
                y_max = y_max.max(blk.y_max);
                found = true;
            }
        }

        let tail_start = end_block * INDEX_BLOCK_SIZE;
        for pt in &full_storage[tail_start..g_end] {
            if pt.y.is_finite() {
                y_min = y_min.min(pt.y);
                y_max = y_max.max(pt.y);
                found = true;
            }
        }

        found.then_some((y_min, y_max))
    }

    pub fn nearest_x(&self, slice: &[ChartPoint], target_x: f64) -> Option<f64> {
        if slice.is_empty() {
            return None;
        }
        if self.is_sorted_by_x && !self.has_nan {
            let pos = slice.partition_point(|p| p.x < target_x);
            let mut best: Option<(f64, f64)> = None;
            for cand_idx in [pos.saturating_sub(1), pos] {
                if let Some(pt) = slice.get(cand_idx) {
                    let dist = (pt.x - target_x).abs();
                    if best.is_none_or(|(bd, _)| dist < bd) {
                        best = Some((dist, pt.x));
                    }
                }
            }
            return best.map(|(_, x)| x);
        }
        if self.is_sorted_by_x {
            let pos = slice.partition_point(|p| !p.x.is_finite() || p.x < target_x);
            let mut best: Option<(f64, f64)> = None;
            let lo = pos.saturating_sub(4);
            let hi = (pos + 4).min(slice.len());
            for pt in &slice[lo..hi] {
                if pt.is_finite() {
                    let dist = (pt.x - target_x).abs();
                    if best.is_none_or(|(bd, _)| dist < bd) {
                        best = Some((dist, pt.x));
                    }
                }
            }
            if best.is_some() {
                return best.map(|(_, x)| x);
            }
        }
        let mut best: Option<(f64, f64)> = None;
        for pt in slice {
            if pt.is_finite() {
                let dist = (pt.x - target_x).abs();
                if best.is_none_or(|(bd, _)| dist < bd) {
                    best = Some((dist, pt.x));
                }
            }
        }
        best.map(|(_, x)| x)
    }

    pub fn sample_y(&self, slice: &[ChartPoint], target_x: f64) -> Option<f64> {
        if slice.is_empty() || !target_x.is_finite() {
            return None;
        }
        if self.is_sorted_by_x {
            let idx = slice.partition_point(|p| p.x < target_x);
            if idx < slice.len() && (slice[idx].x - target_x).abs() <= 1e-9 {
                return slice[idx].y.is_finite().then_some(slice[idx].y);
            }
            if idx == 0 {
                let first = slice[0];
                return ((first.x - target_x).abs() <= 1e-9 && first.y.is_finite())
                    .then_some(first.y);
            }
            if idx >= slice.len() {
                let last = slice[slice.len() - 1];
                return ((last.x - target_x).abs() <= 1e-9 && last.y.is_finite()).then_some(last.y);
            }
            let left = slice[idx - 1];
            let right = slice[idx];
            if !left.is_finite() || !right.is_finite() {
                return None;
            }
            let span = right.x - left.x;
            if span.abs() <= 1e-9 {
                return Some(left.y);
            }
            let t = (target_x - left.x) / span;
            return Some(left.y + t * (right.y - left.y));
        }

        let mut best: Option<(f64, f64)> = None;
        for pt in slice {
            if pt.is_finite() {
                let d = (pt.x - target_x).abs();
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, pt.y));
                }
            }
        }
        best.map(|(_, y)| y)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct StreamBuffer {
    storage: Vec<ChartPoint>,
    head: usize,
    max_points: usize,
    index: SeriesIndex,
}

impl StreamBuffer {
    #[inline]
    pub fn active(&self) -> &[ChartPoint] {
        &self.storage[self.head..]
    }

    #[inline]
    pub fn full_storage(&self) -> &[ChartPoint] {
        &self.storage
    }

    #[inline]
    pub fn head_offset(&self) -> usize {
        self.head
    }

    #[inline]
    pub fn index(&self) -> &SeriesIndex {
        &self.index
    }
}

/// Bounded sliding-window stream handle for high-frequency live chart updates.
///
/// Backed by a double-buffered contiguous window with incremental 256-point block extrema so
/// appends and evictions run in amortized `O(1)` with zero full-series clones.
#[derive(Clone, Copy, Debug)]
pub struct ChartStream {
    buffer: Signal<Rc<RefCell<StreamBuffer>>>,
    revision: Signal<u64>,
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
        let mut storage: Vec<ChartPoint> = initial.into_iter().collect();
        if storage.len() > cap {
            let drop_count = storage.len() - cap;
            storage.drain(..drop_count);
        }
        let target_cap = cap.saturating_mul(2).min(cap.saturating_add(65_536));
        if storage.capacity() < target_cap {
            storage.reserve(target_cap - storage.len());
        }
        let index = SeriesIndex::build(&storage);
        Self {
            buffer: cx.signal(Rc::new(RefCell::new(StreamBuffer {
                storage,
                head: 0,
                max_points: cap,
                index,
            }))),
            revision: cx.signal(0),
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
        let buf_rc = Rc::clone(cx.read(self.buffer)?);
        let changed = {
            let mut buf = buf_rc.borrow_mut();
            let old_len = buf.storage.len();
            let old_head = buf.head;
            buf.storage.extend(points);
            if buf.storage.len() == old_len {
                false
            } else {
                let active_len = buf.storage.len() - buf.head;
                if active_len > buf.max_points {
                    buf.head = buf.storage.len() - buf.max_points;
                }
                let must_compact = buf.head >= buf.max_points
                    || (buf.head > old_head && (!buf.index.is_sorted_by_x || buf.index.has_nan));
                if must_compact {
                    let head = buf.head;
                    buf.storage.drain(..head);
                    buf.head = 0;
                    buf.index = SeriesIndex::build(&buf.storage);
                } else {
                    let mut idx = std::mem::replace(&mut buf.index, SeriesIndex::build(&[]));
                    idx.extend_tail(&buf.storage, old_len);
                    if buf.head > 0 {
                        if idx.is_sorted_by_x && !idx.has_nan {
                            idx.x_min = buf.storage[buf.head].x;
                            idx.x_max = buf.storage[buf.storage.len() - 1].x;
                            idx.has_finite_x = true;
                        } else {
                            let head = buf.head;
                            buf.storage.drain(..head);
                            buf.head = 0;
                            idx = SeriesIndex::build(&buf.storage);
                        }
                    }
                    buf.index = idx;
                }
                true
            }
        };
        if !changed {
            return Ok(());
        }
        let next_rev = (*cx.read(self.revision)?).wrapping_add(1);
        cx.set(self.revision, next_rev)
    }

    /// Clears all buffered samples and increments the stream revision.
    pub fn clear(&self, cx: &mut Context<'_>) -> Result<()> {
        let buf_rc = Rc::clone(cx.read(self.buffer)?);
        let was_empty = {
            let mut buf = buf_rc.borrow_mut();
            if buf.active().is_empty() {
                true
            } else {
                buf.storage.clear();
                buf.head = 0;
                buf.index = SeriesIndex::build(&[]);
                false
            }
        };
        if was_empty {
            return Ok(());
        }
        let next_rev = (*cx.read(self.revision)?).wrapping_add(1);
        cx.set(self.revision, next_rev)
    }

    /// Number of retained samples currently in the stream.
    pub fn len(&self, cx: &impl ChartReadContext) -> Result<usize> {
        let _ = cx.read_sig(self.revision)?;
        Ok(cx.read_sig(self.buffer)?.borrow().active().len())
    }

    /// Returns `true` when the stream buffer contains no samples.
    pub fn is_empty(&self, cx: &impl ChartReadContext) -> Result<bool> {
        let _ = cx.read_sig(self.revision)?;
        Ok(cx.read_sig(self.buffer)?.borrow().active().is_empty())
    }

    /// Monotonic revision counter bumped on every mutating append or clear.
    pub fn revision(&self, cx: &impl ChartReadContext) -> Result<u64> {
        Ok(*cx.read_sig(self.revision)?)
    }

    pub(crate) fn with_buffer<R>(
        &self,
        cx: &impl ChartReadContext,
        f: impl FnOnce(&StreamBuffer, u64) -> R,
    ) -> Result<R> {
        let rev = *cx.read_sig(self.revision)?;
        let buf = cx.read_sig(self.buffer)?.borrow();
        Ok(f(&buf, rev))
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
    pub(crate) fn stamp(&self, cx: &impl ChartReadContext) -> Result<u64> {
        match self {
            Self::Static(slice) => {
                Ok(((slice.as_ptr() as usize as u64) << 16) ^ (slice.len() as u64))
            }
            Self::Signal(sig) => {
                let slice = cx.read_sig(*sig)?;
                Ok(((slice.as_ptr() as usize as u64) << 16) ^ (slice.len() as u64))
            }
            Self::Stream(stream) => stream.revision(cx),
        }
    }

    pub(crate) fn with_data<R>(
        &self,
        cx: &impl ChartReadContext,
        f: impl FnOnce(&[ChartPoint], Option<(&SeriesIndex, &[ChartPoint], usize)>, u64) -> R,
    ) -> Result<R> {
        match self {
            Self::Static(slice) => {
                let stamp = ((slice.as_ptr() as usize as u64) << 16) ^ (slice.len() as u64);
                Ok(f(slice.as_ref(), None, stamp))
            }
            Self::Signal(sig) => {
                let slice = cx.read_sig(*sig)?;
                let stamp = ((slice.as_ptr() as usize as u64) << 16) ^ (slice.len() as u64);
                Ok(f(slice.as_ref(), None, stamp))
            }
            Self::Stream(stream) => stream.with_buffer(cx, |buf, rev| {
                f(
                    buf.active(),
                    Some((buf.index(), buf.full_storage(), buf.head_offset())),
                    rev,
                )
            }),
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

/// Selects which vertical axis a series binds to inside multi-axis charts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChartYAxis {
    /// Left primary Y axis (default).
    #[default]
    Primary,
    /// Right secondary Y axis for dual-unit or disparate-scale series.
    Secondary,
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
    /// Optional explicit area fill (such as a vertical linear gradient) overriding the default gradient.
    pub fill: Option<Fill>,
    /// Target vertical axis (`Primary` left or `Secondary` right).
    pub y_axis: ChartYAxis,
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
            fill: None,
            y_axis: ChartYAxis::Primary,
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

    /// Sets an explicit [`Fill`] (for example a linear gradient) when plotted in [`crate::AreaChart`].
    pub fn fill(mut self, fill: impl Into<Fill>) -> Self {
        self.fill = Some(fill.into());
        self
    }

    /// Assigns this series to the `Primary` (left) or `Secondary` (right) Y axis.
    pub fn y_axis(mut self, axis: ChartYAxis) -> Self {
        self.y_axis = axis;
        self
    }

    /// Convenience helper binding this series to [`ChartYAxis::Secondary`].
    pub fn secondary_y_axis(mut self) -> Self {
        self.y_axis = ChartYAxis::Secondary;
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

pub(crate) type BarColorFn = Rc<dyn Fn(usize, f64) -> Option<Rgba>>;

/// One named series of categorical bars rendered by [`crate::BarChart`].
#[derive(Clone)]
pub struct BarSeries {
    /// Display name shown in the legend and tooltip.
    pub name: SharedString,
    /// Numeric values aligned with category indices.
    pub values: BarValues,
    /// Optional explicit color overriding the theme categorical palette.
    pub color: Option<Rgba>,
    /// Optional explicit [`Fill`] (such as a gradient) overriding the series solid bar color.
    pub fill: Option<Fill>,
    /// Optional per-bar dynamic color callback `(category_index, value) -> Option<Rgba>`.
    pub color_fn: Option<BarColorFn>,
    /// Target vertical axis (`Primary` left or `Secondary` right) for vertical bar charts.
    pub y_axis: ChartYAxis,
}

impl std::fmt::Debug for BarSeries {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BarSeries")
            .field("name", &self.name)
            .field("values", &self.values)
            .field("color", &self.color)
            .field("fill", &self.fill)
            .field("has_color_fn", &self.color_fn.is_some())
            .field("y_axis", &self.y_axis)
            .finish()
    }
}

impl BarSeries {
    /// Creates a bar series named `name` with `values`.
    pub fn new(name: impl Into<SharedString>, values: impl Into<BarValues>) -> Self {
        Self {
            name: name.into(),
            values: values.into(),
            color: None,
            fill: None,
            color_fn: None,
            y_axis: ChartYAxis::Primary,
        }
    }

    /// Overrides the bar fill color from the theme palette.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets an explicit [`Fill`] (such as a linear gradient) for bars in this series.
    pub fn fill(mut self, fill: impl Into<Fill>) -> Self {
        self.fill = Some(fill.into());
        self
    }

    /// Supplies a per-bar dynamic color callback `(category_index, value) -> Option<Rgba>`.
    ///
    /// Returning `None` falls back to `fill`, `color`, or the theme series color.
    pub fn color_fn(mut self, f: impl Fn(usize, f64) -> Option<Rgba> + 'static) -> Self {
        self.color_fn = Some(Rc::new(f));
        self
    }

    /// Assigns this bar series to the `Primary` (left) or `Secondary` (right) Y axis.
    pub fn y_axis(mut self, axis: ChartYAxis) -> Self {
        self.y_axis = axis;
        self
    }

    /// Convenience helper binding this bar series to [`ChartYAxis::Secondary`].
    pub fn secondary_y_axis(mut self) -> Self {
        self.y_axis = ChartYAxis::Secondary;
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
