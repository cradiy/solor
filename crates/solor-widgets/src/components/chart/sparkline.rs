//! Zero-chrome inline [`Sparkline`] supporting compact line, gradient area, and bar modes
//! for KPI cards, dashboards, and table cells.
use std::{cell::RefCell, rc::Rc, sync::Arc};

use anyhow::Result;
use solor::{
    AnyElement, Context, Div, Fill, IntoElement, Length, LineCap, PaintContext, Pixels,
    ReadContext, Render, Rgba, SharedString, Signal, Stroke, StrokeDash, StyleRefinement, Styled,
    color_stop, div, gradient_bottom_to_top,
    layout::{Origin, Size},
    px,
    semantics::Role,
    style::{Cursor, PointerEvents},
};

use super::{
    data::{ChartDataSource, ChartPoint, ChartReadContext, ChartStream, CurveMode},
    downsample::{build_polyline_points, lttb_downsample_into, split_finite_runs},
    frame::{ChartDecorator, ChartStyleHook, draw_rule_line},
    scale::{LinearScale, NumericDomain},
};
use crate::appearance::{
    ChartSpec, ChartStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, color_with_alpha,
    resolve_widget_theme,
};

pub(crate) type SparklineHoverCallback =
    Rc<dyn Fn(Option<&SparklineHit>, &mut Context<'_>) -> Result<()>>;

/// Visual rendering mode of a [`Sparkline`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SparklineKind {
    /// Crisp continuous or stepped polyline.
    #[default]
    Line,
    /// Translucent vertical gradient area fill with top stroke.
    Area,
    /// Compact mini vertical bars supporting positive and negative values.
    Bar,
}

/// Static, reactive, or streaming data backing a [`Sparkline`].
#[derive(Clone, Debug)]
pub enum SparklineData {
    /// Immutable slice of scalar Y values plotted sequentially at `0, 1, 2, ...`.
    Values(Arc<[f64]>),
    /// Reactive signal of scalar Y values.
    Signal(Signal<Arc<[f64]>>),
    /// Full `(x, y)` data source (static slice, reactive signal, or live [`ChartStream`]).
    Points(ChartDataSource),
}

impl SparklineData {
    fn stamp(&self, cx: &impl ChartReadContext) -> Result<u64> {
        match self {
            Self::Values(vals) => Ok(((vals.as_ptr() as usize as u64) << 16) ^ (vals.len() as u64)),
            Self::Signal(sig) => {
                let vals = cx.read_sig(*sig)?;
                Ok(((vals.as_ptr() as usize as u64) << 16) ^ (vals.len() as u64))
            }
            Self::Points(src) => src.stamp(cx),
        }
    }

    fn with_points<R>(
        &self,
        cx: &impl ChartReadContext,
        scratch: &mut Vec<ChartPoint>,
        f: impl FnOnce(&[ChartPoint], Option<bool>) -> R,
    ) -> Result<R> {
        match self {
            Self::Values(vals) => {
                scratch.clear();
                scratch.extend(
                    vals.iter()
                        .enumerate()
                        .map(|(i, &v)| ChartPoint::new(i as f64, v)),
                );
                Ok(f(scratch.as_slice(), None))
            }
            Self::Signal(sig) => {
                let vals = cx.read_sig(*sig)?;
                scratch.clear();
                scratch.extend(
                    vals.iter()
                        .enumerate()
                        .map(|(i, &v)| ChartPoint::new(i as f64, v)),
                );
                Ok(f(scratch.as_slice(), None))
            }
            Self::Points(src) => src.with_data(cx, |active, stream_opt, _| {
                let has_nan = stream_opt.map(|(idx, _, _)| idx.has_nan);
                f(active, has_nan)
            }),
        }
    }
}

impl From<Vec<f64>> for SparklineData {
    fn from(values: Vec<f64>) -> Self {
        Self::Values(Arc::from(values))
    }
}

