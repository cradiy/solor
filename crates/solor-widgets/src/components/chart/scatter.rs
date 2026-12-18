//! Interactive multi-series [`ScatterChart`] with configurable marker shapes,
//! area-proportional bubble sizing, nearest-point pickup, crosshair inspection, and zoom/pan.
use std::{cell::RefCell, rc::Rc, sync::Arc};

use anyhow::Result;
use solor::{
    AnyElement, Context, Div, FillRule, Instant, IntoElement, Length, LineCap, PaintContext,
    Pixels, ReadContext, Render, Rgba, SharedString, Signal, Stroke, StyleRefinement, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    layout::{Origin, Size},
    px,
    style::{Cursor, PointerEvents, Property},
    text,
};

use super::{
    data::{ChartPoint, ChartReadContext, ChartReferenceLine},
    frame::{
        AxisTickLabel, ChartAxisConfig, ChartDecorator, ChartGridConfig, ChartHit, ChartHitEntry,
        ChartHoverCallback, ChartLegendPosition, ChartStyleHook, LegendItemSpec,
        TooltipRenderModel, assemble_chart_shell, bind_focus_outline, build_legend_bar,
        build_tooltip_card, build_x_axis_strip, build_y_axis_strip, compute_tooltip_model,
        draw_rule_line, paint_grid_and_axes, paint_reference_lines,
    },
    scale::{LinearScale, NumericDomain, format_tick_value, nice_ticks},
    viewport::{ChartViewport, ChartViewportState},
};
use crate::appearance::{
    ChartSpec, ChartStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, color_with_alpha,
    resolve_widget_theme,
};

/// One datum plotted by [`ScatterChart`], supporting optional bubble size and label.
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterPoint {
    /// Horizontal numeric coordinate.
    pub x: f64,
    /// Vertical numeric coordinate.
    pub y: f64,
    /// Optional bubble magnitude scaled into `bubble_radius_range` by area (`sqrt`).
    pub size: Option<f64>,
    /// Optional point label shown as the hover tooltip header.
    pub label: Option<SharedString>,
}

impl ScatterPoint {
    /// Creates a finite or non-finite scatter point at `(x, y)`.
    pub const fn new(x: f64, y: f64) -> Self {
        Self {
            x,
            y,
            size: None,
            label: None,
        }
    }

    /// Assigns an optional bubble magnitude for area-proportional marker sizing.
    pub fn with_size(mut self, size: f64) -> Self {
        self.size = Some(size);
        self
    }

    /// Assigns an optional custom label displayed in the inspection tooltip.
    pub fn with_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Returns `true` when `x` and `y` are finite numbers.
    #[inline]
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// Marker geometry rendered for each datum in a [`ScatterSeries`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScatterMarkerShape {
    /// Circular dot or bubble.
    #[default]
    Circle,
    /// Axis-aligned square marker.
    Square,
    /// Rotated 45-degree diamond marker.
    Diamond,
    /// Upward-pointing equilateral-like triangle marker.
    Triangle,
}

/// Static or reactive scatter data source backing a [`ScatterSeries`].
#[derive(Clone, Debug)]
pub enum ScatterDataSource {
    /// Immutable shared scatter slice.
    Static(Arc<[ScatterPoint]>),
    /// Reactive scatter slice signal.
    Signal(Signal<Arc<[ScatterPoint]>>),
}

impl ScatterDataSource {
    pub(crate) fn read<'a>(&'a self, cx: &'a impl ChartReadContext) -> Result<&'a [ScatterPoint]> {
        match self {
            Self::Static(slice) => Ok(slice.as_ref()),
            Self::Signal(sig) => Ok(cx.read_sig(*sig)?.as_ref()),
        }
    }
}

impl From<Vec<ScatterPoint>> for ScatterDataSource {
    fn from(points: Vec<ScatterPoint>) -> Self {
        Self::Static(Arc::from(points))
    }
}

impl From<Arc<[ScatterPoint]>> for ScatterDataSource {
    fn from(points: Arc<[ScatterPoint]>) -> Self {
        Self::Static(points)
    }
}

impl From<&[ScatterPoint]> for ScatterDataSource {
    fn from(points: &[ScatterPoint]) -> Self {
        Self::Static(Arc::from(points))
    }
}

impl From<Signal<Arc<[ScatterPoint]>>> for ScatterDataSource {
    fn from(signal: Signal<Arc<[ScatterPoint]>>) -> Self {
        Self::Signal(signal)
    }
}

impl From<Vec<ChartPoint>> for ScatterDataSource {
    fn from(points: Vec<ChartPoint>) -> Self {
        let converted: Vec<ScatterPoint> = points
            .into_iter()
            .map(|p| ScatterPoint::new(p.x, p.y))
            .collect();
        Self::Static(Arc::from(converted))
    }
}

/// One named series rendered inside a [`ScatterChart`].
#[derive(Clone, Debug)]
pub struct ScatterSeries {
    /// Display name shown in the legend and tooltip.
    pub name: SharedString,
    /// Static or reactive point data source.
    pub data: ScatterDataSource,
    /// Optional explicit color override (defaults to the theme categorical cycle).
    pub color: Option<Rgba>,
    /// Marker geometry shape (defaults to [`ScatterMarkerShape::Circle`]).
    pub shape: ScatterMarkerShape,
    /// Default marker radius when points do not supply `size` (defaults to `4.5px`).
    pub radius: Pixels,
    /// Interior marker fill opacity (`0.0..=1.0`, defaults to `0.78`).
    pub fill_opacity: f32,
    /// Marker outline stroke width (defaults to `1.25px`).
    pub stroke_width: Pixels,
}

impl ScatterSeries {
    /// Creates a scatter series using default circle markers and theme palette coloring.
    pub fn new(name: impl Into<SharedString>, data: impl Into<ScatterDataSource>) -> Self {
        Self {
            name: name.into(),
            data: data.into(),
            color: None,
            shape: ScatterMarkerShape::Circle,
            radius: px(4.5),
            fill_opacity: 0.78,
            stroke_width: px(1.25),
        }
    }

    /// Sets an explicit marker fill and outline color.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets the marker shape (`Circle`, `Square`, `Diamond`, or `Triangle`).
    pub fn shape(mut self, shape: ScatterMarkerShape) -> Self {
        self.shape = shape;
        self
    }

    /// Sets the default marker radius for points without a bubble `size`.
    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = px(radius.get().max(1.5));
        self
    }

    /// Sets marker fill opacity (`0.0..=1.0`).
    pub fn fill_opacity(mut self, opacity: f32) -> Self {
        self.fill_opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Sets marker outline stroke width.
    pub fn stroke_width(mut self, width: Pixels) -> Self {
        self.stroke_width = px(width.get().max(0.0));
        self
    }
}

struct ScatterChartConfig {
    series: Vec<ScatterSeries>,
    bubble_min_radius: Pixels,
    bubble_max_radius: Pixels,
    max_render_points: usize,
    x_axis: ChartAxisConfig,
    y_axis: ChartAxisConfig,
    grid: ChartGridConfig,
    legend: ChartLegendPosition,
    tooltip: bool,
    reference_lines: Vec<ChartReferenceLine>,
    viewport: Option<ChartViewportState>,
    zoomable: bool,
    pannable: bool,
    height: Length,
    empty_label: SharedString,
    accessible_label: SharedString,
    on_hover: Option<ChartHoverCallback>,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ChartStyleHook>,
    decorator: Option<ChartDecorator>,
}

/// Interactive XY scatter and bubble chart supporting custom marker shapes,
/// area-proportional bubble sizing, nearest-point pickup, and horizontal zoom/pan.
pub struct ScatterChart {
    cfg: ScatterChartConfig,
}

