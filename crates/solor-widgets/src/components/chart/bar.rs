//! Interactive [`BarChart`] supporting vertical/horizontal orientation, grouped/stacked layout,
//! positive and negative values, rounded bar caps, category hover highlight, and zoom/pan.
use std::{cell::RefCell, ops::Range, rc::Rc};

use anyhow::Result;
use solor::{
    AnyElement, Context, Div, Fill, FillRule, Instant, IntoElement, Length, Pixels, ReadContext,
    Render, Rgba, SharedString, Signal, StrokeDash, StyleRefinement, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    layout::{Origin, Size},
    px,
    style::{Background, Corners, Cursor, PointerEvents, Property},
};

use super::{
    data::{
        BarCategories, BarSeries, ChartReadContext, ChartReferenceLine, ChartYAxis, ReferenceAxis,
    },
    frame::{
        AxisFormatter, AxisTickLabel, ChartAxisConfig, ChartDecorator, ChartGridConfig, ChartHit,
        ChartHitEntry, ChartHoverCallback, ChartLayerPainter, ChartLegendItem, ChartLegendPosition,
        ChartLegendRenderer, ChartPaintArea, ChartSelectCallback, ChartSeriesVisibility,
        ChartStyleHook, ChartTooltipRenderer, PlotLabelAnchor, PlotLabelItem, TooltipRenderModel,
        assemble_chart_shell, bind_focus_outline, build_empty_overlay, build_legend_element,
        build_plot_labels_overlay, build_right_y_axis_strip, build_tooltip_overlay,
        build_x_axis_strip, build_y_axis_strip, compute_tooltip_model, draw_rule_line,
        paint_grid_and_axes, paint_right_y_baseline,
    },
    scale::{
        AxisScaleKind, BandScale, NumericDomain, NumericScale, axis_ticks, format_tick_value,
        pad_axis_domain,
    },
    viewport::ChartViewportState,
};
use crate::appearance::{
    ChartSpec, ChartStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, resolve_widget_theme,
};

/// Axis orientation for [`BarChart`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarOrientation {
    /// Categories run horizontally along X and bars grow vertically along Y.
    #[default]
    Vertical,
    /// Categories run vertically along Y and bars grow horizontally along X.
    Horizontal,
}

/// Multi-series arrangement inside each category band of [`BarChart`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarLayout {
    /// Places series side-by-side inside each category band.
    #[default]
    Grouped,
    /// Accumulates positive and negative series values along the category axis.
    Stacked,
}

/// Interactive categorical bar chart supporting grouped, stacked, horizontal, and zoomable views.
pub struct BarChart {
    categories: BarCategories,
    series: Vec<BarSeries>,
    orientation: BarOrientation,
    layout: BarLayout,
    bar_radius: Pixels,
    show_data_labels: bool,
    data_label_formatter: Option<AxisFormatter>,
    x_axis: ChartAxisConfig,
    y_axis: ChartAxisConfig,
    secondary_y_axis: Option<ChartAxisConfig>,
    grid: ChartGridConfig,
    legend: ChartLegendPosition,
    tooltip: bool,
    reference_lines: Vec<ChartReferenceLine>,
    viewport: Option<ChartViewportState>,
    visibility: Option<ChartSeriesVisibility>,
    zoomable: bool,
    pannable: bool,
    height: Length,
    empty_label: SharedString,
    empty_content: Option<AnyElement>,
    accessible_label: SharedString,
    on_hover: Option<ChartHoverCallback>,
    on_select: Option<ChartSelectCallback>,
    underlay: Option<ChartLayerPainter>,
    overlay: Option<ChartLayerPainter>,
    tooltip_renderer: Option<ChartTooltipRenderer>,
    legend_renderer: Option<ChartLegendRenderer>,
    variant: Option<String>,
    theme: Option<crate::appearance::WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ChartStyleHook>,
    decorator: Option<ChartDecorator>,
}