impl From<&[f64]> for SparklineData {
    fn from(values: &[f64]) -> Self {
        Self::Values(Arc::from(values))
    }
}

impl From<Arc<[f64]>> for SparklineData {
    fn from(values: Arc<[f64]>) -> Self {
        Self::Values(values)
    }
}

impl From<Signal<Arc<[f64]>>> for SparklineData {
    fn from(signal: Signal<Arc<[f64]>>) -> Self {
        Self::Signal(signal)
    }
}

impl From<ChartDataSource> for SparklineData {
    fn from(source: ChartDataSource) -> Self {
        Self::Points(source)
    }
}

impl From<ChartStream> for SparklineData {
    fn from(stream: ChartStream) -> Self {
        Self::Points(ChartDataSource::Stream(stream))
    }
}

impl From<Vec<ChartPoint>> for SparklineData {
    fn from(points: Vec<ChartPoint>) -> Self {
        Self::Points(ChartDataSource::from(points))
    }
}

/// Active pointer hover inspection payload emitted by an interactive [`Sparkline`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SparklineHit {
    /// Zero-based index within the rendered/sampled sparkline series.
    pub index: usize,
    /// Horizontal sample coordinate.
    pub x: f64,
    /// Vertical sample value.
    pub value: f64,
    /// Local pixel X inside the sparkline bounds.
    pub x_px: f32,
    /// Local pixel Y inside the sparkline bounds.
    pub y_px: f32,
}

#[derive(Clone, Copy)]
struct SparklineRenderOpts {
    kind: SparklineKind,
    curve: CurveMode,
    color: Option<Rgba>,
    negative_color: Option<Rgba>,
    stroke_width: Pixels,
    fill_opacity: f32,
    show_end_dot: bool,
    show_min_max_dots: bool,
    reference_value: Option<f64>,
    domain: Option<(f64, f64)>,
    max_render_points: usize,
}

struct SparklineConfig {
    data: SparklineData,
    opts: SparklineRenderOpts,
    interactive: bool,
    width: Length,
    height: Length,
    accessible_label: SharedString,
    on_hover: Option<SparklineHoverCallback>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ChartStyleHook>,
    decorator: Option<ChartDecorator>,
}

/// Compact, zero-chrome inline mini chart (`Line`, `Area`, or `Bar`) designed for KPI cards and table cells.
pub struct Sparkline {
    cfg: SparklineConfig,
}

impl Sparkline {
    /// Creates a [`Sparkline`] from values, reactive signals, or a [`ChartStream`].
    pub fn new(data: impl Into<SparklineData>) -> Self {
        Self {
            cfg: SparklineConfig {
                data: data.into(),
                opts: SparklineRenderOpts {
                    kind: SparklineKind::Line,
                    curve: CurveMode::Linear,
                    color: None,
                    negative_color: None,
                    stroke_width: px(1.75),
                    fill_opacity: 0.24,
                    show_end_dot: false,
                    show_min_max_dots: false,
                    reference_value: None,
                    domain: None,
                    max_render_points: 128,
                },
                interactive: false,
                width: Length::from(px(120.0)),
                height: Length::from(px(32.0)),
                accessible_label: SharedString::from_static("Sparkline chart"),
                on_hover: None,
                theme: None,
                user_style: StyleRefinement::default(),
                style_hook: None,
                decorator: None,
            },
        }
    }

    /// Selects the rendering kind (`Line`, `Area`, or `Bar`).
    pub fn kind(mut self, kind: SparklineKind) -> Self {
        self.cfg.opts.kind = kind;
        self
    }

    /// Sets curve interpolation mode (`Linear`, `Smooth`, `StepAfter`, `StepBefore`).
    pub fn curve(mut self, curve: CurveMode) -> Self {
        self.cfg.opts.curve = curve;
        self
    }

    /// Overrides the primary stroke/fill color.
    pub fn color(mut self, color: Rgba) -> Self {
        self.cfg.opts.color = Some(color);
        self
    }