impl ScatterChart {
    /// Creates a [`ScatterChart`] plotting the supplied `series`.
    pub fn new(series: impl IntoIterator<Item = ScatterSeries>) -> Self {
        Self {
            cfg: ScatterChartConfig {
                series: series.into_iter().collect(),
                bubble_min_radius: px(4.0),
                bubble_max_radius: px(18.0),
                max_render_points: 4096,
                x_axis: ChartAxisConfig::default(),
                y_axis: ChartAxisConfig::default(),
                grid: ChartGridConfig::new()
                    .horizontal(true)
                    .vertical(true)
                    .dashed(true),
                legend: ChartLegendPosition::Top,
                tooltip: true,
                reference_lines: Vec::new(),
                viewport: None,
                zoomable: false,
                pannable: false,
                height: Length::from(px(240.0)),
                empty_label: SharedString::from_static("No chart data"),
                accessible_label: SharedString::from_static("Scatter chart"),
                on_hover: None,
                variant: None,
                theme: None,
                user_style: StyleRefinement::default(),
                style_hook: None,
                decorator: None,
            },
        }
    }

    /// Appends one additional [`ScatterSeries`].
    pub fn series(mut self, series: ScatterSeries) -> Self {
        self.cfg.series.push(series);
        self
    }

    /// Sets the minimum and maximum rendered radii used when points specify `size`.
    pub fn bubble_radius_range(mut self, min: Pixels, max: Pixels) -> Self {
        let lo = min.get().max(1.5);
        let hi = max.get().max(lo);
        self.cfg.bubble_min_radius = px(lo);
        self.cfg.bubble_max_radius = px(hi);
        self
    }

    /// Sets the total visible point render cap before uniform stride sampling (default `4096`).
    pub fn max_render_points(mut self, count: usize) -> Self {
        self.cfg.max_render_points = count.max(32);
        self
    }

    /// Configures X axis visibility, bounds, tick density, and formatting.
    pub fn x_axis(mut self, axis: ChartAxisConfig) -> Self {
        self.cfg.x_axis = axis;
        self
    }

    /// Configures Y axis visibility, bounds, tick density, and formatting.
    pub fn y_axis(mut self, axis: ChartAxisConfig) -> Self {
        self.cfg.y_axis = axis;
        self
    }

    /// Configures horizontal and vertical gridlines.
    pub fn grid(mut self, grid: ChartGridConfig) -> Self {
        self.cfg.grid = grid;
        self
    }

    /// Sets interactive legend placement (`Top`, `Bottom`, `None`).
    pub fn legend(mut self, legend: ChartLegendPosition) -> Self {
        self.cfg.legend = legend;
        self
    }

    /// Enables or disables the floating hover tooltip card.
    pub fn tooltip(mut self, enabled: bool) -> Self {
        self.cfg.tooltip = enabled;
        self
    }

    /// Adds a horizontal or vertical [`ChartReferenceLine`] across the plot area.
    pub fn reference_line(mut self, line: ChartReferenceLine) -> Self {
        self.cfg.reference_lines.push(line);
        self
    }

    /// Connects an external [`ChartViewportState`] for programmatic or shared zoom/pan control.
    pub fn viewport(mut self, state: ChartViewportState) -> Self {
        self.cfg.viewport = Some(state);
        self
    }

    /// Enables pointer-anchored wheel zoom and keyboard `+`/`-`/`0` zoom controls.
    pub fn zoomable(mut self, enabled: bool) -> Self {
        self.cfg.zoomable = enabled;
        self
    }

    /// Enables horizontal drag panning when zoomed into a sub-window.
    pub fn pannable(mut self, enabled: bool) -> Self {
        self.cfg.pannable = enabled;
        self
    }

    /// Sets the outer chart height (default `240px`).
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.cfg.height = height.into();
        self
    }

    /// Sets the placeholder text displayed when no finite points exist.
    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cfg.empty_label = label.into();
        self
    }

    /// Sets the accessibility label reported on the chart region.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cfg.accessible_label = label.into();
        self
    }

    /// Registers a callback invoked when hovered or keyboard-inspected datum changes.
    pub fn on_hover(
        mut self,
        f: impl Fn(Option<&ChartHit>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.cfg.on_hover = Some(Rc::new(f));
        self
    }

    /// Selects a styled variant (`"default"`, `"card"`, or `"plain"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.cfg.variant = Some(variant.into());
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

impl Styled for ScatterChart {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.cfg.user_style
    }
}

impl Render for ScatterChart {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        render_scatter_chart(self.cfg, cx)
    }
}

fn is_hidden(mask: u64, index: usize) -> bool {
    index < 64 && (mask & (1_u64 << index)) != 0
}

const HIT_GRID_DIM: usize = 16;

const UNIT_CIRCLE_16: [(f32, f32); 16] = [
    (1.0, 0.0),
    (0.923_879_5, 0.382_683_43),
    (0.707_106_77, 0.707_106_77),
    (0.382_683_43, 0.923_879_5),
    (0.0, 1.0),
    (-0.382_683_43, 0.923_879_5),
    (-0.707_106_77, 0.707_106_77),
    (-0.923_879_5, 0.382_683_43),
    (-1.0, 0.0),
    (-0.923_879_5, -0.382_683_43),
    (-0.707_106_77, -0.707_106_77),
    (-0.382_683_43, -0.923_879_5),
    (0.0, -1.0),
    (0.382_683_43, -0.923_879_5),
    (0.707_106_77, -0.707_106_77),
    (0.923_879_5, -0.382_683_43),
];

#[derive(Clone, Copy, PartialEq, Eq)]
struct ScatterViewportKey {
    x_min_bits: Option<u64>,
    x_max_bits: Option<u64>,
    min_zoom_bits: u64,
    max_zoom_bits: u64,
    follow_latest: bool,
}

impl From<ChartViewport> for ScatterViewportKey {
    fn from(vp: ChartViewport) -> Self {
        Self {
            x_min_bits: vp.x_domain.map(|(a, _)| a.to_bits()),
            x_max_bits: vp.x_domain.map(|(_, b)| b.to_bits()),
            min_zoom_bits: vp.min_zoom.to_bits(),
            max_zoom_bits: vp.max_zoom.to_bits(),
            follow_latest: vp.follow_latest,
        }
    }
}

#[derive(Clone)]
struct ScatterMeta {
    stamps: Rc<[u64]>,
    hidden_mask: u64,
    viewport_key: ScatterViewportKey,
    full_x: NumericDomain,
    eff_x: NumericDomain,
    y_domain: NumericDomain,
    size_range: Option<(f64, f64)>,
    has_data: bool,
}

impl ScatterDataSource {
    fn stamp(&self, cx: &impl ChartReadContext) -> Result<u64> {
        let slice = self.read(cx)?;
        Ok(((slice.as_ptr() as usize as u64) << 16) ^ (slice.len() as u64))
    }
}

fn pad_domain(mut domain: NumericDomain, axis: &ChartAxisConfig) -> NumericDomain {
    if axis.include_zero {
        domain.min = domain.min.min(0.0);
        domain.max = domain.max.max(0.0);
    }
    let span = (domain.max - domain.min).abs();
    let pad = if span > f64::EPSILON {
        span * 0.06
    } else {
        1.0
    };
    if axis.min.is_none() && !(axis.include_zero && domain.min == 0.0) {
        domain.min -= pad;
    }
    if axis.max.is_none() && !(axis.include_zero && domain.max == 0.0) {
        domain.max += pad;
    }
    if let Some(lo) = axis.min {
        domain.min = lo;
    }
    if let Some(hi) = axis.max {
        domain.max = hi;
    }
    domain.normalize()
}