impl BarChart {
    /// Creates a [`BarChart`] over `categories` with the supplied bar `series`.
    pub fn new(
        categories: impl Into<BarCategories>,
        series: impl IntoIterator<Item = BarSeries>,
    ) -> Self {
        Self {
            categories: categories.into(),
            series: series.into_iter().collect(),
            orientation: BarOrientation::Vertical,
            layout: BarLayout::Grouped,
            bar_radius: px(4.0),
            show_data_labels: false,
            data_label_formatter: None,
            x_axis: ChartAxisConfig::default(),
            y_axis: ChartAxisConfig::default().include_zero(true),
            secondary_y_axis: None,
            grid: ChartGridConfig::default(),
            legend: ChartLegendPosition::Top,
            tooltip: true,
            reference_lines: Vec::new(),
            viewport: None,
            visibility: None,
            zoomable: false,
            pannable: false,
            height: Length::from(px(240.0)),
            empty_label: SharedString::from_static("No chart data"),
            empty_content: None,
            accessible_label: SharedString::from_static("Bar chart"),
            on_hover: None,
            on_select: None,
            underlay: None,
            overlay: None,
            tooltip_renderer: None,
            legend_renderer: None,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Appends one additional [`BarSeries`].
    pub fn series(mut self, series: BarSeries) -> Self {
        self.series.push(series);
        self
    }

    /// Sets vertical column bars or horizontal bar rows.
    pub fn orientation(mut self, orientation: BarOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets grouped side-by-side bars or stacked cumulative bars.
    pub fn layout(mut self, layout: BarLayout) -> Self {
        self.layout = layout;
        self
    }

    /// Sets the corner radius applied to bar outer ends (default `4px`).
    pub fn bar_radius(mut self, radius: Pixels) -> Self {
        self.bar_radius = px(radius.get().max(0.0));
        self
    }

    /// Shows numeric value labels beside visible bars when bar count is compact (`<= 48` bars).
    pub fn show_data_labels(mut self, show: bool) -> Self {
        self.show_data_labels = show;
        self
    }

    /// Sets a custom formatter for bar data labels and enables [`Self::show_data_labels`].
    pub fn data_label_formatter(mut self, f: impl Fn(f64) -> SharedString + 'static) -> Self {
        self.data_label_formatter = Some(Rc::new(f));
        self.show_data_labels = true;
        self
    }

    /// Configures X axis options (categories in vertical mode, numeric values in horizontal mode).
    pub fn x_axis(mut self, axis: ChartAxisConfig) -> Self {
        self.x_axis = axis;
        self
    }

    /// Configures Y axis options (numeric values in vertical mode, categories in horizontal mode).
    pub fn y_axis(mut self, axis: ChartAxisConfig) -> Self {
        self.y_axis = axis;
        self
    }

    /// Configures an optional secondary (right) Y axis for vertical bars assigned to [`ChartYAxis::Secondary`].
    pub fn secondary_y_axis(mut self, axis: ChartAxisConfig) -> Self {
        self.secondary_y_axis = Some(axis);
        self
    }

    /// Configures interior gridlines.
    pub fn grid(mut self, grid: ChartGridConfig) -> Self {
        self.grid = grid;
        self
    }

    /// Sets interactive legend placement (`Top`, `Bottom`, `None`).
    pub fn legend(mut self, legend: ChartLegendPosition) -> Self {
        self.legend = legend;
        self
    }

    /// Enables or disables the floating hover tooltip card.
    pub fn tooltip(mut self, enabled: bool) -> Self {
        self.tooltip = enabled;
        self
    }

    /// Adds a numeric or category-index [`ChartReferenceLine`].
    pub fn reference_line(mut self, line: ChartReferenceLine) -> Self {
        self.reference_lines.push(line);
        self
    }

    /// Connects an external [`ChartViewportState`] for category window zooming and panning.
    pub fn viewport(mut self, state: ChartViewportState) -> Self {
        self.viewport = Some(state);
        self
    }

    /// Enables scroll-wheel zooming across large category sets.
    pub fn zoomable(mut self, enabled: bool) -> Self {
        self.zoomable = enabled;
        self
    }

    /// Enables pointer drag panning when zoomed in.
    pub fn pannable(mut self, enabled: bool) -> Self {
        self.pannable = enabled;
        self
    }

    /// Sets the outer chart height (default `240px`).
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    /// Connects an external [`ChartSeriesVisibility`] state to synchronize or control hidden series.
    pub fn visibility(mut self, visibility: impl Into<ChartSeriesVisibility>) -> Self {
        self.visibility = Some(visibility.into());
        self
    }

    /// Supplies a custom floating tooltip renderer driven by the reactive hover [`ChartHit`] signal.
    pub fn tooltip_renderer(
        mut self,
        f: impl FnOnce(Signal<Option<ChartHit>>, Signal<ChartStyle>, &mut Context<'_>) -> AnyElement
        + 'static,
    ) -> Self {
        self.tooltip_renderer = Some(Box::new(f) as ChartTooltipRenderer);
        self
    }

    /// Supplies a custom interactive legend renderer receiving item specs and [`ChartSeriesVisibility`].
    pub fn legend_renderer(
        mut self,
        f: impl FnOnce(
            &[ChartLegendItem],
            ChartSeriesVisibility,
            Signal<ChartStyle>,
            &mut Context<'_>,
        ) -> AnyElement
        + 'static,
    ) -> Self {
        self.legend_renderer = Some(Box::new(f) as ChartLegendRenderer);
        self
    }

    /// Sets a custom element rendered inside the centered empty overlay when categories or series are empty.
    pub fn empty_content(mut self, content: impl IntoElement) -> Self {
        self.empty_content = Some(content.into_element());
        self
    }

    /// Sets the placeholder text displayed when categories or series are empty.
    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.empty_label = label.into();
        self
    }

    /// Sets the accessibility label reported on the chart region.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Registers a callback invoked when hovered or keyboard-inspected category changes.
    pub fn on_hover(
        mut self,
        f: impl Fn(Option<&ChartHit>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_hover = Some(std::rc::Rc::new(f) as ChartHoverCallback);
        self
    }

    /// Registers a callback invoked when a bar category is clicked or activated via `Enter`/`Space`.
    pub fn on_select(
        mut self,
        f: impl Fn(&ChartHit, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_select = Some(std::rc::Rc::new(f));
        self
    }

    /// Registers a custom canvas paint hook invoked beneath plotted bars and above grid/axes.
    pub fn underlay(
        mut self,
        f: impl Fn(&mut solor::PaintContext<'_>, &ChartPaintArea, &ChartStyle) -> Result<()> + 'static,
    ) -> Self {
        self.underlay = Some(std::rc::Rc::new(f) as ChartLayerPainter);
        self
    }

    /// Registers a custom canvas paint hook invoked above plotted bars and reference lines.
    pub fn overlay(
        mut self,
        f: impl Fn(&mut solor::PaintContext<'_>, &ChartPaintArea, &ChartStyle) -> Result<()> + 'static,
    ) -> Self {
        self.overlay = Some(std::rc::Rc::new(f) as ChartLayerPainter);
        self
    }

    /// Selects a styled variant (`"default"`, `"card"`, or `"plain"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ChartStyle`].
    pub fn style_with(mut self, f: impl Fn(&mut ChartStyle) + 'static) -> Self {
        self.style_hook = Some(std::rc::Rc::new(
            move |style: &mut ChartStyle, _: &ReadContext<'_>| {
                f(style);
                Ok(())
            },
        ) as ChartStyleHook);
        self
    }

    /// Customizes the resolved [`ChartStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ChartStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(std::rc::Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f) as ChartDecorator);
        self
    }
}

impl Styled for BarChart {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

fn is_hidden(mask: u64, index: usize) -> bool {
    index < 64 && (mask & (1_u64 << index)) != 0
}

fn value_axis_config<'a>(
    orientation: BarOrientation,
    x_axis: &'a ChartAxisConfig,
    y_axis: &'a ChartAxisConfig,
) -> &'a ChartAxisConfig {
    match orientation {
        BarOrientation::Vertical => y_axis,
        BarOrientation::Horizontal => x_axis,
    }
}

fn format_val(cfg: &ChartAxisConfig, value: f64, step: f64) -> SharedString {
    if let Some(fmt) = &cfg.formatter {
        fmt(value)
    } else {
        format_tick_value(value, step)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BarViewportKey {
    x_min_bits: Option<u64>,
    x_max_bits: Option<u64>,
    min_zoom_bits: u64,
    max_zoom_bits: u64,
    follow_latest: bool,
}

#[derive(Clone)]
struct BarMeta {
    cats_stamp: u64,
    values_stamps: Rc<[u64]>,
    hidden_mask: u64,
    viewport_key: BarViewportKey,
    cat_range: Range<usize>,
    full_cat_domain: NumericDomain,
    val_domain: NumericDomain,
    secondary_val_domain: Option<NumericDomain>,
    has_data: bool,
}

struct BarDrawCommand {
    origin: Origin,
    size: Size,
    radii: Corners<Pixels>,
    fill: Fill,
}

struct BarSeriesBatch {
    fill: Fill,
    contours: Vec<Rc<[Origin]>>,
}

const BAR_BATCH_THRESHOLD: usize = 48;

fn bar_rect_contour(origin: Origin, size: Size, radii: Corners<Pixels>) -> Rc<[Origin]> {
    const ARC: [(f32, f32); 4] = [
        (1.0, 0.0),
        (0.866_025_4, 0.5),
        (0.5, 0.866_025_4),
        (0.0, 1.0),
    ];
    let x0 = origin.x.get();
    let y0 = origin.y.get();
    let w = size.width.get().max(0.0);
    let h = size.height.get().max(0.0);
    let x1 = x0 + w;
    let y1 = y0 + h;
    let max_r = 0.5 * w.min(h);
    let tl = radii.top_left.get().max(0.0).min(max_r);
    let tr = radii.top_right.get().max(0.0).min(max_r);
    let br = radii.bottom_right.get().max(0.0).min(max_r);
    let bl = radii.bottom_left.get().max(0.0).min(max_r);

    if tl <= 0.5 && tr <= 0.5 && br <= 0.5 && bl <= 0.5 {
        return Rc::from([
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
        ]);
    }

    let mut pts = Vec::with_capacity(16);
    if tl > 0.5 {
        let (cx, cy) = (x0 + tl, y0 + tl);
        for &(c, s) in &ARC {
            pts.push(Origin {
                x: px(cx - c * tl),
                y: px(cy - s * tl),
            });
        }
    } else {
        pts.push(Origin {
            x: px(x0),
            y: px(y0),
        });
    }
    if tr > 0.5 {
        let (cx, cy) = (x1 - tr, y0 + tr);
        for &(c, s) in &ARC {
            pts.push(Origin {
                x: px(cx + s * tr),
                y: px(cy - c * tr),
            });
        }
    } else {
        pts.push(Origin {
            x: px(x1),
            y: px(y0),
        });
    }
    if br > 0.5 {
        let (cx, cy) = (x1 - br, y1 - br);
        for &(c, s) in &ARC {
            pts.push(Origin {
                x: px(cx + c * br),
                y: px(cy + s * br),
            });
        }
    } else {
        pts.push(Origin {
            x: px(x1),
            y: px(y1),
        });
    }
    if bl > 0.5 {
        let (cx, cy) = (x0 + bl, y1 - bl);
        for &(c, s) in &ARC {
            pts.push(Origin {
                x: px(cx - s * bl),
                y: px(cy + c * bl),
            });
        }
    } else {
        pts.push(Origin {
            x: px(x0),
            y: px(y1),
        });
    }
    Rc::from(pts)
}

struct BarRuleCommand {
    a: Origin,
    b: Origin,
    color: Rgba,
    dash: Option<StrokeDash>,
}

#[derive(Clone, PartialEq, Eq)]
struct BarGeomKey {
    cats_stamp: u64,
    values_stamps: Vec<u64>,
    cat_start: usize,
    cat_end: usize,
    val_min_bits: u64,
    val_max_bits: u64,
    sec_val_min_bits: Option<u64>,
    sec_val_max_bits: Option<u64>,
    val_scale_kind: AxisScaleKind,
    sec_val_scale_kind: Option<AxisScaleKind>,
    width_bits: u32,
    height_bits: u32,
    hidden_mask: u64,
    series_colors: Vec<Rgba>,
    ref_line_color: Rgba,
}

#[derive(Default)]
struct BarGeometryCache {
    key: Option<BarGeomKey>,
    x_ticks: Vec<f32>,
    y_ticks: Vec<f32>,
    bars: Vec<BarDrawCommand>,
    batches: Vec<BarSeriesBatch>,
    ref_rules: Vec<BarRuleCommand>,
}

#[derive(Clone, Copy)]
struct BarFrameSpec<'a> {
    orientation: BarOrientation,
    layout: BarLayout,
    x_axis: &'a ChartAxisConfig,
    y_axis: &'a ChartAxisConfig,
    secondary_y_axis: Option<&'a ChartAxisConfig>,
}

fn bar_baseline_px(scale: NumericScale) -> f32 {
    let base_val = if scale.kind == AxisScaleKind::Linear {
        0.0_f64.clamp(scale.domain.min, scale.domain.max)
    } else {
        scale.domain.min
    };
    scale.value_to_px(base_val)
}

fn build_bar_value_ticks(domain: NumericDomain, axis: &ChartAxisConfig) -> Vec<AxisTickLabel> {
    let ticks = axis_ticks(domain, axis.tick_count, axis.scale);
    let scale = NumericScale::new(domain, 0.0, 1.0, axis.scale);
    let linear_step = if ticks.len() >= 2 {
        ticks[1] - ticks[0]
    } else {
        1.0
    };
    ticks
        .into_iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let frac = scale.value_to_fraction(v) as f32;
            let step = if axis.scale == AxisScaleKind::Log {
                v.abs() * 0.1
            } else {
                linear_step
            };
            (-0.02..=1.02)
                .contains(&frac)
                .then(|| AxisTickLabel::new(i, format_val(axis, v, step), frac))
        })
        .collect()
}

type BarHoverEmitter = Rc<dyn Fn(&mut Context<'_>, Option<usize>, Size) -> Result<()>>;

fn resolve_bar_meta(
    categories: &BarCategories,
    series: &[BarSeries],
    cx: &impl ChartReadContext,
    hidden_mask: u64,
    spec: BarFrameSpec<'_>,
    viewport_and_cache: (&ChartViewportState, &Rc<RefCell<Option<BarMeta>>>),
) -> Result<BarMeta> {
    let (viewport, meta_cache) = viewport_and_cache;
    let vp_snap = viewport.viewport(cx)?;
    let vp_key = BarViewportKey {
        x_min_bits: vp_snap.x_domain.map(|(a, _)| a.to_bits()),
        x_max_bits: vp_snap.x_domain.map(|(_, b)| b.to_bits()),
        min_zoom_bits: vp_snap.min_zoom.to_bits(),
        max_zoom_bits: vp_snap.max_zoom.to_bits(),
        follow_latest: vp_snap.follow_latest,
    };

    let cats = categories.read(cx)?;
    let cats_stamp = ((cats.as_ptr() as usize as u64) << 16) ^ (cats.len() as u64);
    let mut values_stamps = Vec::with_capacity(series.len());
    let mut raw_values = Vec::with_capacity(series.len());
    for s in series {
        let sl = s.values.read(cx)?;
        values_stamps.push(((sl.as_ptr() as usize as u64) << 16) ^ (sl.len() as u64));
        raw_values.push(sl);
    }

    if let Some(cached) = meta_cache.borrow().as_ref()
        && cached.cats_stamp == cats_stamp
        && cached.hidden_mask == hidden_mask
        && cached.viewport_key == vp_key
        && cached.values_stamps.as_ref() == values_stamps.as_slice()
    {
        return Ok(cached.clone());
    }

    let BarFrameSpec {
        orientation,
        layout,
        x_axis,
        y_axis,
        secondary_y_axis,
    } = spec;

    let meta = if cats.is_empty() || series.is_empty() {
        let fallback = NumericDomain { min: 0.0, max: 1.0 };
        BarMeta {
            cats_stamp,
            values_stamps: Rc::from(values_stamps),
            hidden_mask,
            viewport_key: vp_key,
            cat_range: 0..0,
            full_cat_domain: fallback,
            val_domain: fallback,
            secondary_val_domain: None,
            has_data: false,
        }
    } else {
        let full_cat_domain = NumericDomain {
            min: 0.0,
            max: cats.len() as f64,
        };
        let eff_cat = viewport.effective_x_domain(cx, full_cat_domain)?;
        let start_idx =
            (eff_cat.min.floor() as isize).clamp(0, cats.len().saturating_sub(1) as isize) as usize;
        let end_idx = (eff_cat.max.ceil() as isize)
            .clamp((start_idx + 1) as isize, cats.len() as isize) as usize;
        let cat_range = start_idx..end_idx;

        let any_visible = (0..series.len()).any(|i| !is_hidden(hidden_mask, i));
        let dual_y = orientation == BarOrientation::Vertical
            && (secondary_y_axis.is_some()
                || series.iter().any(|s| s.y_axis == ChartYAxis::Secondary));
        let mut val_min = f64::INFINITY;
        let mut val_max = f64::NEG_INFINITY;
        let mut any_finite = false;
        let mut sec_min = f64::INFINITY;
        let mut sec_max = f64::NEG_INFINITY;
        let mut any_sec_finite = false;

        for cat_idx in cat_range.clone() {
            let (mut pos_sum, mut neg_sum) = (0.0_f64, 0.0_f64);
            let mut saw_primary_in_cat = false;
            for (idx, slice) in raw_values.iter().enumerate() {
                if any_visible && is_hidden(hidden_mask, idx) {
                    continue;
                }
                let Some(&v) = slice.get(cat_idx) else {
                    continue;
                };
                if !v.is_finite() {
                    continue;
                }
                let is_secondary = dual_y && series[idx].y_axis == ChartYAxis::Secondary;
                if is_secondary {
                    any_sec_finite = true;
                    sec_min = sec_min.min(v);
                    sec_max = sec_max.max(v);
                    continue;
                }
                any_finite = true;
                saw_primary_in_cat = true;
                match layout {
                    BarLayout::Grouped => {
                        val_min = val_min.min(v);
                        val_max = val_max.max(v);
                    }
                    BarLayout::Stacked => {
                        if v >= 0.0 {
                            pos_sum += v;
                        } else {
                            neg_sum += v;
                        }
                    }
                }
            }
            if layout == BarLayout::Stacked && saw_primary_in_cat {
                val_min = val_min.min(neg_sum);
                val_max = val_max.max(pos_sum);
            }
        }

        let val_cfg = value_axis_config(orientation, x_axis, y_axis);
        let val_domain = if any_finite {
            pad_axis_domain(
                NumericDomain {
                    min: val_min,
                    max: val_max,
                },
                val_cfg.include_zero,
                val_cfg.min,
                val_cfg.max,
                val_cfg.scale,
            )
        } else {
            let raw = if val_cfg.scale == AxisScaleKind::Log {
                NumericDomain {
                    min: 1.0,
                    max: 100.0,
                }
            } else {
                NumericDomain { min: 0.0, max: 1.0 }
            };
            pad_axis_domain(raw, false, val_cfg.min, val_cfg.max, val_cfg.scale)
        };

        let secondary_val_domain = if dual_y {
            let sec_kind = secondary_y_axis.map_or(AxisScaleKind::Linear, |a| a.scale);
            let sec_inc_zero = secondary_y_axis.is_none_or(|a| a.include_zero);
            let sec_min_o = secondary_y_axis.and_then(|a| a.min);
            let sec_max_o = secondary_y_axis.and_then(|a| a.max);
            let dom = if any_sec_finite {
                pad_axis_domain(
                    NumericDomain {
                        min: sec_min,
                        max: sec_max,
                    },
                    sec_inc_zero,
                    sec_min_o,
                    sec_max_o,
                    sec_kind,
                )
            } else {
                let raw = if sec_kind == AxisScaleKind::Log {
                    NumericDomain {
                        min: 1.0,
                        max: 100.0,
                    }
                } else {
                    NumericDomain { min: 0.0, max: 1.0 }
                };
                pad_axis_domain(raw, false, sec_min_o, sec_max_o, sec_kind)
            };
            Some(dom)
        } else {
            None
        };
        let has_data = (any_finite || any_sec_finite) && !cat_range.is_empty();

        BarMeta {
            cats_stamp,
            values_stamps: Rc::from(values_stamps),
            hidden_mask,
            viewport_key: vp_key,
            cat_range,
            full_cat_domain,
            val_domain,
            secondary_val_domain,
            has_data,
        }
    };

    *meta_cache.borrow_mut() = Some(meta.clone());
    Ok(meta)
}

fn build_bar_hit(
    categories: &BarCategories,
    series: &[BarSeries],
    cx: &impl ChartReadContext,
    meta: &BarMeta,
    style: &ChartStyle,
    spec: BarFrameSpec<'_>,
    target: (usize, Size),
) -> Result<Option<ChartHit>> {
    let (global_cat_idx, plot_size) = target;
    let BarFrameSpec {
        orientation,
        layout,
        x_axis,
        y_axis,
        secondary_y_axis,
    } = spec;
    if !meta.has_data || !meta.cat_range.contains(&global_cat_idx) {
        return Ok(None);
    }
    let w = plot_size.width.get();
    let h = plot_size.height.get();
    if w < 1.0 || h < 1.0 {
        return Ok(None);
    }
    let cats = categories.read(cx)?;
    let local_idx = global_cat_idx - meta.cat_range.start;
    let vis_count = meta.cat_range.len();
    let val_cfg = value_axis_config(orientation, x_axis, y_axis);

    let (x_px, default_y_px, x_fraction) = match orientation {
        BarOrientation::Vertical => {
            let band = BandScale::new(vis_count, 0.0, w);
            let cx = band.center(local_idx);
            (cx, h * 0.35, (cx / w).clamp(0.0, 1.0))
        }
        BarOrientation::Horizontal => {
            let band = BandScale::new(vis_count, 0.0, h);
            let cy = band.center(local_idx);
            (w * 0.5, cy, 0.5)
        }
    };

    let val_scale = match orientation {
        BarOrientation::Vertical => NumericScale::new(meta.val_domain, h, 0.0, val_cfg.scale),
        BarOrientation::Horizontal => NumericScale::new(meta.val_domain, 0.0, w, val_cfg.scale),
    };
    let sec_val_scale = meta.secondary_val_domain.map(|d| {
        NumericScale::new(
            d,
            h,
            0.0,
            secondary_y_axis.map_or(AxisScaleKind::Linear, |a| a.scale),
        )
    });

    let mut entries = Vec::with_capacity(series.len());
    let mut pos_stack = 0.0_f64;
    for (idx, ser) in series.iter().enumerate() {
        if is_hidden(meta.hidden_mask, idx) {
            continue;
        }
        let slice = ser.values.read(cx)?;
        let Some(&val) = slice.get(global_cat_idx) else {
            continue;
        };
        if !val.is_finite() {
            continue;
        }
        let is_sec = orientation == BarOrientation::Vertical && ser.y_axis == ChartYAxis::Secondary;
        let plotted_val = if is_sec {
            val
        } else {
            match layout {
                BarLayout::Grouped => val,
                BarLayout::Stacked => {
                    if val >= 0.0 {
                        pos_stack += val;
                        pos_stack
                    } else {
                        val
                    }
                }
            }
        };
        let color = ser
            .color_fn
            .as_ref()
            .and_then(|f| f(global_cat_idx, val))
            .or(ser.color)
            .unwrap_or_else(|| style.series_color(idx));
        let (target_scale, target_cfg) = if is_sec {
            (
                sec_val_scale.unwrap_or(val_scale),
                secondary_y_axis.unwrap_or(val_cfg),
            )
        } else {
            (val_scale, val_cfg)
        };
        let val_step = if target_scale.kind == AxisScaleKind::Log {
            val.abs() * 0.1
        } else {
            target_scale.domain.span() / target_cfg.tick_count.max(2) as f64
        };
        let entry_y = match orientation {
            BarOrientation::Vertical => target_scale.value_to_px(plotted_val).clamp(0.0, h),
            BarOrientation::Horizontal => default_y_px,
        };
        entries.push(ChartHitEntry {
            series_index: idx,
            name: ser.name.clone(),
            color,
            value: val,
            formatted_value: format_val(target_cfg, val, val_step),
            y_px: entry_y,
        });
    }

    if entries.is_empty() {
        return Ok(None);
    }
    let anchor_y = entries.iter().map(|e| e.y_px).sum::<f32>() / entries.len() as f32;
    Ok(Some(ChartHit {
        x: global_cat_idx as f64,
        x_label: cats[global_cat_idx].clone(),
        x_fraction,
        y_fraction: (anchor_y / h).clamp(0.0, 1.0),
        x_px,
        y_px: anchor_y,
        entries,
    }))
}

fn category_tick_step(count: usize, horizontal_cats: bool) -> usize {
    let max_labels = if horizontal_cats { 10 } else { 8 };
    if count <= max_labels {
        1
    } else {
        count.div_ceil(max_labels)
    }
}

impl Render for BarChart {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let variant = self.variant;
        let style_hook = self.style_hook;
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
            .expect("bar chart style");

        let viewport = self.viewport.unwrap_or_else(|| ChartViewportState::new(cx));
        let visibility = self
            .visibility
            .unwrap_or_else(|| ChartSeriesVisibility::new(cx));
        let hidden_mask = visibility.signal();
        let hovered_cat: Signal<Option<usize>> = cx.signal(None);
        let plot_size_sig = cx.signal(Size {
            width: px(320.0),
            height: px(180.0),
        });
        let focus = solor::FocusHandle::new();
        let focus_visible = cx.signal(false);

        let cats_rc = Rc::new(self.categories);
        let series_rc = Rc::new(self.series);
        let x_axis_rc = Rc::new(self.x_axis);
        let y_axis_rc = Rc::new(self.y_axis);
        let orientation = self.orientation;
        let has_secondary = orientation == BarOrientation::Vertical
            && series_rc.iter().any(|s| s.y_axis == ChartYAxis::Secondary);
        let sec_y_axis_rc: Option<Rc<ChartAxisConfig>> = if orientation == BarOrientation::Vertical
        {
            self.secondary_y_axis
                .or_else(|| has_secondary.then(ChartAxisConfig::default))
                .map(Rc::new)
        } else {
            None
        };
        let refs_rc = Rc::new(self.reference_lines);
        let underlay_rc = self.underlay;
        let overlay_rc = self.overlay;
        let on_select = self.on_select;
        let layout = self.layout;
        let bar_radius = self.bar_radius;
        let show_data_labels = self.show_data_labels;
        let data_label_fmt = self.data_label_formatter;
        let grid = self.grid;
        let tooltip_enabled = self.tooltip;
        let zoomable = self.zoomable;
        let pannable = self.pannable;

        let meta_cache: Rc<RefCell<Option<BarMeta>>> = Rc::new(RefCell::new(None));
        let geom_cache = Rc::new(RefCell::new(BarGeometryCache::default()));

        let series_meta: Vec<(SharedString, Rgba)> = {
            let s = cx.read(style_sig).expect("bar chart initial style");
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
        let legend_items: Vec<ChartLegendItem> = series_meta
            .iter()
            .enumerate()
            .map(|(i, (name, color))| ChartLegendItem {
                index: i,
                name: name.clone(),
                color: *color,
                is_bar: true,
            })
            .collect();

        let y_ticks_sig: Signal<Vec<AxisTickLabel>> = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let meta_c = Rc::clone(&meta_cache);
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let meta = resolve_bar_meta(
                    &cats,
                    &series,
                    r,
                    mask,
                    BarFrameSpec {
                        orientation,
                        layout,
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                        secondary_y_axis: sec_y_ax.as_deref(),
                    },
                    (&viewport, &meta_c),
                )?;
                if !meta.has_data || !y_ax.visible {
                    return Ok(Vec::new());
                }
                match orientation {
                    BarOrientation::Vertical => Ok(build_bar_value_ticks(meta.val_domain, &y_ax)),
                    BarOrientation::Horizontal => {
                        let cat_slice = cats.read(r)?;
                        let count = meta.cat_range.len();
                        let band = BandScale::new(count, 0.0, 1.0);
                        let step = category_tick_step(count, false);
                        Ok((0..count)
                            .step_by(step)
                            .map(|local_i| {
                                let global_i = meta.cat_range.start + local_i;
                                let frac = 1.0 - band.center(local_i);
                                AxisTickLabel::new(local_i, cat_slice[global_i].clone(), frac)
                            })
                            .collect())
                    }
                }
            })
            .expect("bar y ticks")
        };

        let sec_y_ticks_sig: Option<Signal<Vec<AxisTickLabel>>> = sec_y_axis_rc
            .as_ref()
            .filter(|ax| ax.visible)
            .map(|sec_ax| {
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
                let sec_ax = Rc::clone(sec_ax);
                let meta_c = Rc::clone(&meta_cache);
                let viewport = viewport.clone();
                cx.derived(move |r| {
                    let mask = *r.read(hidden_mask)?;
                    let meta = resolve_bar_meta(
                        &cats,
                        &series,
                        r,
                        mask,
                        BarFrameSpec {
                            orientation,
                            layout,
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: Some(&sec_ax),
                        },
                        (&viewport, &meta_c),
                    )?;
                    let Some(dom) = meta.secondary_val_domain else {
                        return Ok(Vec::new());
                    };
                    if !meta.has_data {
                        return Ok(Vec::new());
                    }
                    Ok(build_bar_value_ticks(dom, &sec_ax))
                })
                .expect("bar secondary y ticks")
            });

        let x_ticks_sig: Signal<Vec<AxisTickLabel>> = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let meta_c = Rc::clone(&meta_cache);
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let meta = resolve_bar_meta(
                    &cats,
                    &series,
                    r,
                    mask,
                    BarFrameSpec {
                        orientation,
                        layout,
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                        secondary_y_axis: sec_y_ax.as_deref(),
                    },
                    (&viewport, &meta_c),
                )?;
                if !meta.has_data || !x_ax.visible {
                    return Ok(Vec::new());
                }
                match orientation {
                    BarOrientation::Vertical => {
                        let cat_slice = cats.read(r)?;
                        let count = meta.cat_range.len();
                        let band = BandScale::new(count, 0.0, 1.0);
                        let step = category_tick_step(count, true);
                        Ok((0..count)
                            .step_by(step)
                            .map(|local_i| {
                                let global_i = meta.cat_range.start + local_i;
                                AxisTickLabel::new(
                                    local_i,
                                    cat_slice[global_i].clone(),
                                    band.center(local_i),
                                )
                            })
                            .collect())
                    }
                    BarOrientation::Horizontal => Ok(build_bar_value_ticks(meta.val_domain, &x_ax)),
                }
            })
            .expect("bar x ticks")
        };

        let empty_visible_sig = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let meta_c = Rc::clone(&meta_cache);
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let meta = resolve_bar_meta(
                    &cats,
                    &series,
                    r,
                    mask,
                    BarFrameSpec {
                        orientation,
                        layout,
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                        secondary_y_axis: sec_y_ax.as_deref(),
                    },
                    (&viewport, &meta_c),
                )?;
                Ok(!meta.has_data)
            })
            .expect("bar empty vis")
        };

        let hit_sig: Signal<Option<ChartHit>> = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let meta_c = Rc::clone(&meta_cache);
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let Some(cat_idx) = *r.read(hovered_cat)? else {
                    return Ok(None);
                };
                let mask = *r.read(hidden_mask)?;
                let size = *r.read(plot_size_sig)?;
                let style = r.read(style_sig)?;
                let spec = BarFrameSpec {
                    orientation,
                    layout,
                    x_axis: &x_ax,
                    y_axis: &y_ax,
                    secondary_y_axis: sec_y_ax.as_deref(),
                };
                let meta = resolve_bar_meta(&cats, &series, r, mask, spec, (&viewport, &meta_c))?;
                build_bar_hit(&cats, &series, r, &meta, style, spec, (cat_idx, size))
            })
            .expect("bar chart hit")
        };

        let tooltip_model_sig = cx
            .derived(move |r| {
                if !tooltip_enabled {
                    return Ok(TooltipRenderModel::default());
                }
                let hit = r.read(hit_sig)?;
                let size = *r.read(plot_size_sig)?;
                Ok(compute_tooltip_model(hit.as_ref(), size))
            })
            .expect("bar tooltip model");

        let active_ring = cx
            .derived(move |r| {
                if *r.read(focus_visible)? {
                    Ok(r.read(style_sig)?.focus_ring)
                } else {
                    Ok(crate::appearance::FocusRingStyle::NONE)
                }
            })
            .expect("bar focus ring");

        let last_recorded_bounds = Rc::new(RefCell::new(Size {
            width: px(320.0),
            height: px(180.0),
        }));

        let hover_band_underlay = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let meta_c = Rc::clone(&meta_cache);
            let viewport = viewport.clone();
            div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .paint(move |paint_cx| {
                    let Some(hover_idx) = *paint_cx.read(hovered_cat)? else {
                        return Ok(());
                    };
                    let size = paint_cx.size;
                    let w = size.width.get();
                    let h = size.height.get();
                    if w < 1.0 || h < 1.0 {
                        return Ok(());
                    }
                    let mask = *paint_cx.read(hidden_mask)?;
                    let meta = resolve_bar_meta(
                        &cats,
                        &series,
                        paint_cx,
                        mask,
                        BarFrameSpec {
                            orientation,
                            layout,
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: sec_y_ax.as_deref(),
                        },
                        (&viewport, &meta_c),
                    )?;
                    if !meta.has_data || !meta.cat_range.contains(&hover_idx) {
                        return Ok(());
                    }
                    let fill = paint_cx.read(style_sig)?.bar_hover_fill;
                    let local_i = hover_idx - meta.cat_range.start;
                    match orientation {
                        BarOrientation::Vertical => {
                            let band = BandScale::new(meta.cat_range.len(), 0.0, w);
                            paint_cx.fill_rect(
                                Origin {
                                    x: px(band.band_start(local_i)),
                                    y: px(0.0),
                                },
                                Size {
                                    width: px(band.band_width()),
                                    height: px(h),
                                },
                                fill,
                            )?;
                        }
                        BarOrientation::Horizontal => {
                            let band = BandScale::new(meta.cat_range.len(), 0.0, h);
                            paint_cx.fill_rect(
                                Origin {
                                    x: px(0.0),
                                    y: px(band.band_start(local_i)),
                                },
                                Size {
                                    width: px(w),
                                    height: px(band.band_width()),
                                },
                                fill,
                            )?;
                        }
                    }
                    Ok(())
                })
        };

        // Base canvas NEVER reads `hovered_cat`, letting Solor replay retained bar draws on hover.
        let base_canvas = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let refs = Rc::clone(&refs_rc);
            let underlay = underlay_rc.clone();
            let overlay = overlay_rc.clone();
            let meta_c = Rc::clone(&meta_cache);
            let geom_c = Rc::clone(&geom_cache);
            let recorded_bounds = Rc::clone(&last_recorded_bounds);
            let viewport = viewport.clone();
            div().w_full().h_full().paint(move |paint_cx| {
                let size = paint_cx.size;
                let w = size.width.get();
                let h = size.height.get();
                if w < 1.0 || h < 1.0 {
                    return Ok(());
                }
                *recorded_bounds.borrow_mut() = size;

                let (style, has_data, paint_area) = {
                    let style = paint_cx.read(style_sig)?.clone();
                    let mask = *paint_cx.read(hidden_mask)?;
                    let meta = resolve_bar_meta(
                        &cats,
                        &series,
                        paint_cx,
                        mask,
                        BarFrameSpec {
                            orientation,
                            layout,
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: sec_y_ax.as_deref(),
                        },
                        (&viewport, &meta_c),
                    )?;
                    let val_cfg = value_axis_config(orientation, &x_ax, &y_ax);
                    let sec_val_kind = sec_y_ax.as_ref().map(|a| a.scale);
                    let series_colors: Vec<Rgba> = (0..series.len())
                        .map(|i| series[i].color.unwrap_or_else(|| style.series_color(i)))
                        .collect();
                    let key = BarGeomKey {
                        cats_stamp: meta.cats_stamp,
                        values_stamps: meta.values_stamps.to_vec(),
                        cat_start: meta.cat_range.start,
                        cat_end: meta.cat_range.end,
                        val_min_bits: meta.val_domain.min.to_bits(),
                        val_max_bits: meta.val_domain.max.to_bits(),
                        sec_val_min_bits: meta.secondary_val_domain.map(|d| d.min.to_bits()),
                        sec_val_max_bits: meta.secondary_val_domain.map(|d| d.max.to_bits()),
                        val_scale_kind: val_cfg.scale,
                        sec_val_scale_kind: meta
                            .secondary_val_domain
                            .map(|_| sec_val_kind.unwrap_or(AxisScaleKind::Linear)),
                        width_bits: w.to_bits(),
                        height_bits: h.to_bits(),
                        hidden_mask: mask,
                        series_colors,
                        ref_line_color: style.reference_line_color,
                    };

                    let mut gc = geom_c.borrow_mut();
                    if gc.key.as_ref() != Some(&key) {
                        gc.key = Some(key);
                        gc.bars.clear();
                        gc.batches.clear();
                        gc.ref_rules.clear();
                        gc.x_ticks.clear();
                        gc.y_ticks.clear();

                        let val_scale = match orientation {
                            BarOrientation::Vertical => {
                                NumericScale::new(meta.val_domain, h, 0.0, val_cfg.scale)
                            }
                            BarOrientation::Horizontal => {
                                NumericScale::new(meta.val_domain, 0.0, w, val_cfg.scale)
                            }
                        };
                        let sec_val_scale = meta.secondary_val_domain.map(|d| {
                            NumericScale::new(
                                d,
                                h,
                                0.0,
                                sec_val_kind.unwrap_or(AxisScaleKind::Linear),
                            )
                        });

                        let val_ticks: Vec<f32> = if meta.has_data {
                            axis_ticks(meta.val_domain, val_cfg.tick_count, val_cfg.scale)
                                .into_iter()
                                .map(|v| val_scale.value_to_px(v))
                                .filter(|&p| {
                                    let lim = match orientation {
                                        BarOrientation::Vertical => h,
                                        BarOrientation::Horizontal => w,
                                    };
                                    p >= -1.0 && p <= lim + 1.0
                                })
                                .collect()
                        } else {
                            Vec::new()
                        };
                        match orientation {
                            BarOrientation::Vertical => gc.y_ticks = val_ticks,
                            BarOrientation::Horizontal => gc.x_ticks = val_ticks,
                        }

                        if meta.has_data {
                            let mut active_series: Vec<(usize, &[f64])> =
                                Vec::with_capacity(series.len());
                            for (i, s) in series.iter().enumerate() {
                                if !is_hidden(mask, i) {
                                    active_series.push((i, s.values.read(paint_cx)?));
                                }
                            }
                            if !active_series.is_empty() {
                                let vis_count = meta.cat_range.len();
                                let use_batch = vis_count * active_series.len()
                                    > BAR_BATCH_THRESHOLD
                                    && active_series
                                        .iter()
                                        .all(|&(ser_idx, _)| series[ser_idx].color_fn.is_none());
                                if use_batch {
                                    gc.batches = active_series
                                        .iter()
                                        .map(|&(ser_idx, _)| {
                                            let base_color = series[ser_idx]
                                                .color
                                                .unwrap_or_else(|| style.series_color(ser_idx));
                                            BarSeriesBatch {
                                                fill: series[ser_idx]
                                                    .fill
                                                    .clone()
                                                    .unwrap_or(Fill::Solid(base_color)),
                                                contours: Vec::with_capacity(vis_count),
                                            }
                                        })
                                        .collect();
                                }
                                let zero_px = bar_baseline_px(val_scale);
                                match orientation {
                                    BarOrientation::Vertical => {
                                        let cat_band = BandScale::new(vis_count, 0.0, w);
                                        let cat_w = cat_band.band_width().max(1.0);
                                        let sub_band =
                                            BandScale::new(active_series.len(), 0.0, cat_w)
                                                .padding(0.14, 0.0);
                                        let sec_zero_px = sec_val_scale.map(bar_baseline_px);
                                        let last_primary_sub =
                                            active_series.iter().rposition(|&(ser_idx, _)| {
                                                series[ser_idx].y_axis == ChartYAxis::Primary
                                            });

                                        for (local_i, global_i) in
                                            meta.cat_range.clone().enumerate()
                                        {
                                            let band_x = cat_band.band_start(local_i);
                                            let (mut pos_acc, mut neg_acc) = (0.0_f64, 0.0_f64);
                                            for (sub_i, &(ser_idx, values)) in
                                                active_series.iter().enumerate()
                                            {
                                                let Some(&v) = values.get(global_i) else {
                                                    continue;
                                                };
                                                if !v.is_finite() {
                                                    continue;
                                                }
                                                let color = series[ser_idx]
                                                    .color
                                                    .unwrap_or_else(|| style.series_color(ser_idx));
                                                let is_sec =
                                                    series[ser_idx].y_axis == ChartYAxis::Secondary;
                                                let (s_scale, s_zero) = if is_sec {
                                                    (
                                                        sec_val_scale.unwrap_or(val_scale),
                                                        sec_zero_px.unwrap_or(zero_px),
                                                    )
                                                } else {
                                                    (val_scale, zero_px)
                                                };
                                                let (rect_x, rect_w, y_a, y_b, radii) = if layout
                                                    == BarLayout::Grouped
                                                    || is_sec
                                                {
                                                    let bx = band_x + sub_band.band_start(sub_i);
                                                    let bw = sub_band.band_width().max(1.0);
                                                    let yv = s_scale.value_to_px(v);
                                                    let r = bar_radius.min(px(bw * 0.5));
                                                    let corners = if v >= 0.0 {
                                                        Corners {
                                                            top_left: r,
                                                            top_right: r,
                                                            bottom_right: px(0.0),
                                                            bottom_left: px(0.0),
                                                        }
                                                    } else {
                                                        Corners {
                                                            top_left: px(0.0),
                                                            top_right: px(0.0),
                                                            bottom_right: r,
                                                            bottom_left: r,
                                                        }
                                                    };
                                                    (
                                                        bx,
                                                        bw,
                                                        yv.min(s_zero),
                                                        yv.max(s_zero),
                                                        corners,
                                                    )
                                                } else {
                                                    let (base_v, top_v) = if v >= 0.0 {
                                                        let b = pos_acc;
                                                        pos_acc += v;
                                                        (b, pos_acc)
                                                    } else {
                                                        let b = neg_acc;
                                                        neg_acc += v;
                                                        (b, neg_acc)
                                                    };
                                                    let y0 = val_scale.value_to_px(base_v);
                                                    let y1 = val_scale.value_to_px(top_v);
                                                    let r = bar_radius.min(px(cat_w * 0.5));
                                                    let corners = if Some(sub_i) == last_primary_sub
                                                    {
                                                        if v >= 0.0 {
                                                            Corners {
                                                                top_left: r,
                                                                top_right: r,
                                                                bottom_right: px(0.0),
                                                                bottom_left: px(0.0),
                                                            }
                                                        } else {
                                                            Corners {
                                                                top_left: px(0.0),
                                                                top_right: px(0.0),
                                                                bottom_right: r,
                                                                bottom_left: r,
                                                            }
                                                        }
                                                    } else {
                                                        Corners::all(px(0.0))
                                                    };
                                                    (band_x, cat_w, y0.min(y1), y0.max(y1), corners)
                                                };
                                                let rect_h = (y_b - y_a).max(0.0);
                                                if rect_h > 0.0 {
                                                    let origin = Origin {
                                                        x: px(rect_x),
                                                        y: px(y_a),
                                                    };
                                                    let size = Size {
                                                        width: px(rect_w),
                                                        height: px(rect_h),
                                                    };
                                                    if use_batch {
                                                        gc.batches[sub_i].contours.push(
                                                            bar_rect_contour(origin, size, radii),
                                                        );
                                                    } else {
                                                        let fill = series[ser_idx]
                                                            .color_fn
                                                            .as_ref()
                                                            .and_then(|f| f(global_i, v))
                                                            .map(Fill::Solid)
                                                            .or_else(|| {
                                                                series[ser_idx].fill.clone()
                                                            })
                                                            .unwrap_or(Fill::Solid(color));
                                                        gc.bars.push(BarDrawCommand {
                                                            origin,
                                                            size,
                                                            radii,
                                                            fill,
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    BarOrientation::Horizontal => {
                                        let cat_band = BandScale::new(vis_count, 0.0, h);
                                        let cat_h = cat_band.band_width().max(1.0);
                                        let sub_band =
                                            BandScale::new(active_series.len(), 0.0, cat_h)
                                                .padding(0.14, 0.0);

                                        for (local_i, global_i) in
                                            meta.cat_range.clone().enumerate()
                                        {
                                            let band_y = cat_band.band_start(local_i);
                                            let (mut pos_acc, mut neg_acc) = (0.0_f64, 0.0_f64);
                                            for (sub_i, &(ser_idx, values)) in
                                                active_series.iter().enumerate()
                                            {
                                                let Some(&v) = values.get(global_i) else {
                                                    continue;
                                                };
                                                if !v.is_finite() {
                                                    continue;
                                                }
                                                let color = series[ser_idx]
                                                    .color
                                                    .unwrap_or_else(|| style.series_color(ser_idx));
                                                let (rect_y, rect_h, x_a, x_b, radii) = match layout
                                                {
                                                    BarLayout::Grouped => {
                                                        let by =
                                                            band_y + sub_band.band_start(sub_i);
                                                        let bh = sub_band.band_width().max(1.0);
                                                        let xv = val_scale.value_to_px(v);
                                                        let r = bar_radius.min(px(bh * 0.5));
                                                        let corners = if v >= 0.0 {
                                                            Corners {
                                                                top_left: px(0.0),
                                                                top_right: r,
                                                                bottom_right: r,
                                                                bottom_left: px(0.0),
                                                            }
                                                        } else {
                                                            Corners {
                                                                top_left: r,
                                                                top_right: px(0.0),
                                                                bottom_right: px(0.0),
                                                                bottom_left: r,
                                                            }
                                                        };
                                                        (
                                                            by,
                                                            bh,
                                                            xv.min(zero_px),
                                                            xv.max(zero_px),
                                                            corners,
                                                        )
                                                    }
                                                    BarLayout::Stacked => {
                                                        let (base_v, top_v) = if v >= 0.0 {
                                                            let b = pos_acc;
                                                            pos_acc += v;
                                                            (b, pos_acc)
                                                        } else {
                                                            let b = neg_acc;
                                                            neg_acc += v;
                                                            (b, neg_acc)
                                                        };
                                                        let x0 = val_scale.value_to_px(base_v);
                                                        let x1 = val_scale.value_to_px(top_v);
                                                        let r = bar_radius.min(px(cat_h * 0.5));
                                                        let corners =
                                                            if sub_i + 1 == active_series.len() {
                                                                if v >= 0.0 {
                                                                    Corners {
                                                                        top_left: px(0.0),
                                                                        top_right: r,
                                                                        bottom_right: r,
                                                                        bottom_left: px(0.0),
                                                                    }
                                                                } else {
                                                                    Corners {
                                                                        top_left: r,
                                                                        top_right: px(0.0),
                                                                        bottom_right: px(0.0),
                                                                        bottom_left: r,
                                                                    }
                                                                }
                                                            } else {
                                                                Corners::all(px(0.0))
                                                            };
                                                        (
                                                            band_y,
                                                            cat_h,
                                                            x0.min(x1),
                                                            x0.max(x1),
                                                            corners,
                                                        )
                                                    }
                                                };
                                                let rect_w = (x_b - x_a).max(0.0);
                                                if rect_w > 0.0 {
                                                    let origin = Origin {
                                                        x: px(x_a),
                                                        y: px(rect_y),
                                                    };
                                                    let size = Size {
                                                        width: px(rect_w),
                                                        height: px(rect_h),
                                                    };
                                                    if use_batch {
                                                        gc.batches[sub_i].contours.push(
                                                            bar_rect_contour(origin, size, radii),
                                                        );
                                                    } else {
                                                        let fill = series[ser_idx]
                                                            .color_fn
                                                            .as_ref()
                                                            .and_then(|f| f(global_i, v))
                                                            .map(Fill::Solid)
                                                            .or_else(|| {
                                                                series[ser_idx].fill.clone()
                                                            })
                                                            .unwrap_or(Fill::Solid(color));
                                                        gc.bars.push(BarDrawCommand {
                                                            origin,
                                                            size,
                                                            radii,
                                                            fill,
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            for line in refs.iter() {
                                if !line.value.is_finite() {
                                    continue;
                                }
                                let color = line.color.unwrap_or(style.reference_line_color);
                                let dash = line.dash.or(Some(StrokeDash::new(px(5.0), px(4.0))));
                                let draw_along_val = (orientation == BarOrientation::Vertical
                                    && line.axis == ReferenceAxis::Y)
                                    || (orientation == BarOrientation::Horizontal
                                        && line.axis == ReferenceAxis::X);
                                if draw_along_val {
                                    let p = val_scale.value_to_px(line.value);
                                    match orientation {
                                        BarOrientation::Vertical if p >= -1.0 && p <= h + 1.0 => {
                                            gc.ref_rules.push(BarRuleCommand {
                                                a: Origin {
                                                    x: px(0.0),
                                                    y: px(p),
                                                },
                                                b: Origin { x: px(w), y: px(p) },
                                                color,
                                                dash,
                                            });
                                        }
                                        BarOrientation::Horizontal if p >= -1.0 && p <= w + 1.0 => {
                                            gc.ref_rules.push(BarRuleCommand {
                                                a: Origin {
                                                    x: px(p),
                                                    y: px(0.0),
                                                },
                                                b: Origin { x: px(p), y: px(h) },
                                                color,
                                                dash,
                                            });
                                        }
                                        _ => {}
                                    }
                                } else {
                                    let idx = line.value.round() as isize;
                                    if idx >= meta.cat_range.start as isize
                                        && (idx as usize) < meta.cat_range.end
                                    {
                                        let local = idx as usize - meta.cat_range.start;
                                        match orientation {
                                            BarOrientation::Vertical => {
                                                let cx =
                                                    BandScale::new(meta.cat_range.len(), 0.0, w)
                                                        .center(local);
                                                gc.ref_rules.push(BarRuleCommand {
                                                    a: Origin {
                                                        x: px(cx),
                                                        y: px(0.0),
                                                    },
                                                    b: Origin {
                                                        x: px(cx),
                                                        y: px(h),
                                                    },
                                                    color,
                                                    dash,
                                                });
                                            }
                                            BarOrientation::Horizontal => {
                                                let cy =
                                                    BandScale::new(meta.cat_range.len(), 0.0, h)
                                                        .center(local);
                                                gc.ref_rules.push(BarRuleCommand {
                                                    a: Origin {
                                                        x: px(0.0),
                                                        y: px(cy),
                                                    },
                                                    b: Origin {
                                                        x: px(w),
                                                        y: px(cy),
                                                    },
                                                    color,
                                                    dash,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let paint_area = ChartPaintArea {
                        size,
                        x_domain: (meta.has_data && orientation == BarOrientation::Horizontal)
                            .then_some(meta.val_domain),
                        y_domain: (meta.has_data && orientation == BarOrientation::Vertical)
                            .then_some(meta.val_domain),
                        secondary_y_domain: meta
                            .has_data
                            .then_some(meta.secondary_val_domain)
                            .flatten(),
                        x_scale_kind: x_ax.scale,
                        y_scale_kind: y_ax.scale,
                        secondary_y_scale_kind: sec_y_ax
                            .as_ref()
                            .map_or(AxisScaleKind::Linear, |a| a.scale),
                    };
                    (style, meta.has_data, paint_area)
                };

                let gc = geom_c.borrow();
                paint_grid_and_axes(
                    paint_cx,
                    &style,
                    grid,
                    &gc.x_ticks,
                    &gc.y_ticks,
                    x_ax.visible,
                    y_ax.visible,
                )?;
                if sec_y_ax.as_ref().is_some_and(|a| a.visible) {
                    paint_right_y_baseline(paint_cx, &style)?;
                }
                if let Some(layer) = &underlay {
                    layer(paint_cx, &paint_area, &style)?;
                }
                if has_data {
                    paint_cx.with_clip(Origin::default(), size, |clipped| {
                        if !gc.batches.is_empty() {
                            for batch in &gc.batches {
                                if !batch.contours.is_empty() {
                                    clipped.fill_contours(
                                        batch.contours.iter().cloned(),
                                        batch.fill.clone(),
                                        FillRule::NonZero,
                                    )?;
                                }
                            }
                        } else {
                            for bar in &gc.bars {
                                clipped.fill_rounded_rect(
                                    bar.origin,
                                    bar.size,
                                    bar.radii,
                                    bar.fill.clone(),
                                )?;
                            }
                        }
                        Ok(())
                    })?;
                    for rule in &gc.ref_rules {
                        draw_rule_line(paint_cx, rule.a, rule.b, rule.color, px(1.25), rule.dash)?;
                    }
                }
                if let Some(layer) = &overlay {
                    layer(paint_cx, &paint_area, &style)?;
                }
                Ok(())
            })
        };

        let empty_overlay = build_empty_overlay(
            empty_visible_sig,
            self.empty_label,
            self.empty_content,
            style_sig,
        );

        let on_hover = self.on_hover;
        let last_emitted_cat: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let emit_hover: BarHoverEmitter = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let meta_c = Rc::clone(&meta_cache);
            let last_emitted = Rc::clone(&last_emitted_cat);
            let on_hover = on_hover.clone();
            let viewport = viewport.clone();
            Rc::new(
                move |cx: &mut Context<'_>, next_cat: Option<usize>, bounds: Size| -> Result<()> {
                    if *cx.read(plot_size_sig)? != bounds {
                        cx.set(plot_size_sig, bounds)?;
                    }
                    if *cx.read(hovered_cat)? == next_cat {
                        return Ok(());
                    }
                    cx.set(hovered_cat, next_cat)?;
                    if let Some(cb) = &on_hover
                        && *last_emitted.borrow() != next_cat
                    {
                        *last_emitted.borrow_mut() = next_cat;
                        if let Some(cat_idx) = next_cat {
                            let hit = {
                                let mask = *cx.read(hidden_mask)?;
                                let style = cx.read(style_sig)?;
                                let spec = BarFrameSpec {
                                    orientation,
                                    layout,
                                    x_axis: &x_ax,
                                    y_axis: &y_ax,
                                    secondary_y_axis: sec_y_ax.as_deref(),
                                };
                                let meta = resolve_bar_meta(
                                    &cats,
                                    &series,
                                    cx,
                                    mask,
                                    spec,
                                    (&viewport, &meta_c),
                                )?;
                                build_bar_hit(
                                    &cats,
                                    &series,
                                    cx,
                                    &meta,
                                    style,
                                    spec,
                                    (cat_idx, bounds),
                                )?
                            };
                            cb(hit.as_ref(), cx)?;
                        } else {
                            cb(None, cx)?;
                        }
                    }
                    Ok(())
                },
            )
        };

        let pick_cat_at_pos = move |pos: Origin, bounds: Size, meta: &BarMeta| -> Option<usize> {
            if !meta.has_data {
                return None;
            }
            let vis = meta.cat_range.len();
            let local_idx = match orientation {
                BarOrientation::Vertical => {
                    BandScale::new(vis, 0.0, bounds.width.get()).index_at_px(pos.x.get())?
                }
                BarOrientation::Horizontal => {
                    BandScale::new(vis, 0.0, bounds.height.get()).index_at_px(pos.y.get())?
                }
            };
            Some(meta.cat_range.start + local_idx)
        };

        let cursor_sig = {
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let _ = r.read(viewport.signal())?;
                Ok(if viewport.is_dragging() && pannable {
                    Cursor::Grabbing
                } else {
                    Cursor::Pointer
                })
            })
            .expect("bar chart cursor")
        };

        let mut plot_area = div()
            .relative()
            .overflow_hidden()
            .bg(Property::from_signal(style_sig, |s| {
                Background::Fixed(s.plot_bg.clone())
            }))
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |v, cx| cx.set(focus_visible, v))
            .cursor(Property::from_signal(cursor_sig, |&c| c))
            .child(hover_band_underlay)
            .child(base_canvas)
            .child(empty_overlay);

        if show_data_labels || refs_rc.iter().any(|r| r.label.is_some()) {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let refs = Rc::clone(&refs_rc);
            let meta_c = Rc::clone(&meta_cache);
            let viewport = viewport.clone();
            let bar_labels_sig: Signal<Vec<PlotLabelItem>> = cx
                .derived(move |r| {
                    let mask = *r.read(hidden_mask)?;
                    let meta = resolve_bar_meta(
                        &cats,
                        &series,
                        r,
                        mask,
                        BarFrameSpec {
                            orientation,
                            layout,
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: sec_y_ax.as_deref(),
                        },
                        (&viewport, &meta_c),
                    )?;
                    let mut out = Vec::new();
                    if !meta.has_data {
                        return Ok(out);
                    }
                    let vis_count = meta.cat_range.len();
                    let val_cfg = value_axis_config(orientation, &x_ax, &y_ax);
                    let val_frac_scale = match orientation {
                        BarOrientation::Vertical => {
                            NumericScale::new(meta.val_domain, 1.0, 0.0, val_cfg.scale)
                        }
                        BarOrientation::Horizontal => {
                            NumericScale::new(meta.val_domain, 0.0, 1.0, val_cfg.scale)
                        }
                    };
                    let sec_frac_scale = meta.secondary_val_domain.map(|d| {
                        NumericScale::new(
                            d,
                            1.0,
                            0.0,
                            sec_y_ax.as_ref().map_or(AxisScaleKind::Linear, |a| a.scale),
                        )
                    });

                    if show_data_labels {
                        let mut active_series: Vec<(usize, &[f64])> =
                            Vec::with_capacity(series.len());
                        for (i, s) in series.iter().enumerate() {
                            if !is_hidden(mask, i) {
                                active_series.push((i, s.values.read(r)?));
                            }
                        }
                        let last_primary_sub = active_series.iter().rposition(|&(ser_idx, _)| {
                            orientation == BarOrientation::Horizontal
                                || series[ser_idx].y_axis == ChartYAxis::Primary
                        });
                        if !active_series.is_empty()
                            && vis_count * active_series.len() <= BAR_BATCH_THRESHOLD
                        {
                            let cat_band = BandScale::new(vis_count, 0.0, 1.0);
                            let sub_band =
                                BandScale::new(active_series.len(), 0.0, cat_band.band_width())
                                    .padding(0.14, 0.0);
                            for (local_i, global_i) in meta.cat_range.clone().enumerate() {
                                let band_start = cat_band.band_start(local_i);
                                let cat_center = cat_band.center(local_i);
                                let (mut pos_acc, mut neg_acc) = (0.0_f64, 0.0_f64);
                                for (sub_i, &(ser_idx, values)) in active_series.iter().enumerate()
                                {
                                    let Some(&v) = values.get(global_i) else {
                                        continue;
                                    };
                                    if !v.is_finite() {
                                        continue;
                                    }
                                    let is_sec = orientation == BarOrientation::Vertical
                                        && series[ser_idx].y_axis == ChartYAxis::Secondary;
                                    let val_at_tip = if layout == BarLayout::Grouped || is_sec {
                                        v
                                    } else if v >= 0.0 {
                                        pos_acc += v;
                                        pos_acc
                                    } else {
                                        neg_acc += v;
                                        neg_acc
                                    };
                                    if layout == BarLayout::Stacked
                                        && !is_sec
                                        && Some(sub_i) != last_primary_sub
                                    {
                                        continue;
                                    }
                                    let (target_scale, target_cfg) = if is_sec {
                                        (
                                            sec_frac_scale.unwrap_or(val_frac_scale),
                                            sec_y_ax.as_deref().unwrap_or(val_cfg),
                                        )
                                    } else {
                                        (val_frac_scale, val_cfg)
                                    };
                                    let val_step = if target_scale.kind == AxisScaleKind::Log {
                                        v.abs() * 0.1
                                    } else {
                                        target_scale.domain.span()
                                            / target_cfg.tick_count.max(2) as f64
                                    };
                                    let text_val = match &data_label_fmt {
                                        Some(fmt) => fmt(v),
                                        None => format_val(target_cfg, v, val_step),
                                    };
                                    let band_center = if layout == BarLayout::Grouped || is_sec {
                                        band_start + sub_band.center(sub_i)
                                    } else {
                                        cat_center
                                    };
                                    let id = global_i * 64 + sub_i;
                                    match orientation {
                                        BarOrientation::Vertical => {
                                            let y_frac = target_scale.value_to_px(val_at_tip);
                                            let anchor = if v >= 0.0 {
                                                PlotLabelAnchor::BarVerticalAbove
                                            } else {
                                                PlotLabelAnchor::BarVerticalBelow
                                            };
                                            out.push(PlotLabelItem {
                                                id,
                                                text: text_val,
                                                x_frac_bits: band_center.clamp(0.0, 1.0).to_bits(),
                                                y_frac_bits: y_frac.clamp(0.0, 1.0).to_bits(),
                                                anchor,
                                                pill: false,
                                            });
                                        }
                                        BarOrientation::Horizontal => {
                                            let x_frac = target_scale.value_to_px(val_at_tip);
                                            let anchor = if v >= 0.0 {
                                                PlotLabelAnchor::BarHorizontalRight
                                            } else {
                                                PlotLabelAnchor::BarHorizontalLeft
                                            };
                                            out.push(PlotLabelItem {
                                                id,
                                                text: text_val,
                                                x_frac_bits: x_frac.clamp(0.0, 1.0).to_bits(),
                                                y_frac_bits: band_center.clamp(0.0, 1.0).to_bits(),
                                                anchor,
                                                pill: false,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }

                    for (i, line) in refs.iter().enumerate() {
                        if !line.value.is_finite() {
                            continue;
                        }
                        let Some(label) = &line.label else {
                            continue;
                        };
                        let along_val = (orientation == BarOrientation::Vertical
                            && line.axis == ReferenceAxis::Y)
                            || (orientation == BarOrientation::Horizontal
                                && line.axis == ReferenceAxis::X);
                        if along_val {
                            match orientation {
                                BarOrientation::Vertical => {
                                    let y_frac = val_frac_scale.value_to_px(line.value);
                                    if (-0.02..=1.02).contains(&y_frac) {
                                        out.push(PlotLabelItem {
                                            id: 100_000 + i,
                                            text: label.clone(),
                                            x_frac_bits: 1.0_f32.to_bits(),
                                            y_frac_bits: y_frac.clamp(0.0, 1.0).to_bits(),
                                            anchor: PlotLabelAnchor::RefHorizontal,
                                            pill: true,
                                        });
                                    }
                                }
                                BarOrientation::Horizontal => {
                                    let x_frac = val_frac_scale.value_to_px(line.value);
                                    if (-0.02..=1.02).contains(&x_frac) {
                                        out.push(PlotLabelItem {
                                            id: 100_000 + i,
                                            text: label.clone(),
                                            x_frac_bits: x_frac.clamp(0.0, 1.0).to_bits(),
                                            y_frac_bits: 0.0_f32.to_bits(),
                                            anchor: PlotLabelAnchor::RefVertical,
                                            pill: true,
                                        });
                                    }
                                }
                            }
                        } else {
                            let idx = line.value.round() as isize;
                            if idx >= meta.cat_range.start as isize
                                && (idx as usize) < meta.cat_range.end
                            {
                                let local = idx as usize - meta.cat_range.start;
                                let center = BandScale::new(vis_count, 0.0, 1.0).center(local);
                                match orientation {
                                    BarOrientation::Vertical => out.push(PlotLabelItem {
                                        id: 100_000 + i,
                                        text: label.clone(),
                                        x_frac_bits: center.to_bits(),
                                        y_frac_bits: 0.0_f32.to_bits(),
                                        anchor: PlotLabelAnchor::RefVertical,
                                        pill: true,
                                    }),
                                    BarOrientation::Horizontal => out.push(PlotLabelItem {
                                        id: 100_000 + i,
                                        text: label.clone(),
                                        x_frac_bits: 1.0_f32.to_bits(),
                                        y_frac_bits: center.to_bits(),
                                        anchor: PlotLabelAnchor::RefHorizontal,
                                        pill: true,
                                    }),
                                }
                            }
                        }
                    }
                    Ok(out)
                })
                .expect("bar plot labels");
            plot_area = plot_area.child(build_plot_labels_overlay(bar_labels_sig, style_sig));
        }

        if tooltip_enabled {
            plot_area = plot_area.child(build_tooltip_overlay(
                cx,
                &series_meta,
                hit_sig,
                tooltip_model_sig,
                style_sig,
                self.tooltip_renderer,
            ));
        }
        plot_area = bind_focus_outline(plot_area, active_ring);

        plot_area = plot_area
            .on_hover_position({
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
                let sec_y_ax = sec_y_axis_rc.clone();
                let meta_c = Rc::clone(&meta_cache);
                let emit = Rc::clone(&emit_hover);
                let viewport = viewport.clone();
                move |hover, cx| {
                    if viewport.is_dragging() {
                        return Ok(());
                    }
                    let Some(hover) = hover else {
                        return emit(cx, None, *cx.read(plot_size_sig)?);
                    };
                    let cat = {
                        let mask = *cx.read(hidden_mask)?;
                        let meta = resolve_bar_meta(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                            },
                            (&viewport, &meta_c),
                        )?;
                        pick_cat_at_pos(hover.position, hover.size, &meta)
                    };
                    emit(cx, cat, hover.size)
                }
            })
            .on_pointer_down({
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
                let sec_y_ax = sec_y_axis_rc.clone();
                let meta_c = Rc::clone(&meta_cache);
                let emit = Rc::clone(&emit_hover);
                let on_select = on_select.clone();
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
                    let (zoomed, cat) = {
                        let mask = *cx.read(hidden_mask)?;
                        let meta = resolve_bar_meta(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                            },
                            (&viewport, &meta_c),
                        )?;
                        let zoomed = viewport.zoom_level(cx, meta.full_cat_domain)? > 1.001;
                        let cat = if !pannable || !zoomed {
                            pick_cat_at_pos(pos, bounds, &meta)
                        } else {
                            None
                        };
                        (zoomed, cat)
                    };
                    let axis_pos = match orientation {
                        BarOrientation::Vertical => pos.x.get(),
                        BarOrientation::Horizontal => pos.y.get(),
                    };
                    viewport.begin_drag(event.pointer_id(), axis_pos);
                    cx.capture_pointer();
                    if !pannable || !zoomed {
                        emit(cx, cat, bounds)?;
                        if let (Some(cb), Some(cat_idx)) = (&on_select, cat) {
                            let mask = *cx.read(hidden_mask)?;
                            let style = cx.read(style_sig)?;
                            let spec = BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                            };
                            let meta = resolve_bar_meta(
                                &cats,
                                &series,
                                cx,
                                mask,
                                spec,
                                (&viewport, &meta_c),
                            )?;
                            if let Some(hit) = build_bar_hit(
                                &cats,
                                &series,
                                cx,
                                &meta,
                                style,
                                spec,
                                (cat_idx, bounds),
                            )? {
                                cb(&hit, cx)?;
                            }
                        }
                    }
                    Ok(())
                }
            })
            .on_pointer_move({
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
                let sec_y_ax = sec_y_axis_rc.clone();
                let meta_c = Rc::clone(&meta_cache);
                let emit = Rc::clone(&emit_hover);
                let viewport = viewport.clone();
                move |event, cx| {
                    let pos = event.local_position();
                    let axis_pos = match orientation {
                        BarOrientation::Vertical => pos.x.get(),
                        BarOrientation::Horizontal => pos.y.get(),
                    };
                    let Some(delta) = viewport.move_drag_dx(event.pointer_id(), axis_pos) else {
                        return Ok(());
                    };
                    let bounds = event.bounds().size;
                    let span = match orientation {
                        BarOrientation::Vertical => bounds.width.get().max(1.0),
                        BarOrientation::Horizontal => bounds.height.get().max(1.0),
                    };
                    let (zoomed, full_cat_domain, cat) = {
                        let mask = *cx.read(hidden_mask)?;
                        let meta = resolve_bar_meta(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                            },
                            (&viewport, &meta_c),
                        )?;
                        let zoomed = viewport.zoom_level(cx, meta.full_cat_domain)? > 1.001;
                        let cat = if !(pannable && zoomed) {
                            pick_cat_at_pos(pos, bounds, &meta)
                        } else {
                            None
                        };
                        (zoomed, meta.full_cat_domain, cat)
                    };
                    if pannable && zoomed {
                        viewport.pan_by_fraction(cx, f64::from(-delta / span), full_cat_domain)?;
                    } else {
                        emit(cx, cat, bounds)?;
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
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
                let sec_y_ax = sec_y_axis_rc.clone();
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
                    let full_cat_domain = {
                        let mask = *cx.read(hidden_mask)?;
                        let meta = resolve_bar_meta(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                            },
                            (&viewport, &meta_c),
                        )?;
                        if !meta.has_data {
                            return Ok(());
                        }
                        meta.full_cat_domain
                    };
                    let bounds = event.pointer.bounds().size;
                    if *cx.read(plot_size_sig)? != bounds {
                        cx.set(plot_size_sig, bounds)?;
                    }
                    let local_pos = event.pointer.local_position();
                    let (pos, span) = match orientation {
                        BarOrientation::Vertical => {
                            (local_pos.x.get(), bounds.width.get().max(1.0))
                        }
                        BarOrientation::Horizontal => {
                            (local_pos.y.get(), bounds.height.get().max(1.0))
                        }
                    };
                    let anchor = (pos / span).clamp(0.0, 1.0);
                    let factor = f64::from(-dy * 0.0045).clamp(-1.8, 1.8).exp();
                    viewport.zoom_at(cx, factor, f64::from(anchor), full_cat_domain)?;
                    Ok(())
                }
            })
            .on_key_down({
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
                let sec_y_ax = sec_y_axis_rc.clone();
                let emit = emit_hover;
                let bounds_ref = last_recorded_bounds;
                move |event, cx| {
                    if event.state != KeyState::Down {
                        return Ok(());
                    }
                    let bounds = *bounds_ref.borrow();
                    enum KeyOp {
                        None,
                        Inspect(Option<usize>),
                        Activate(usize),
                        Zoom(f64, NumericDomain),
                        Reset,
                    }
                    let op = {
                        let mask = *cx.read(hidden_mask)?;
                        let cur = *cx.read(hovered_cat)?;
                        let meta = resolve_bar_meta(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                            },
                            (&viewport, &meta_cache),
                        )?;
                        if !meta.has_data {
                            KeyOp::None
                        } else {
                            let min_i = meta.cat_range.start;
                            let max_i = meta.cat_range.end - 1;
                            match &event.key {
                                Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowUp) => {
                                    let next = match cur {
                                        Some(c) => c.saturating_sub(1).max(min_i),
                                        None => max_i,
                                    };
                                    KeyOp::Inspect(Some(next))
                                }
                                Key::Named(NamedKey::ArrowRight)
                                | Key::Named(NamedKey::ArrowDown) => {
                                    let next = match cur {
                                        Some(c) => (c + 1).min(max_i),
                                        None => min_i,
                                    };
                                    KeyOp::Inspect(Some(next))
                                }
                                Key::Named(NamedKey::Home) => KeyOp::Inspect(Some(min_i)),
                                Key::Named(NamedKey::End) => KeyOp::Inspect(Some(max_i)),
                                Key::Named(NamedKey::Escape) => KeyOp::Inspect(None),
                                Key::Named(NamedKey::Enter) | Key::Character(' ') => {
                                    if let (Some(_), Some(cat_idx)) = (&on_select, cur) {
                                        KeyOp::Activate(cat_idx)
                                    } else {
                                        KeyOp::None
                                    }
                                }
                                Key::Character('+' | '=') if zoomable => {
                                    KeyOp::Zoom(1.35, meta.full_cat_domain)
                                }
                                Key::Character('-' | '_') if zoomable => {
                                    KeyOp::Zoom(1.0 / 1.35, meta.full_cat_domain)
                                }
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
                        KeyOp::Activate(cat_idx) => {
                            if let Some(cb) = &on_select {
                                let mask = *cx.read(hidden_mask)?;
                                let style = cx.read(style_sig)?;
                                let spec = BarFrameSpec {
                                    orientation,
                                    layout,
                                    x_axis: &x_ax,
                                    y_axis: &y_ax,
                                    secondary_y_axis: sec_y_ax.as_deref(),
                                };
                                let meta = resolve_bar_meta(
                                    &cats,
                                    &series,
                                    cx,
                                    mask,
                                    spec,
                                    (&viewport, &meta_cache),
                                )?;
                                if let Some(hit) = build_bar_hit(
                                    &cats,
                                    &series,
                                    cx,
                                    &meta,
                                    style,
                                    spec,
                                    (cat_idx, bounds),
                                )? {
                                    cb(&hit, cx)?;
                                }
                            }
                            cx.prevent_default();
                        }
                        KeyOp::Zoom(factor, full_cat) => {
                            viewport.zoom_at(cx, factor, 0.5, full_cat)?;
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

        let legend_bar = if self.legend == ChartLegendPosition::None || legend_items.is_empty() {
            None
        } else {
            Some(build_legend_element(
                legend_items,
                visibility,
                style_sig,
                self.legend_renderer,
                cx,
            ))
        };
        let y_strip = y_axis_rc
            .visible
            .then(|| build_y_axis_strip(y_ticks_sig, style_sig));
        let y_right_strip = sec_y_ticks_sig.map(|sig| build_right_y_axis_strip(sig, style_sig));
        let x_strip = x_axis_rc.visible.then(|| {
            build_x_axis_strip(
                x_ticks_sig,
                style_sig,
                y_axis_rc.visible,
                y_right_strip.is_some(),
            )
        });

        assemble_chart_shell(
            self.height,
            style_sig,
            legend_bar,
            self.legend,
            y_strip,
            y_right_strip,
            plot_area,
            x_strip,
            self.accessible_label,
            self.user_style,
            self.decorator,
            cx,
        )
    }
}