    /// Overrides the fill color for negative bars (`< 0.0`) in [`SparklineKind::Bar`] mode.
    pub fn negative_color(mut self, color: Rgba) -> Self {
        self.cfg.opts.negative_color = Some(color);
        self
    }

    /// Sets the stroke thickness for [`SparklineKind::Line`] and [`SparklineKind::Area`].
    pub fn stroke_width(mut self, width: Pixels) -> Self {
        self.cfg.opts.stroke_width = px(width.get().max(0.5));
        self
    }

    /// Sets the gradient top opacity (`0.0..=1.0`) in [`SparklineKind::Area`] mode.
    pub fn fill_opacity(mut self, opacity: f32) -> Self {
        self.cfg.opts.fill_opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Highlights the final finite data point with a contrasting ring dot.
    pub fn show_end_dot(mut self, show: bool) -> Self {
        self.cfg.opts.show_end_dot = show;
        self
    }

    /// Highlights the minimum and maximum finite data points with subtle dots.
    pub fn show_min_max_dots(mut self, show: bool) -> Self {
        self.cfg.opts.show_min_max_dots = show;
        self
    }

    /// Draws a horizontal dashed reference line at `value`.
    pub fn reference_value(mut self, value: f64) -> Self {
        self.cfg.opts.reference_value = Some(value);
        self
    }

    /// Pins explicit vertical `(min, max)` domain bounds instead of auto-scaling to samples.
    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.cfg.opts.domain = Some((min, max));
        self
    }

    /// Enables lightweight hover crosshair inspection and [`Self::on_hover`] callbacks.
    pub fn interactive(mut self, enabled: bool) -> Self {
        self.cfg.interactive = enabled;
        self
    }

    /// Sets the LTTB / bar downsampling point budget (default `128`).
    pub fn max_render_points(mut self, count: usize) -> Self {
        self.cfg.opts.max_render_points = count.max(8);
        self
    }

    /// Sets the outer sparkline width (default `120px`).
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.cfg.width = width.into();
        self
    }

    /// Sets the outer sparkline height (default `32px`).
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.cfg.height = height.into();
        self
    }

    /// Sets the accessibility label reported on the sparkline container.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cfg.accessible_label = label.into();
        self
    }

    /// Registers a hover callback invoked when [`Self::interactive`] is `true`.
    pub fn on_hover(
        mut self,
        f: impl Fn(Option<&SparklineHit>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.cfg.on_hover = Some(Rc::new(f));
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.cfg.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ChartStyle`].
    pub fn style_with(mut self, f: impl Fn(&mut ChartStyle) + 'static) -> Self {
        self.cfg.style_hook = Some(Rc::new(
            move |style: &mut ChartStyle, _: &ReadContext<'_>| {
                f(style);
                Ok(())
            },
        ));
        self
    }

    /// Customizes the resolved [`ChartStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ChartStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.cfg.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.cfg.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Sparkline {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.cfg.user_style
    }
}

impl Render for Sparkline {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        render_sparkline(self.cfg, cx)
    }
}

struct PreparedSparkline {
    sampled: Vec<ChartPoint>,
    x_domain: NumericDomain,
    y_domain: NumericDomain,
}

#[derive(Clone, PartialEq, Eq)]
struct SparklineGeomKey {
    stamp: u64,
    width_bits: u32,
    height_bits: u32,
    primary: Rgba,
    neg_color: Rgba,
    dot_stroke_color: Rgba,
}

struct SparkBarCommand {
    origin: Origin,
    size: Size,
    radius: Pixels,
    color: Rgba,
}

#[derive(Default)]
struct SparklineCache {
    prep_stamp: Option<u64>,
    prep: Option<PreparedSparkline>,
    raw_scratch: Vec<ChartPoint>,
    lttb_scratch: Vec<ChartPoint>,
    geom_key: Option<SparklineGeomKey>,
    ref_y: Option<f32>,
    bars: Vec<SparkBarCommand>,
    area_polys: Vec<Rc<[Origin]>>,
    area_fill: Option<Fill>,
    stroke_runs: Vec<Rc<[Origin]>>,
    dots: Vec<(Origin, f32, Rgba)>,
}