fn resolve_scatter_meta(
    series: &[ScatterSeries],
    cx: &impl ChartReadContext,
    hidden_mask: u64,
    x_axis: &ChartAxisConfig,
    y_axis: &ChartAxisConfig,
    viewport_and_cache: (&ChartViewportState, &Rc<RefCell<Option<ScatterMeta>>>),
) -> Result<ScatterMeta> {
    let (viewport, meta_cache) = viewport_and_cache;
    let vp_key = ScatterViewportKey::from(viewport.viewport(cx)?);
    let mut stamps = Vec::with_capacity(series.len());
    for ser in series {
        stamps.push(ser.data.stamp(cx)?);
    }

    if let Some(cached) = meta_cache.borrow().as_ref()
        && cached.hidden_mask == hidden_mask
        && cached.viewport_key == vp_key
        && cached.stamps.as_ref() == stamps.as_slice()
    {
        return Ok(cached.clone());
    }

    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut has_finite = false;

    for (idx, ser) in series.iter().enumerate() {
        if is_hidden(hidden_mask, idx) {
            continue;
        }
        let pts = ser.data.read(cx)?;
        for pt in pts {
            if pt.is_finite() {
                x_min = x_min.min(pt.x);
                x_max = x_max.max(pt.x);
                has_finite = true;
            }
        }
    }

    let meta = if !has_finite {
        let fallback = NumericDomain { min: 0.0, max: 1.0 };
        ScatterMeta {
            stamps: Rc::from(stamps),
            hidden_mask,
            viewport_key: vp_key,
            full_x: fallback,
            eff_x: fallback,
            y_domain: fallback,
            size_range: None,
            has_data: false,
        }
    } else {
        let full_x = pad_domain(
            NumericDomain {
                min: x_min,
                max: x_max,
            },
            x_axis,
        );
        let eff_x = viewport.effective_x_domain(cx, full_x)?;

        let mut y_min = f64::INFINITY;
        let mut y_max = f64::NEG_INFINITY;
        let mut found_visible_y = false;
        let mut sz_min = f64::INFINITY;
        let mut sz_max = f64::NEG_INFINITY;
        let mut found_size = false;

        for (idx, ser) in series.iter().enumerate() {
            if is_hidden(hidden_mask, idx) {
                continue;
            }
            let pts = ser.data.read(cx)?;
            for pt in pts {
                if !pt.is_finite() {
                    continue;
                }
                if let Some(sz) = pt.size
                    && sz.is_finite()
                    && sz >= 0.0
                {
                    sz_min = sz_min.min(sz);
                    sz_max = sz_max.max(sz);
                    found_size = true;
                }
                if pt.x >= eff_x.min && pt.x <= eff_x.max {
                    y_min = y_min.min(pt.y);
                    y_max = y_max.max(pt.y);
                    found_visible_y = true;
                }
            }
        }

        if !found_visible_y {
            for (idx, ser) in series.iter().enumerate() {
                if is_hidden(hidden_mask, idx) {
                    continue;
                }
                let pts = ser.data.read(cx)?;
                for pt in pts {
                    if pt.is_finite() {
                        y_min = y_min.min(pt.y);
                        y_max = y_max.max(pt.y);
                    }
                }
            }
        }

        let y_domain = pad_domain(
            NumericDomain {
                min: y_min,
                max: y_max,
            },
            y_axis,
        );
        let size_range = found_size.then_some((sz_min, sz_max));
        ScatterMeta {
            stamps: Rc::from(stamps),
            hidden_mask,
            viewport_key: vp_key,
            full_x,
            eff_x,
            y_domain,
            size_range,
            has_data: true,
        }
    };

    *meta_cache.borrow_mut() = Some(meta.clone());
    Ok(meta)
}

fn marker_radius_px(
    point: &ScatterPoint,
    series: &ScatterSeries,
    size_range: Option<(f64, f64)>,
    bubble_min: f32,
    bubble_max: f32,
) -> f32 {
    if let (Some(sz), Some((lo, hi))) = (point.size, size_range)
        && sz.is_finite()
        && sz >= 0.0
    {
        let norm = if hi > lo {
            ((sz - lo) / (hi - lo)).clamp(0.0, 1.0).sqrt() as f32
        } else {
            0.5
        };
        return bubble_min + (bubble_max - bubble_min) * norm;
    }
    series.radius.get().max(1.5)
}

fn format_axis_val(axis: &ChartAxisConfig, value: f64, step: f64) -> SharedString {
    if let Some(fmt) = &axis.formatter {
        fmt(value)
    } else {
        format_tick_value(value, step)
    }
}

fn marker_contour(cx_px: f32, cy_px: f32, radius: f32, shape: ScatterMarkerShape) -> Rc<[Origin]> {
    match shape {
        ScatterMarkerShape::Circle => {
            let mut ring = [Origin::default(); 16];
            for (i, &(ux, uy)) in UNIT_CIRCLE_16.iter().enumerate() {
                ring[i] = Origin {
                    x: px(cx_px + radius * ux),
                    y: px(cy_px + radius * uy),
                };
            }
            Rc::from(ring.as_slice())
        }
        ScatterMarkerShape::Square => {
            let x0 = cx_px - radius;
            let y0 = cy_px - radius;
            let x1 = cx_px + radius;
            let y1 = cy_px + radius;
            Rc::from([
                Origin {
                    x: px(x0),
                    y: px(y0),
                },
                Origin {
                    x: px(x1),
                    y: px(y0),
                },
                Origin {
                    x: px(x1),
                    y: px(y1),
                },
                Origin {
                    x: px(x0),
                    y: px(y1),
                },
            ])
        }
        ScatterMarkerShape::Diamond => Rc::from([
            Origin {
                x: px(cx_px),
                y: px(cy_px - radius),
            },
            Origin {
                x: px(cx_px + radius),
                y: px(cy_px),
            },
            Origin {
                x: px(cx_px),
                y: px(cy_px + radius),
            },
            Origin {
                x: px(cx_px - radius),
                y: px(cy_px),
            },
        ]),
        ScatterMarkerShape::Triangle => Rc::from([
            Origin {
                x: px(cx_px),
                y: px(cy_px - radius * 1.08),
            },
            Origin {
                x: px(cx_px + radius * 0.96),
                y: px(cy_px + radius * 0.78),
            },
            Origin {
                x: px(cx_px - radius * 0.96),
                y: px(cy_px + radius * 0.78),
            },
        ]),
    }
}

fn paint_marker(
    cx: &mut PaintContext<'_>,
    center: Origin,
    radius: f32,
    shape: ScatterMarkerShape,
    fill_color: Rgba,
    stroke_color: Rgba,
    stroke_width: Pixels,
) -> Result<()> {
    let sw = stroke_width.get().max(0.0);
    let stroke = Stroke::new(px(sw)).with_cap(LineCap::Round);
    match shape {
        ScatterMarkerShape::Circle => {
            cx.fill_circle(center, px(radius), fill_color)?;
            if sw > 0.1 {
                let mut ring = [Origin::default(); 16];
                for (i, &(ux, uy)) in UNIT_CIRCLE_16.iter().enumerate() {
                    ring[i] = Origin {
                        x: px(center.x.get() + radius * ux),
                        y: px(center.y.get() + radius * uy),
                    };
                }
                cx.stroke_polygon(ring, stroke, stroke_color)?;
            }
        }
        ScatterMarkerShape::Square => {
            let x0 = center.x.get() - radius;
            let y0 = center.y.get() - radius;
            let x1 = center.x.get() + radius;
            let y1 = center.y.get() + radius;
            let poly = [
                Origin {
                    x: px(x0),
                    y: px(y0),
                },
                Origin {
                    x: px(x1),
                    y: px(y0),
                },
                Origin {
                    x: px(x1),
                    y: px(y1),
                },
                Origin {
                    x: px(x0),
                    y: px(y1),
                },
            ];
            cx.fill_polygon(poly, fill_color)?;
            if sw > 0.1 {
                cx.stroke_polygon(poly, stroke, stroke_color)?;
            }
        }
        ScatterMarkerShape::Diamond => {
            let poly = [
                Origin {
                    x: center.x,
                    y: px(center.y.get() - radius),
                },
                Origin {
                    x: px(center.x.get() + radius),
                    y: center.y,
                },
                Origin {
                    x: center.x,
                    y: px(center.y.get() + radius),
                },
                Origin {
                    x: px(center.x.get() - radius),
                    y: center.y,
                },
            ];
            cx.fill_polygon(poly, fill_color)?;
            if sw > 0.1 {
                cx.stroke_polygon(poly, stroke, stroke_color)?;
            }
        }
        ScatterMarkerShape::Triangle => {
            let poly = [
                Origin {
                    x: center.x,
                    y: px(center.y.get() - radius * 1.08),
                },
                Origin {
                    x: px(center.x.get() + radius * 0.96),
                    y: px(center.y.get() + radius * 0.78),
                },
                Origin {
                    x: px(center.x.get() - radius * 0.96),
                    y: px(center.y.get() + radius * 0.78),
                },
            ];
            cx.fill_polygon(poly, fill_color)?;
            if sw > 0.1 {
                cx.stroke_polygon(poly, stroke, stroke_color)?;
            }
        }
    }
    Ok(())
}