fn build_prepared_sparkline(
    raw: &[ChartPoint],
    has_nan: Option<bool>,
    opts: SparklineRenderOpts,
    lttb_scratch: &mut Vec<ChartPoint>,
) -> Option<PreparedSparkline> {
    if raw.is_empty() {
        return None;
    }
    let budget = opts.max_render_points.max(8);
    let sampled: Vec<ChartPoint> = if opts.kind == SparklineKind::Bar && raw.len() > budget {
        let step = (raw.len() as f64 / budget as f64).ceil() as usize;
        raw.iter().copied().step_by(step.max(1)).collect()
    } else {
        lttb_downsample_into(raw, budget, has_nan, lttb_scratch);
        lttb_scratch.clone()
    };

    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut found = false;

    for pt in &sampled {
        if pt.is_finite() {
            x_min = x_min.min(pt.x);
            x_max = x_max.max(pt.x);
            y_min = y_min.min(pt.y);
            y_max = y_max.max(pt.y);
            found = true;
        }
    }
    if !found {
        return None;
    }

    if let Some(ref_val) = opts.reference_value
        && ref_val.is_finite()
    {
        y_min = y_min.min(ref_val);
        y_max = y_max.max(ref_val);
    }
    if opts.kind == SparklineKind::Bar {
        y_min = y_min.min(0.0);
        y_max = y_max.max(0.0);
    }

    let x_domain = NumericDomain {
        min: x_min,
        max: x_max,
    }
    .normalize();
    let y_domain = if let Some((lo, hi)) = opts.domain {
        NumericDomain::new(lo, hi).unwrap_or_else(|| {
            NumericDomain {
                min: y_min,
                max: y_max,
            }
            .normalize()
        })
    } else {
        NumericDomain {
            min: y_min,
            max: y_max,
        }
        .normalize()
    };

    Some(PreparedSparkline {
        sampled,
        x_domain,
        y_domain,
    })
}

fn ensure_prepared_sparkline(
    cache: &mut SparklineCache,
    data: &SparklineData,
    opts: SparklineRenderOpts,
    cx: &impl ChartReadContext,
) -> Result<u64> {
    let stamp = data.stamp(cx)?;
    if cache.prep_stamp == Some(stamp) {
        return Ok(stamp);
    }
    let mut raw_scratch = std::mem::take(&mut cache.raw_scratch);
    let mut lttb_scratch = std::mem::take(&mut cache.lttb_scratch);
    let prep = data.with_points(cx, &mut raw_scratch, |raw, has_nan| {
        build_prepared_sparkline(raw, has_nan, opts, &mut lttb_scratch)
    })?;
    cache.raw_scratch = raw_scratch;
    cache.lttb_scratch = lttb_scratch;
    cache.prep_stamp = Some(stamp);
    cache.prep = prep;
    Ok(stamp)
}

fn sparkline_inner_bounds(bounds: Size) -> (f32, f32, f32, f32) {
    let w = bounds.width.get();
    let h = bounds.height.get();
    let pad_x = (w * 0.04).clamp(1.5, 4.0);
    let pad_y = (h * 0.10).clamp(2.0, 5.0);
    let x0 = pad_x.min(w * 0.25);
    let x1 = (w - x0).max(x0 + 1.0);
    let y_top = pad_y.min(h * 0.25);
    let y_bot = (h - y_top).max(y_top + 1.0);
    (x0, x1, y_top, y_bot)
}