struct PreparedScatterSeriesBatch {
    fill_color: Rgba,
    stroke_color: Rgba,
    stroke_width: Pixels,
    contours: Vec<Rc<[Origin]>>,
}

#[derive(Clone, Copy)]
struct ScatterHitCell {
    s_idx: usize,
    p_idx: usize,
    x_px: f32,
    y_px: f32,
    threshold: f32,
}

#[derive(Clone, PartialEq, Eq)]
struct ScatterGeomKey {
    stamps: Vec<u64>,
    x_min_bits: u64,
    x_max_bits: u64,
    y_min_bits: u64,
    y_max_bits: u64,
    width_bits: u32,
    height_bits: u32,
    hidden_mask: u64,
    series_colors: Vec<Rgba>,
}

#[derive(Clone, PartialEq, Eq)]
struct ScatterHitGridKey {
    stamps: Vec<u64>,
    x_min_bits: u64,
    x_max_bits: u64,
    y_min_bits: u64,
    y_max_bits: u64,
    width_bits: u32,
    height_bits: u32,
    hidden_mask: u64,
}

struct ScatterGeometryCache {
    key: Option<ScatterGeomKey>,
    grid_key: Option<ScatterHitGridKey>,
    has_data: bool,
    x_scale: LinearScale,
    y_scale: LinearScale,
    x_tick_px: Vec<f32>,
    y_tick_px: Vec<f32>,
    batches: Vec<PreparedScatterSeriesBatch>,
    buckets: Vec<Vec<ScatterHitCell>>,
    max_threshold: f32,
    grid_w: f32,
    grid_h: f32,
}

impl Default for ScatterGeometryCache {
    fn default() -> Self {
        Self {
            key: None,
            grid_key: None,
            has_data: false,
            x_scale: LinearScale::new(NumericDomain { min: 0.0, max: 1.0 }, 0.0, 1.0),
            y_scale: LinearScale::new(NumericDomain { min: 0.0, max: 1.0 }, 1.0, 0.0),
            x_tick_px: Vec::new(),
            y_tick_px: Vec::new(),
            batches: Vec::new(),
            buckets: vec![Vec::new(); HIT_GRID_DIM * HIT_GRID_DIM],
            max_threshold: 16.0,
            grid_w: 1.0,
            grid_h: 1.0,
        }
    }
}

#[derive(Clone, Copy)]
struct ScatterBuildCfg<'a> {
    bubble_min: f32,
    bubble_max: f32,
    max_render_points: usize,
    x_axis: &'a ChartAxisConfig,
    y_axis: &'a ChartAxisConfig,
    grid: ChartGridConfig,
}

fn rebuild_scatter_geometry(
    cache: &mut ScatterGeometryCache,
    key: ScatterGeomKey,
    meta: &ScatterMeta,
    series_list: &[ScatterSeries],
    style: &ChartStyle,
    cfg: ScatterBuildCfg<'_>,
    cx: &impl ChartReadContext,
) -> Result<()> {
    let w = f32::from_bits(key.width_bits);
    let h = f32::from_bits(key.height_bits);
    let hidden_mask = key.hidden_mask;
    cache.key = Some(key);
    cache.batches.clear();
    cache.x_tick_px.clear();
    cache.y_tick_px.clear();

    let x_scale = LinearScale::new(meta.eff_x, 0.0, w);
    let y_scale = LinearScale::new(meta.y_domain, h, 0.0);
    cache.x_scale = x_scale;
    cache.y_scale = y_scale;
    cache.has_data = meta.has_data;

    if meta.has_data && cfg.grid.horizontal {
        cache.y_tick_px = nice_ticks(meta.y_domain.min, meta.y_domain.max, cfg.y_axis.tick_count)
            .into_iter()
            .map(|v| y_scale.value_to_px(v))
            .filter(|&y| y >= -1.0 && y <= h + 1.0)
            .collect();
    }
    if meta.has_data && cfg.grid.vertical {
        cache.x_tick_px = nice_ticks(meta.eff_x.min, meta.eff_x.max, cfg.x_axis.tick_count)
            .into_iter()
            .map(|v| x_scale.value_to_px(v))
            .filter(|&x| x >= -1.0 && x <= w + 1.0)
            .collect();
    }

    if !meta.has_data || w < 1.0 || h < 1.0 {
        return Ok(());
    }

    let mut total_visible = 0_usize;
    for (idx, ser) in series_list.iter().enumerate() {
        if !is_hidden(hidden_mask, idx) {
            total_visible += ser.data.read(cx)?.len();
        }
    }
    let stride = if total_visible > cfg.max_render_points {
        (total_visible / cfg.max_render_points).max(1)
    } else {
        1
    };

    for (s_idx, series) in series_list.iter().enumerate() {
        if is_hidden(hidden_mask, s_idx) {
            continue;
        }
        let pts = series.data.read(cx)?;
        let color = series.color.unwrap_or_else(|| style.series_color(s_idx));
        let fill_color = color_with_alpha(color, series.fill_opacity);
        let mut contours = Vec::with_capacity((pts.len() / stride).min(cfg.max_render_points) + 1);

        for pt in pts.iter().step_by(stride) {
            if !pt.is_finite() || pt.x < meta.eff_x.min || pt.x > meta.eff_x.max {
                continue;
            }
            let r = marker_radius_px(pt, series, meta.size_range, cfg.bubble_min, cfg.bubble_max);
            let cx_px = x_scale.value_to_px(pt.x);
            let cy_px = y_scale.value_to_px(pt.y);
            contours.push(marker_contour(cx_px, cy_px, r, series.shape));
        }

        if !contours.is_empty() {
            cache.batches.push(PreparedScatterSeriesBatch {
                fill_color,
                stroke_color: color,
                stroke_width: series.stroke_width,
                contours,
            });
        }
    }
    Ok(())
}

fn ensure_scatter_hit_grid(
    cache: &mut ScatterGeometryCache,
    meta: &ScatterMeta,
    series_list: &[ScatterSeries],
    bubble_range: (f32, f32),
    bounds: Size,
    cx: &impl ChartReadContext,
) -> Result<()> {
    let w = bounds.width.get();
    let h = bounds.height.get();
    let gkey = ScatterHitGridKey {
        stamps: meta.stamps.to_vec(),
        x_min_bits: meta.eff_x.min.to_bits(),
        x_max_bits: meta.eff_x.max.to_bits(),
        y_min_bits: meta.y_domain.min.to_bits(),
        y_max_bits: meta.y_domain.max.to_bits(),
        width_bits: w.to_bits(),
        height_bits: h.to_bits(),
        hidden_mask: meta.hidden_mask,
    };
    if cache.grid_key.as_ref() == Some(&gkey) {
        return Ok(());
    }
    cache.grid_key = Some(gkey);
    for bucket in &mut cache.buckets {
        bucket.clear();
    }
    cache.max_threshold = 16.0;
    cache.grid_w = w.max(1.0);
    cache.grid_h = h.max(1.0);

    if !meta.has_data || w < 1.0 || h < 1.0 {
        return Ok(());
    }
    let x_scale = LinearScale::new(meta.eff_x, 0.0, w);
    let y_scale = LinearScale::new(meta.y_domain, h, 0.0);
    let inv_cell_w = HIT_GRID_DIM as f32 / w;
    let inv_cell_h = HIT_GRID_DIM as f32 / h;
    let (bubble_min, bubble_max) = bubble_range;

    for (s_idx, series) in series_list.iter().enumerate() {
        if is_hidden(meta.hidden_mask, s_idx) {
            continue;
        }
        let pts = series.data.read(cx)?;
        for (p_idx, pt) in pts.iter().enumerate() {
            if !pt.is_finite() || pt.x < meta.eff_x.min || pt.x > meta.eff_x.max {
                continue;
            }
            let r = marker_radius_px(pt, series, meta.size_range, bubble_min, bubble_max);
            let px_x = x_scale.value_to_px(pt.x);
            let px_y = y_scale.value_to_px(pt.y);
            let threshold = (r + 10.0).max(16.0);
            cache.max_threshold = cache.max_threshold.max(threshold);

            let gx =
                ((px_x * inv_cell_w).floor() as isize).clamp(0, HIT_GRID_DIM as isize - 1) as usize;
            let gy =
                ((px_y * inv_cell_h).floor() as isize).clamp(0, HIT_GRID_DIM as isize - 1) as usize;
            cache.buckets[gy * HIT_GRID_DIM + gx].push(ScatterHitCell {
                s_idx,
                p_idx,
                x_px: px_x,
                y_px: px_y,
                threshold,
            });
        }
    }
    Ok(())
}

fn find_nearest_in_hit_grid(
    cache: &ScatterGeometryCache,
    cursor: Origin,
) -> Option<(usize, usize)> {
    let w = cache.grid_w;
    let h = cache.grid_h;
    if w < 1.0 || h < 1.0 {
        return None;
    }
    let cell_w = w / HIT_GRID_DIM as f32;
    let cell_h = h / HIT_GRID_DIM as f32;
    let gx = ((cursor.x.get() / cell_w).floor() as isize).clamp(0, HIT_GRID_DIM as isize - 1);
    let gy = ((cursor.y.get() / cell_h).floor() as isize).clamp(0, HIT_GRID_DIM as isize - 1);
    let rx = ((cache.max_threshold / cell_w).ceil() as isize).clamp(1, HIT_GRID_DIM as isize);
    let ry = ((cache.max_threshold / cell_h).ceil() as isize).clamp(1, HIT_GRID_DIM as isize);

    let x0 = (gx - rx).max(0) as usize;
    let x1 = (gx + rx).min(HIT_GRID_DIM as isize - 1) as usize;
    let y0 = (gy - ry).max(0) as usize;
    let y1 = (gy + ry).min(HIT_GRID_DIM as isize - 1) as usize;

    let mut best: Option<((usize, usize), f32)> = None;
    for cy in y0..=y1 {
        let row = cy * HIT_GRID_DIM;
        for cx_i in x0..=x1 {
            for cand in &cache.buckets[row + cx_i] {
                let dx = cand.x_px - cursor.x.get();
                let dy = cand.y_px - cursor.y.get();
                let dist = dx.hypot(dy);
                if dist <= cand.threshold && best.is_none_or(|(_, d)| dist < d) {
                    best = Some(((cand.s_idx, cand.p_idx), dist));
                }
            }
        }
    }
    best.map(|(id, _)| id)
}

fn find_nearest_scatter_point(
    geom_cache: &Rc<RefCell<ScatterGeometryCache>>,
    meta: &ScatterMeta,
    series_list: &[ScatterSeries],
    bubble_range: (f32, f32),
    cursor: Origin,
    bounds: Size,
    cx: &impl ChartReadContext,
) -> Result<Option<(usize, usize)>> {
    if !meta.has_data || bounds.width.get() < 1.0 || bounds.height.get() < 1.0 {
        return Ok(None);
    }
    let mut cache = geom_cache.borrow_mut();
    ensure_scatter_hit_grid(&mut cache, meta, series_list, bubble_range, bounds, cx)?;
    Ok(find_nearest_in_hit_grid(&cache, cursor))
}

fn step_scatter_point(
    series_list: &[ScatterSeries],
    meta: &ScatterMeta,
    hidden_mask: u64,
    current: Option<(usize, usize)>,
    delta: isize,
    cx: &impl ChartReadContext,
) -> Result<Option<(usize, usize)>> {
    let mut ordered: Vec<(usize, usize, f64, f64)> = Vec::new();
    for (s_idx, ser) in series_list.iter().enumerate() {
        if is_hidden(hidden_mask, s_idx) {
            continue;
        }
        let pts = ser.data.read(cx)?;
        for (p_idx, pt) in pts.iter().enumerate() {
            if pt.is_finite() && pt.x >= meta.eff_x.min && pt.x <= meta.eff_x.max {
                ordered.push((s_idx, p_idx, pt.x, pt.y));
            }
        }
    }
    if ordered.is_empty() {
        return Ok(None);
    }
    ordered.sort_by(|a, b| {
        a.2.total_cmp(&b.2)
            .then_with(|| a.3.total_cmp(&b.3))
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.1.cmp(&b.1))
    });
    let Some((cur_s, cur_p)) = current else {
        let pick = if delta >= 0 {
            ordered[0]
        } else {
            ordered[ordered.len() - 1]
        };
        return Ok(Some((pick.0, pick.1)));
    };
    let pos = ordered
        .iter()
        .position(|&(s, p, _, _)| s == cur_s && p == cur_p)
        .unwrap_or(0);
    let next = (pos as isize + delta).clamp(0, ordered.len() as isize - 1) as usize;
    Ok(Some((ordered[next].0, ordered[next].1)))
}

fn build_scatter_hit(
    meta: &ScatterMeta,
    series_list: &[ScatterSeries],
    style: &ChartStyle,
    x_axis: &ChartAxisConfig,
    y_axis: &ChartAxisConfig,
    target: (usize, usize),
    bounds_and_cx: (Size, &impl ChartReadContext),
) -> Result<Option<ChartHit>> {
    let (s_idx, p_idx) = target;
    let (bounds, cx) = bounds_and_cx;
    let Some(series) = series_list.get(s_idx) else {
        return Ok(None);
    };
    let pts = series.data.read(cx)?;
    let Some(pt) = pts.get(p_idx) else {
        return Ok(None);
    };
    if !pt.is_finite() {
        return Ok(None);
    }
    let w = bounds.width.get().max(1.0);
    let h = bounds.height.get().max(1.0);
    let x_scale = LinearScale::new(meta.eff_x, 0.0, w);
    let y_scale = LinearScale::new(meta.y_domain, h, 0.0);
    let x_px = x_scale.value_to_px(pt.x).clamp(0.0, w);
    let y_px = y_scale.value_to_px(pt.y).clamp(0.0, h);

    let x_step = meta.eff_x.span() * 0.05;
    let y_step = meta.y_domain.span() * 0.05;
    let x_label = pt
        .label
        .clone()
        .unwrap_or_else(|| format_axis_val(x_axis, pt.x, x_step));
    let y_text = format_axis_val(y_axis, pt.y, y_step);
    let formatted_value = match pt.size {
        Some(sz) if sz.is_finite() => {
            let sz_text = format_tick_value(sz, sz.abs().max(1.0) * 0.05);
            SharedString::from(format!("{y_text} (size {sz_text})"))
        }
        _ => y_text,
    };
    let color = series.color.unwrap_or_else(|| style.series_color(s_idx));

    Ok(Some(ChartHit {
        x: pt.x,
        x_label,
        x_fraction: (x_px / w).clamp(0.0, 1.0),
        y_fraction: (y_px / h).clamp(0.0, 1.0),
        x_px,
        y_px,
        entries: vec![ChartHitEntry {
            series_index: s_idx,
            name: series.name.clone(),
            color,
            value: pt.y,
            formatted_value,
            y_px,
        }],
    }))
}