fn compute_sparkline_hit(
    prep: &PreparedSparkline,
    kind: SparklineKind,
    cursor_x: f32,
    bounds: Size,
) -> Option<SparklineHit> {
    let (x0, x1, y_top, y_bot) = sparkline_inner_bounds(bounds);
    let y_scale = LinearScale::new(prep.y_domain, y_bot, y_top);
    let n = prep.sampled.len();
    if n == 0 {
        return None;
    }

    if kind == SparklineKind::Bar {
        let slot_w = (x1 - x0) / n as f32;
        let idx = (((cursor_x - x0) / slot_w.max(1.0)).floor() as isize).clamp(0, n as isize - 1)
            as usize;
        let pt = prep.sampled[idx];
        if !pt.is_finite() {
            return None;
        }
        let cx_px = x0 + (idx as f32 + 0.5) * slot_w;
        let cy_px = y_scale.value_to_px(pt.y).clamp(y_top, y_bot);
        return Some(SparklineHit {
            index: idx,
            x: pt.x,
            value: pt.y,
            x_px: cx_px,
            y_px: cy_px,
        });
    }

    let x_scale = LinearScale::new(prep.x_domain, x0, x1);
    let mut best: Option<(SparklineHit, f32)> = None;
    for (idx, pt) in prep.sampled.iter().enumerate() {
        if !pt.is_finite() {
            continue;
        }
        let px_x = x_scale.value_to_px(pt.x);
        let px_y = y_scale.value_to_px(pt.y).clamp(y_top, y_bot);
        let dist = (px_x - cursor_x).abs();
        if best.is_none_or(|(_, d)| dist < d) {
            best = Some((
                SparklineHit {
                    index: idx,
                    x: pt.x,
                    value: pt.y,
                    x_px: px_x,
                    y_px: px_y,
                },
                dist,
            ));
        }
    }
    best.map(|(h, _)| h)
}