fn render_scatter_chart(cfg: ScatterChartConfig, cx: &mut Context<'_>) -> AnyElement {
    let runtime = resolve_widget_theme(cx, cfg.theme);
    let variant = cfg.variant;
    let style_hook = cfg.style_hook;
    let style_sig = cx
        .derived(move |r| {
            let spec = ChartSpec {
                variant: variant.as_deref(),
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
        .expect("scatter chart style");

    let viewport = cfg.viewport.unwrap_or_else(|| ChartViewportState::new(cx));
    let hidden_mask = cx.signal(0_u64);
    let inspected_pt: Signal<Option<(usize, usize)>> = cx.signal(None);
    let plot_size_sig = cx.signal(Size {
        width: px(320.0),
        height: px(180.0),
    });
    let focus = solor::FocusHandle::new();
    let focus_visible = cx.signal(false);

    let meta_cache: Rc<RefCell<Option<ScatterMeta>>> = Rc::new(RefCell::new(None));
    let geom_cache = Rc::new(RefCell::new(ScatterGeometryCache::default()));

    let active_ring = cx
        .derived(move |r| {
            let style = r.read(style_sig)?;
            let vis = *r.read(focus_visible)?;
            let mut ring = style.focus_ring;
            if !vis {
                ring.width = px(0.0);
            }
            Ok(ring)
        })
        .expect("scatter focus ring");

    let series_rc = Rc::new(cfg.series);
    let x_axis_rc = Rc::new(cfg.x_axis);
    let y_axis_rc = Rc::new(cfg.y_axis);
    let refs_rc = Rc::new(cfg.reference_lines);
    let grid = cfg.grid;
    let bubble_min = cfg.bubble_min_radius.get();
    let bubble_max = cfg.bubble_max_radius.get();
    let max_render_points = cfg.max_render_points;
    let tooltip_enabled = cfg.tooltip;
    let zoomable = cfg.zoomable;
    let pannable = cfg.pannable;

    let series_meta: Vec<(SharedString, Rgba)> = {
        let s = cx.read(style_sig).expect("initial scatter style");
        series_rc
            .iter()
            .enumerate()
            .map(|(i, ser)| {
                (
                    ser.name.clone(),
                    ser.color.unwrap_or_else(|| s.series_color(i)),
                )
            })
            .collect()
    };
    let legend_items: Vec<LegendItemSpec> = series_meta
        .iter()
        .enumerate()
        .map(|(i, (name, color))| LegendItemSpec {
            index: i,
            name: name.clone(),
            color: *color,
            is_bar: true,
        })
        .collect();

    let y_ticks_sig: Signal<Vec<AxisTickLabel>> = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let meta_c = Rc::clone(&meta_cache);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let meta = resolve_scatter_meta(&series, r, mask, &x_ax, &y_ax, (&viewport, &meta_c))?;
            if !meta.has_data || !y_ax.visible {
                return Ok(Vec::new());
            }
            let ticks = nice_ticks(meta.y_domain.min, meta.y_domain.max, y_ax.tick_count);
            let step = if ticks.len() >= 2 {
                ticks[1] - ticks[0]
            } else {
                1.0
            };
            let span = meta.y_domain.span().max(f64::EPSILON);
            Ok(ticks
                .into_iter()
                .enumerate()
                .filter_map(|(i, v)| {
                    let frac = ((v - meta.y_domain.min) / span) as f32;
                    (-0.02..=1.02)
                        .contains(&frac)
                        .then(|| AxisTickLabel::new(i, format_axis_val(&y_ax, v, step), frac))
                })
                .collect())
        })
        .expect("scatter y ticks")
    };

    let x_ticks_sig: Signal<Vec<AxisTickLabel>> = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let meta_c = Rc::clone(&meta_cache);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let meta = resolve_scatter_meta(&series, r, mask, &x_ax, &y_ax, (&viewport, &meta_c))?;
            if !meta.has_data || !x_ax.visible {
                return Ok(Vec::new());
            }
            let ticks = nice_ticks(meta.eff_x.min, meta.eff_x.max, x_ax.tick_count);
            let step = if ticks.len() >= 2 {
                ticks[1] - ticks[0]
            } else {
                1.0
            };
            let span = meta.eff_x.span().max(f64::EPSILON);
            Ok(ticks
                .into_iter()
                .enumerate()
                .filter_map(|(i, v)| {
                    let frac = ((v - meta.eff_x.min) / span) as f32;
                    (-0.02..=1.02)
                        .contains(&frac)
                        .then(|| AxisTickLabel::new(i, format_axis_val(&x_ax, v, step), frac))
                })
                .collect())
        })
        .expect("scatter x ticks")
    };

    let empty_visible_sig = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let meta_c = Rc::clone(&meta_cache);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let meta = resolve_scatter_meta(&series, r, mask, &x_ax, &y_ax, (&viewport, &meta_c))?;
            Ok(!meta.has_data)
        })
        .expect("scatter empty visibility")
    };

    let hit_sig: Signal<Option<ChartHit>> = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let meta_c = Rc::clone(&meta_cache);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let Some(target) = *r.read(inspected_pt)? else {
                return Ok(None);
            };
            let mask = *r.read(hidden_mask)?;
            if is_hidden(mask, target.0) {
                return Ok(None);
            }
            let size = *r.read(plot_size_sig)?;
            let style = r.read(style_sig)?;
            let meta = resolve_scatter_meta(&series, r, mask, &x_ax, &y_ax, (&viewport, &meta_c))?;
            if !meta.has_data {
                return Ok(None);
            }
            build_scatter_hit(&meta, &series, style, &x_ax, &y_ax, target, (size, r))
        })
        .expect("scatter hit")
    };

    let tooltip_model_sig = cx
        .derived(move |r| {
            if !tooltip_enabled {
                return Ok(TooltipRenderModel::default());
            }
            let hit = r.read(hit_sig)?;
            let bounds = *r.read(plot_size_sig)?;
            Ok(compute_tooltip_model(hit.as_ref(), bounds))
        })
        .expect("scatter tooltip");

    let last_recorded_bounds = Rc::new(RefCell::new(Size {
        width: px(320.0),
        height: px(180.0),
    }));

    // Base canvas NEVER reads `inspected_pt` so hover relies on Solor's retained paint cache.
    let base_canvas = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let refs = Rc::clone(&refs_rc);
        let meta_c = Rc::clone(&meta_cache);
        let geom_c = Rc::clone(&geom_cache);
        let viewport = viewport.clone();
        let bounds_ref = Rc::clone(&last_recorded_bounds);
        div().w_full().h_full().paint(move |paint_cx| {
            let bounds = paint_cx.size;
            *bounds_ref.borrow_mut() = bounds;
            let w = bounds.width.get();
            let h = bounds.height.get();
            if w < 1.0 || h < 1.0 {
                return Ok(());
            }
            let style = {
                let style = paint_cx.read(style_sig)?.clone();
                let mask = *paint_cx.read(hidden_mask)?;
                let meta = resolve_scatter_meta(
                    &series,
                    paint_cx,
                    mask,
                    &x_ax,
                    &y_ax,
                    (&viewport, &meta_c),
                )?;
                let series_colors: Vec<Rgba> = (0..series.len())
                    .map(|i| series[i].color.unwrap_or_else(|| style.series_color(i)))
                    .collect();
                let gkey = ScatterGeomKey {
                    stamps: meta.stamps.to_vec(),
                    x_min_bits: meta.eff_x.min.to_bits(),
                    x_max_bits: meta.eff_x.max.to_bits(),
                    y_min_bits: meta.y_domain.min.to_bits(),
                    y_max_bits: meta.y_domain.max.to_bits(),
                    width_bits: w.to_bits(),
                    height_bits: h.to_bits(),
                    hidden_mask: mask,
                    series_colors,
                };
                let mut gc = geom_c.borrow_mut();
                if gc.key.as_ref() != Some(&gkey) {
                    rebuild_scatter_geometry(
                        &mut gc,
                        gkey,
                        &meta,
                        &series,
                        &style,
                        ScatterBuildCfg {
                            bubble_min,
                            bubble_max,
                            max_render_points,
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            grid,
                        },
                        paint_cx,
                    )?;
                }
                ensure_scatter_hit_grid(
                    &mut gc,
                    &meta,
                    &series,
                    (bubble_min, bubble_max),
                    bounds,
                    paint_cx,
                )?;
                style
            };

            let gc = geom_c.borrow();
            paint_cx.fill_rect(Origin::default(), bounds, style.plot_bg.clone())?;
            paint_grid_and_axes(
                paint_cx,
                &style,
                grid,
                &gc.x_tick_px,
                &gc.y_tick_px,
                x_ax.visible,
                y_ax.visible,
            )?;

            if gc.has_data {
                paint_reference_lines(paint_cx, &style, &refs, Some(gc.x_scale), gc.y_scale)?;
                for batch in &gc.batches {
                    paint_cx.fill_contours(
                        batch.contours.iter().cloned(),
                        batch.fill_color,
                        FillRule::NonZero,
                    )?;
                    if batch.stroke_width.get() > 0.1 {
                        paint_cx.stroke_contours(
                            batch.contours.iter().cloned(),
                            Stroke::new(batch.stroke_width).with_cap(LineCap::Round),
                            batch.stroke_color,
                        )?;
                    }
                }
            }
            Ok(())
        })
    };

    let hover_overlay = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let meta_c = Rc::clone(&meta_cache);
        let viewport = viewport.clone();
        div()
            .absolute()
            .inset(px(0.0))
            .pointer_events(PointerEvents::None)
            .paint(move |paint_cx| {
                let Some((s_idx, p_idx)) = *paint_cx.read(inspected_pt)? else {
                    return Ok(());
                };
                let bounds = paint_cx.size;
                let w = bounds.width.get();
                let h = bounds.height.get();
                if w < 1.0 || h < 1.0 {
                    return Ok(());
                }
                let style = paint_cx.read(style_sig)?.clone();
                let mask = *paint_cx.read(hidden_mask)?;
                if is_hidden(mask, s_idx) {
                    return Ok(());
                }
                let meta = resolve_scatter_meta(
                    &series,
                    paint_cx,
                    mask,
                    &x_ax,
                    &y_ax,
                    (&viewport, &meta_c),
                )?;
                if !meta.has_data {
                    return Ok(());
                }
                let active_draw = {
                    let Some(ser) = series.get(s_idx) else {
                        return Ok(());
                    };
                    let pts = ser.data.read(paint_cx)?;
                    let Some(pt) = pts.get(p_idx).filter(|p| p.is_finite()) else {
                        return Ok(());
                    };
                    let x_scale = LinearScale::new(meta.eff_x, 0.0, w);
                    let y_scale = LinearScale::new(meta.y_domain, h, 0.0);
                    let r = marker_radius_px(pt, ser, meta.size_range, bubble_min, bubble_max);
                    let color = ser.color.unwrap_or_else(|| style.series_color(s_idx));
                    let center = Origin {
                        x: px(x_scale.value_to_px(pt.x).clamp(0.0, w)),
                        y: px(y_scale.value_to_px(pt.y).clamp(0.0, h)),
                    };
                    (center, r, ser.shape, color, ser.stroke_width)
                };
                let (center, r, shape, color, stroke_width) = active_draw;
                draw_rule_line(
                    paint_cx,
                    Origin {
                        x: center.x,
                        y: px(0.0),
                    },
                    Origin {
                        x: center.x,
                        y: px(h),
                    },
                    style.crosshair_color,
                    px(1.0),
                    style.crosshair_dash,
                )?;
                draw_rule_line(
                    paint_cx,
                    Origin {
                        x: px(0.0),
                        y: center.y,
                    },
                    Origin {
                        x: px(w),
                        y: center.y,
                    },
                    style.crosshair_color,
                    px(1.0),
                    style.crosshair_dash,
                )?;
                paint_cx.fill_circle(center, px(r + 3.0), style.dot_stroke_color)?;
                paint_marker(paint_cx, center, r + 1.5, shape, color, color, stroke_width)
            })
    };

    let empty_overlay = div()
        .absolute()
        .inset(px(0.0))
        .pointer_events(PointerEvents::None)
        .visible_when(empty_visible_sig)
        .items_center()
        .justify_center()
        .child(
            text(cfg.empty_label)
                .text_size(px(13.0))
                .text_color(Property::from_signal(style_sig, |s| s.tick_color)),
        );

    type ScatterHoverEmitter =
        Rc<dyn Fn(&mut Context<'_>, Option<(usize, usize)>, Size) -> Result<()>>;

    let on_hover = cfg.on_hover;
    let last_emitted_pt: Rc<RefCell<Option<(usize, usize)>>> = Rc::new(RefCell::new(None));
    let emit_hover: ScatterHoverEmitter = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let meta_c = Rc::clone(&meta_cache);
        let last_emitted = Rc::clone(&last_emitted_pt);
        let on_hover = on_hover.clone();
        let viewport = viewport.clone();
        Rc::new(
            move |cx: &mut Context<'_>,
                  next_pt: Option<(usize, usize)>,
                  bounds: Size|
                  -> Result<()> {
                if *cx.read(plot_size_sig)? != bounds {
                    cx.set(plot_size_sig, bounds)?;
                }
                if *cx.read(inspected_pt)? == next_pt {
                    return Ok(());
                }
                cx.set(inspected_pt, next_pt)?;
                if let Some(cb) = &on_hover
                    && *last_emitted.borrow() != next_pt
                {
                    *last_emitted.borrow_mut() = next_pt;
                    let hit = if let Some(target) = next_pt {
                        let mask = *cx.read(hidden_mask)?;
                        let style = cx.read(style_sig)?;
                        let meta = resolve_scatter_meta(
                            &series,
                            cx,
                            mask,
                            &x_ax,
                            &y_ax,
                            (&viewport, &meta_c),
                        )?;
                        build_scatter_hit(
                            &meta,
                            &series,
                            style,
                            &x_ax,
                            &y_ax,
                            target,
                            (bounds, cx),
                        )?
                    } else {
                        None
                    };
                    cb(hit.as_ref(), cx)?;
                }
                Ok(())
            },
        )
    };

    let cursor_sig = {
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let _ = r.read(viewport.signal())?;
            Ok(if viewport.is_dragging() && pannable {
                Cursor::Grabbing
            } else {
                Cursor::Crosshair
            })
        })
        .expect("scatter cursor")
    };

    let mut plot_area = div()
        .relative()
        .overflow_hidden()
        .tab_stop(true)
        .track_focus(focus)
        .on_focus_visible(move |v, cx| cx.set(focus_visible, v))
        .cursor(Property::from_signal(cursor_sig, |&c| c))
        .child(base_canvas)
        .child(hover_overlay)
        .child(empty_overlay);

    if tooltip_enabled {
        plot_area = plot_area.child(build_tooltip_card(
            cx,
            &series_meta,
            tooltip_model_sig,
            style_sig,
        ));
    }
    plot_area = bind_focus_outline(plot_area, active_ring);

    plot_area = plot_area
        .on_hover_position({
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let meta_c = Rc::clone(&meta_cache);
            let geom_c = Rc::clone(&geom_cache);
            let emit = Rc::clone(&emit_hover);
            let viewport = viewport.clone();
            move |hover, cx| {
                if viewport.is_dragging() {
                    return Ok(());
                }
                let Some(hover) = hover else {
                    return emit(cx, None, *cx.read(plot_size_sig)?);
                };
                let bounds = hover.size;
                let picked = {
                    let mask = *cx.read(hidden_mask)?;
                    let meta = resolve_scatter_meta(
                        &series,
                        cx,
                        mask,
                        &x_ax,
                        &y_ax,
                        (&viewport, &meta_c),
                    )?;
                    find_nearest_scatter_point(
                        &geom_c,
                        &meta,
                        &series,
                        (bubble_min, bubble_max),
                        hover.position,
                        bounds,
                        cx,
                    )?
                };
                emit(cx, picked, bounds)
            }
        })
        .on_pointer_down({
            let emit = Rc::clone(&emit_hover);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let meta_c = Rc::clone(&meta_cache);
            let geom_c = Rc::clone(&geom_cache);
            let viewport = viewport.clone();
            move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                cx.focus(focus)?;
                let bounds = event.bounds().size;
                let pos = event.local_position();
                if zoomable && viewport.record_click_is_double(Instant::now(), pos) {
                    viewport.reset(cx)?;
                    return emit(cx, None, bounds);
                }
                let (has_data, zoomed, picked) = {
                    let mask = *cx.read(hidden_mask)?;
                    let meta = resolve_scatter_meta(
                        &series,
                        cx,
                        mask,
                        &x_ax,
                        &y_ax,
                        (&viewport, &meta_c),
                    )?;
                    let zoomed = viewport.zoom_level(cx, meta.full_x)? > 1.001;
                    let picked = if meta.has_data && !(pannable && zoomed) {
                        find_nearest_scatter_point(
                            &geom_c,
                            &meta,
                            &series,
                            (bubble_min, bubble_max),
                            pos,
                            bounds,
                            cx,
                        )?
                    } else {
                        None
                    };
                    (meta.has_data, zoomed, picked)
                };
                if pannable && zoomed {
                    viewport.begin_drag(event.pointer_id(), pos.x.get());
                    cx.capture_pointer();
                    return Ok(());
                }
                if has_data {
                    viewport.begin_drag(event.pointer_id(), pos.x.get());
                    cx.capture_pointer();
                    emit(cx, picked, bounds)?;
                }
                Ok(())
            }
        })
        .on_pointer_move({
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let meta_c = Rc::clone(&meta_cache);
            let geom_c = Rc::clone(&geom_cache);
            let emit = Rc::clone(&emit_hover);
            let viewport = viewport.clone();
            move |event, cx| {
                let pos = event.local_position();
                let Some(dx) = viewport.move_drag_dx(event.pointer_id(), pos.x.get()) else {
                    return Ok(());
                };
                let bounds = event.bounds().size;
                let w = bounds.width.get();
                if w < 1.0 {
                    return Ok(());
                }
                let (has_data, zoomed, full_x, picked) = {
                    let mask = *cx.read(hidden_mask)?;
                    let meta = resolve_scatter_meta(
                        &series,
                        cx,
                        mask,
                        &x_ax,
                        &y_ax,
                        (&viewport, &meta_c),
                    )?;
                    let zoomed = viewport.zoom_level(cx, meta.full_x)? > 1.001;
                    let picked = if meta.has_data && !(pannable && zoomed) {
                        find_nearest_scatter_point(
                            &geom_c,
                            &meta,
                            &series,
                            (bubble_min, bubble_max),
                            pos,
                            bounds,
                            cx,
                        )?
                    } else {
                        None
                    };
                    (meta.has_data, zoomed, meta.full_x, picked)
                };
                if !has_data {
                    return Ok(());
                }
                if pannable && zoomed {
                    viewport.pan_by_fraction(cx, f64::from(-dx / w), full_x)?;
                } else {
                    emit(cx, picked, bounds)?;
                }
                Ok(())
            }
        })
        .on_pointer_up({
            let viewport = viewport.clone();
            move |event, _cx| {
                viewport.end_drag(event.pointer_id());
                Ok(())
            }
        })
        .on_pointer_cancel({
            let viewport = viewport.clone();
            move |_, _cx| {
                viewport.cancel_drag();
                Ok(())
            }
        })
        .on_blur({
            let emit = Rc::clone(&emit_hover);
            let viewport = viewport.clone();
            move |cx| {
                viewport.cancel_drag();
                emit(cx, None, *cx.read(plot_size_sig)?)
            }
        })
        .on_scroll({
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let meta_c = Rc::clone(&meta_cache);
            let viewport = viewport.clone();
            move |event, cx| {
                if !zoomable {
                    return cx.propagate_remaining(event.delta);
                }
                let dy = event.delta.y.get();
                if !dy.is_finite() || dy.abs() <= f32::EPSILON {
                    return Ok(());
                }
                let full_x = {
                    let mask = *cx.read(hidden_mask)?;
                    let meta = resolve_scatter_meta(
                        &series,
                        cx,
                        mask,
                        &x_ax,
                        &y_ax,
                        (&viewport, &meta_c),
                    )?;
                    if !meta.has_data {
                        return Ok(());
                    }
                    meta.full_x
                };
                let bounds = event.pointer.bounds().size;
                if *cx.read(plot_size_sig)? != bounds {
                    cx.set(plot_size_sig, bounds)?;
                }
                let w = bounds.width.get().max(1.0);
                let anchor = (event.pointer.local_position().x.get() / w).clamp(0.0, 1.0);
                let factor = f64::from(-dy * 0.0045).clamp(-1.8, 1.8).exp();
                viewport.zoom_at(cx, factor, f64::from(anchor), full_x)?;
                Ok(())
            }
        })
        .on_key_down({
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let emit = emit_hover;
            let bounds_ref = last_recorded_bounds;
            move |event, cx| {
                if event.state != KeyState::Down {
                    return Ok(());
                }
                let bounds = *bounds_ref.borrow();
                let step = if event.modifiers.shift { 5 } else { 1 };
                enum KeyOp {
                    None,
                    Inspect(Option<(usize, usize)>),
                    Zoom(f64),
                    Reset,
                }
                let op = {
                    let mask = *cx.read(hidden_mask)?;
                    let cur = *cx.read(inspected_pt)?;
                    let meta = resolve_scatter_meta(
                        &series,
                        cx,
                        mask,
                        &x_ax,
                        &y_ax,
                        (&viewport, &meta_cache),
                    )?;
                    if !meta.has_data {
                        KeyOp::None
                    } else {
                        match &event.key {
                            Key::Named(NamedKey::ArrowLeft) => KeyOp::Inspect(step_scatter_point(
                                &series, &meta, mask, cur, -step, cx,
                            )?),
                            Key::Named(NamedKey::ArrowRight) => KeyOp::Inspect(step_scatter_point(
                                &series, &meta, mask, cur, step, cx,
                            )?),
                            Key::Named(NamedKey::Home) => KeyOp::Inspect(step_scatter_point(
                                &series, &meta, mask, None, 1, cx,
                            )?),
                            Key::Named(NamedKey::End) => KeyOp::Inspect(step_scatter_point(
                                &series, &meta, mask, None, -1, cx,
                            )?),
                            Key::Named(NamedKey::Escape) => KeyOp::Inspect(None),
                            Key::Character('+' | '=') if zoomable => KeyOp::Zoom(1.35),
                            Key::Character('-' | '_') if zoomable => KeyOp::Zoom(1.0 / 1.35),
                            Key::Character('0') if zoomable => KeyOp::Reset,
                            _ => KeyOp::None,
                        }
                    }
                };
                match op {
                    KeyOp::None => {}
                    KeyOp::Inspect(next) => {
                        emit(cx, next, bounds)?;
                        cx.prevent_default();
                    }
                    KeyOp::Zoom(factor) => {
                        let full_x = {
                            let mask = *cx.read(hidden_mask)?;
                            resolve_scatter_meta(
                                &series,
                                cx,
                                mask,
                                &x_ax,
                                &y_ax,
                                (&viewport, &meta_cache),
                            )?
                            .full_x
                        };
                        viewport.zoom_at(cx, factor, 0.5, full_x)?;
                        cx.prevent_default();
                    }
                    KeyOp::Reset => {
                        viewport.reset(cx)?;
                        cx.prevent_default();
                    }
                }
                Ok(())
            }
        });

    let legend_bar = if cfg.legend == ChartLegendPosition::None || legend_items.is_empty() {
        None
    } else {
        Some(build_legend_bar(legend_items, hidden_mask, style_sig))
    };
    let y_strip = y_axis_rc
        .visible
        .then(|| build_y_axis_strip(y_ticks_sig, style_sig));
    let x_strip = x_axis_rc
        .visible
        .then(|| build_x_axis_strip(x_ticks_sig, style_sig, y_axis_rc.visible));

    assemble_chart_shell(
        cfg.height,
        style_sig,
        legend_bar,
        cfg.legend,
        y_strip,
        plot_area,
        x_strip,
        cfg.accessible_label,
        cfg.user_style,
        cfg.decorator,
        cx,
    )
}