fn ensure_sparkline_geometry(
    cache: &mut SparklineCache,
    stamp: u64,
    style: &ChartStyle,
    opts: SparklineRenderOpts,
    bounds: Size,
) {
    let w = bounds.width.get();
    let h = bounds.height.get();
    let primary = opts.color.unwrap_or_else(|| style.series_color(0));
    let neg_color = opts.negative_color.unwrap_or(style.reference_line_color);
    let gkey = SparklineGeomKey {
        stamp,
        width_bits: w.to_bits(),
        height_bits: h.to_bits(),
        primary,
        neg_color,
        dot_stroke_color: style.dot_stroke_color,
    };
    if cache.geom_key.as_ref() == Some(&gkey) {
        return;
    }
    cache.geom_key = Some(gkey);
    cache.ref_y = None;
    cache.bars.clear();
    cache.area_polys.clear();
    cache.area_fill = None;
    cache.stroke_runs.clear();
    cache.dots.clear();

    if w < 4.0 || h < 4.0 {
        return;
    }
    let Some(prep) = &cache.prep else {
        return;
    };
    let (x0, x1, y_top, y_bot) = sparkline_inner_bounds(bounds);
    let x_scale = LinearScale::new(prep.x_domain, x0, x1);
    let y_scale = LinearScale::new(prep.y_domain, y_bot, y_top);

    if let Some(ref_val) = opts.reference_value
        && ref_val.is_finite()
    {
        cache.ref_y = Some(y_scale.value_to_px(ref_val).clamp(y_top, y_bot));
    }

    match opts.kind {
        SparklineKind::Bar => {
            let n = prep.sampled.len();
            let slot_w = (x1 - x0) / n as f32;
            let gap = (slot_w * 0.22).min(3.0);
            let bar_w = (slot_w - gap).max(1.5);
            let zero_y = y_scale.value_to_px(0.0).clamp(y_top, y_bot);
            let r = px((bar_w * 0.25).min(2.5));

            for (idx, pt) in prep.sampled.iter().enumerate() {
                if !pt.is_finite() {
                    continue;
                }
                let val_y = y_scale.value_to_px(pt.y).clamp(y_top, y_bot);
                let top = val_y.min(zero_y);
                let bar_h = (val_y - zero_y).abs().max(1.5);
                let left = x0 + idx as f32 * slot_w + gap * 0.5;
                let color = if pt.y < 0.0 { neg_color } else { primary };
                cache.bars.push(SparkBarCommand {
                    origin: Origin {
                        x: px(left),
                        y: px(top),
                    },
                    size: Size {
                        width: px(bar_w),
                        height: px(bar_h),
                    },
                    radius: r,
                    color,
                });
            }
        }
        SparklineKind::Line | SparklineKind::Area => {
            let baseline_val = if prep.y_domain.min <= 0.0 && prep.y_domain.max >= 0.0 {
                0.0
            } else {
                prep.y_domain.min
            };
            let baseline_y = px(y_scale.value_to_px(baseline_val).clamp(y_top, y_bot));
            if opts.kind == SparklineKind::Area {
                let top_fill = color_with_alpha(primary, opts.fill_opacity);
                let bottom_fill = color_with_alpha(primary, (opts.fill_opacity * 0.1).min(0.03));
                let grad = gradient_bottom_to_top([
                    color_stop(bottom_fill, 0.0),
                    color_stop(top_fill, 1.0),
                ])
                .expect("valid sparkline gradient");
                cache.area_fill = Some(Fill::Gradient(grad));
            }
            let runs = split_finite_runs(&prep.sampled);
            for run in runs {
                if run.is_empty() {
                    continue;
                }
                let raw_pts: Vec<Origin> = run
                    .iter()
                    .map(|pt| Origin {
                        x: px(x_scale.value_to_px(pt.x)),
                        y: px(y_scale.value_to_px(pt.y).clamp(y_top, y_bot)),
                    })
                    .collect();
                let curve_pts = build_polyline_points(&raw_pts, opts.curve);
                if curve_pts.len() >= 2 && opts.kind == SparklineKind::Area {
                    let mut poly = Vec::with_capacity(curve_pts.len() + 2);
                    poly.extend_from_slice(&curve_pts);
                    poly.push(Origin {
                        x: curve_pts[curve_pts.len() - 1].x,
                        y: baseline_y,
                    });
                    poly.push(Origin {
                        x: curve_pts[0].x,
                        y: baseline_y,
                    });
                    cache.area_polys.push(Rc::from(poly));
                }
                if curve_pts.len() >= 2 {
                    cache.stroke_runs.push(curve_pts);
                } else if curve_pts.len() == 1 {
                    cache
                        .dots
                        .push((curve_pts[0], opts.stroke_width.get().max(2.0), primary));
                }
            }
        }
    }

    if opts.show_min_max_dots {
        let mut min_pt: Option<(Origin, f64)> = None;
        let mut max_pt: Option<(Origin, f64)> = None;
        for pt in &prep.sampled {
            if !pt.is_finite() {
                continue;
            }
            let pos = Origin {
                x: px(x_scale.value_to_px(pt.x)),
                y: px(y_scale.value_to_px(pt.y).clamp(y_top, y_bot)),
            };
            if min_pt.is_none_or(|(_, v)| pt.y < v) {
                min_pt = Some((pos, pt.y));
            }
            if max_pt.is_none_or(|(_, v)| pt.y > v) {
                max_pt = Some((pos, pt.y));
            }
        }
        if let Some((pos, _)) = min_pt {
            cache.dots.push((pos, 2.5, neg_color));
        }
        if let Some((pos, _)) = max_pt {
            cache.dots.push((pos, 2.5, primary));
        }
    }

    if opts.show_end_dot
        && opts.kind != SparklineKind::Bar
        && let Some(last) = prep.sampled.iter().rev().find(|p| p.is_finite())
    {
        let pos = Origin {
            x: px(x_scale.value_to_px(last.x)),
            y: px(y_scale.value_to_px(last.y).clamp(y_top, y_bot)),
        };
        cache.dots.push((pos, 3.6, style.dot_stroke_color));
        cache.dots.push((pos, 2.4, primary));
    }
}

fn paint_sparkline_base(
    cx: &mut PaintContext<'_>,
    cache: &SparklineCache,
    style: &ChartStyle,
    opts: SparklineRenderOpts,
    bounds: Size,
) -> Result<()> {
    let w = bounds.width.get();
    let h = bounds.height.get();
    if w < 4.0 || h < 4.0 || cache.prep.is_none() {
        return Ok(());
    }
    let (x0, x1, _, _) = sparkline_inner_bounds(bounds);
    if let Some(ref_y) = cache.ref_y {
        draw_rule_line(
            cx,
            Origin {
                x: px(x0),
                y: px(ref_y),
            },
            Origin {
                x: px(x1),
                y: px(ref_y),
            },
            style.grid_color,
            px(1.0),
            Some(StrokeDash::new(px(3.0), px(3.0))),
        )?;
    }

    let primary = opts.color.unwrap_or_else(|| style.series_color(0));
    if opts.kind == SparklineKind::Bar {
        for bar in &cache.bars {
            cx.fill_rounded_rect(bar.origin, bar.size, bar.radius, bar.color)?;
        }
    } else {
        if let Some(fill) = &cache.area_fill {
            for poly in &cache.area_polys {
                cx.fill_polygon(Rc::clone(poly), fill.clone())?;
            }
        }
        let stroke = Stroke::new(opts.stroke_width).with_cap(LineCap::Round);
        for run in &cache.stroke_runs {
            cx.stroke_polyline(Rc::clone(run), stroke, primary)?;
        }
    }
    for &(pos, r, color) in &cache.dots {
        cx.fill_circle(pos, px(r), color)?;
    }
    Ok(())
}

fn paint_sparkline_hover(
    cx: &mut PaintContext<'_>,
    prep: &PreparedSparkline,
    style: &ChartStyle,
    opts: SparklineRenderOpts,
    idx: usize,
) -> Result<()> {
    let bounds = cx.size;
    let w = bounds.width.get();
    let h = bounds.height.get();
    if w < 4.0 || h < 4.0 {
        return Ok(());
    }
    let Some(pt) = prep.sampled.get(idx).filter(|p| p.is_finite()) else {
        return Ok(());
    };
    let (x0, x1, y_top, y_bot) = sparkline_inner_bounds(bounds);
    let x_scale = LinearScale::new(prep.x_domain, x0, x1);
    let y_scale = LinearScale::new(prep.y_domain, y_bot, y_top);
    let primary = opts.color.unwrap_or_else(|| style.series_color(0));
    let neg_color = opts.negative_color.unwrap_or(style.reference_line_color);

    let hx = if opts.kind == SparklineKind::Bar {
        let slot_w = (x1 - x0) / prep.sampled.len().max(1) as f32;
        x0 + (idx as f32 + 0.5) * slot_w
    } else {
        x_scale.value_to_px(pt.x)
    };
    let hy = y_scale.value_to_px(pt.y).clamp(y_top, y_bot);
    draw_rule_line(
        cx,
        Origin {
            x: px(hx),
            y: px(0.0),
        },
        Origin {
            x: px(hx),
            y: px(h),
        },
        style.crosshair_color,
        px(1.0),
        style.crosshair_dash,
    )?;
    let dot_pos = Origin {
        x: px(hx),
        y: px(hy),
    };
    cx.fill_circle(dot_pos, px(4.0), style.dot_stroke_color)?;
    cx.fill_circle(
        dot_pos,
        px(2.6),
        if pt.y < 0.0 && opts.kind == SparklineKind::Bar {
            neg_color
        } else {
            primary
        },
    )
}

fn render_sparkline(cfg: SparklineConfig, cx: &mut Context<'_>) -> AnyElement {
    let runtime = resolve_widget_theme(cx, cfg.theme);
    let style_hook = cfg.style_hook;
    let style_sig = cx
        .derived(move |r| {
            let spec = ChartSpec {
                variant: Some("plain"),
            };
            let mut style = match runtime {
                Some(rt) => r.read(rt.state_signal())?.theme.chart_style(spec),
                None => UnstyledTheme.chart_style(spec),
            };
            if let Some(hook) = &style_hook {
                hook(&mut style, r)?;
            }
            Ok(style)
        })
        .expect("sparkline style");

    let data_rc = Rc::new(cfg.data);
    let cache_rc = Rc::new(RefCell::new(SparklineCache::default()));
    let opts = cfg.opts;
    let interactive = cfg.interactive;
    let inspected_idx: Signal<Option<usize>> = cx.signal(None);

    // Base canvas NEVER reads `inspected_idx` so hover skips re-downsampling and re-recording.
    let base_canvas = {
        let data = Rc::clone(&data_rc);
        let cache_c = Rc::clone(&cache_rc);
        div().w_full().h_full().paint(move |paint_cx| {
            let style = paint_cx.read(style_sig)?.clone();
            let bounds = paint_cx.size;
            let mut cache = cache_c.borrow_mut();
            let stamp = ensure_prepared_sparkline(&mut cache, &data, opts, paint_cx)?;
            ensure_sparkline_geometry(&mut cache, stamp, &style, opts, bounds);
            paint_sparkline_base(paint_cx, &cache, &style, opts, bounds)
        })
    };

    let mut root = div()
        .w(cfg.width)
        .h(cfg.height)
        .relative()
        .overflow_hidden()
        .role(Role::Image)
        .label(cfg.accessible_label)
        .child(base_canvas);

    if interactive {
        let hover_overlay = {
            let data = Rc::clone(&data_rc);
            let cache_c = Rc::clone(&cache_rc);
            div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .paint(move |paint_cx| {
                    let Some(idx) = *paint_cx.read(inspected_idx)? else {
                        return Ok(());
                    };
                    let style = paint_cx.read(style_sig)?.clone();
                    let mut cache = cache_c.borrow_mut();
                    let _ = ensure_prepared_sparkline(&mut cache, &data, opts, paint_cx)?;
                    let Some(prep) = &cache.prep else {
                        return Ok(());
                    };
                    paint_sparkline_hover(paint_cx, prep, &style, opts, idx)
                })
        };
        let on_hover = cfg.on_hover;
        let last_emitted: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        root = root
            .child(hover_overlay)
            .cursor(Cursor::Crosshair)
            .on_hover_position({
                let data = Rc::clone(&data_rc);
                let cache_c = Rc::clone(&cache_rc);
                move |hover, cx| {
                    let Some(hover) = hover else {
                        if cx.read(inspected_idx)?.is_some() {
                            cx.set(inspected_idx, None)?;
                        }
                        if (*last_emitted.borrow()).is_some() {
                            *last_emitted.borrow_mut() = None;
                            if let Some(cb) = &on_hover {
                                cb(None, cx)?;
                            }
                        }
                        return Ok(());
                    };
                    let hit = {
                        let mut cache = cache_c.borrow_mut();
                        let _ = ensure_prepared_sparkline(&mut cache, &data, opts, cx)?;
                        cache.prep.as_ref().and_then(|prep| {
                            compute_sparkline_hit(
                                prep,
                                opts.kind,
                                hover.position.x.get(),
                                hover.size,
                            )
                        })
                    };
                    let next_idx = hit.map(|h| h.index);
                    if *cx.read(inspected_idx)? == next_idx {
                        return Ok(());
                    }
                    cx.set(inspected_idx, next_idx)?;
                    if *last_emitted.borrow() != next_idx {
                        *last_emitted.borrow_mut() = next_idx;
                        if let Some(cb) = &on_hover {
                            cb(hit.as_ref(), cx)?;
                        }
                    }
                    Ok(())
                }
            });
    }

    root.style().refine(&cfg.user_style);
    if let Some(decorator) = cfg.decorator {
        return decorator(root, cx).unwrap_or_else(|_| div().w(px(0.0)).into_element());
    }
    root.into_element()
}
