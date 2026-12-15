//! Interactive [`BarChart`] supporting vertical/horizontal orientation, grouped/stacked layout,
//! positive and negative values, rounded bar caps, category hover highlight, and zoom/pan.
use std::{cell::RefCell, ops::Range, rc::Rc};

use anyhow::Result;
use solor::{
    AnyElement, Context, Div, Fill, Instant, IntoElement, Length, Pixels, ReadContext, Render,
    Rgba, SharedString, Signal, StrokeDash, StyleRefinement, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    layout::{Origin, Size},
    px,
    style::{Corners, Cursor, PointerEvents, Property},
    text,
};

use super::{
    data::{BarCategories, BarSeries, ChartReadContext, ChartReferenceLine, ReferenceAxis},
    frame::{
        AxisTickLabel, ChartAxisConfig, ChartDecorator, ChartGridConfig, ChartHit, ChartHitEntry,
        ChartHoverCallback, ChartLegendPosition, ChartStyleHook, LegendItemSpec,
        TooltipRenderModel, assemble_chart_shell, bind_focus_outline, build_legend_bar,
        build_tooltip_card, build_x_axis_strip, build_y_axis_strip, compute_tooltip_model,
        draw_rule_line, paint_grid_and_axes,
    },
    scale::{BandScale, LinearScale, NumericDomain, format_tick_value, nice_ticks},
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
            x_axis: ChartAxisConfig::default(),
            y_axis: ChartAxisConfig::default().include_zero(true),
            grid: ChartGridConfig::default(),
            legend: ChartLegendPosition::Top,
            tooltip: true,
            reference_lines: Vec::new(),
            viewport: None,
            zoomable: false,
            pannable: false,
            height: Length::from(px(240.0)),
            empty_label: SharedString::from_static("No chart data"),
            accessible_label: SharedString::from_static("Bar chart"),
            on_hover: None,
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

struct ResolvedBarFrame<'a> {
    cats: &'a [SharedString],
    cat_range: Range<usize>,
    full_cat_domain: NumericDomain,
    value_slices: Vec<(usize, &'a [f64])>,
    val_domain: NumericDomain,
    has_data: bool,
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

#[derive(Clone, Copy)]
struct BarFrameSpec<'a> {
    orientation: BarOrientation,
    layout: BarLayout,
    x_axis: &'a ChartAxisConfig,
    y_axis: &'a ChartAxisConfig,
}

type BarHoverEmitter = Rc<dyn Fn(&mut Context<'_>, Option<usize>, Size) -> Result<()>>;

fn resolve_bar_frame<'a>(
    categories: &'a BarCategories,
    series: &'a [BarSeries],
    cx: &'a impl ChartReadContext,
    hidden_mask: u64,
    spec: BarFrameSpec<'_>,
    viewport: &ChartViewportState,
) -> Result<ResolvedBarFrame<'a>> {
    let BarFrameSpec {
        orientation,
        layout,
        x_axis,
        y_axis,
    } = spec;
    let cats = categories.read(cx)?;
    let mut raw_values = Vec::with_capacity(series.len());
    for s in series {
        raw_values.push(s.values.read(cx)?);
    }

    if cats.is_empty() || series.is_empty() {
        let fallback = NumericDomain { min: 0.0, max: 1.0 };
        return Ok(ResolvedBarFrame {
            cats,
            cat_range: 0..0,
            full_cat_domain: fallback,
            value_slices: Vec::new(),
            val_domain: fallback,
            has_data: false,
        });
    }

    let full_cat_domain = NumericDomain {
        min: 0.0,
        max: cats.len() as f64,
    };
    let eff_cat = viewport.effective_x_domain(cx, full_cat_domain)?;
    let start_idx =
        (eff_cat.min.floor() as isize).clamp(0, cats.len().saturating_sub(1) as isize) as usize;
    let end_idx =
        (eff_cat.max.ceil() as isize).clamp((start_idx + 1) as isize, cats.len() as isize) as usize;
    let cat_range = start_idx..end_idx;

    let any_visible = (0..series.len()).any(|i| !is_hidden(hidden_mask, i));
    let mut visible_values = Vec::new();
    let mut val_min = 0.0_f64;
    let mut val_max = 0.0_f64;
    let mut any_finite = false;

    for (i, slice) in raw_values.iter().enumerate() {
        visible_values.push((i, *slice));
    }

    for cat_idx in cat_range.clone() {
        let (mut pos_sum, mut neg_sum) = (0.0_f64, 0.0_f64);
        for (idx, slice) in &visible_values {
            if any_visible && is_hidden(hidden_mask, *idx) {
                continue;
            }
            let Some(&v) = slice.get(cat_idx) else {
                continue;
            };
            if !v.is_finite() {
                continue;
            }
            any_finite = true;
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
        if layout == BarLayout::Stacked {
            val_min = val_min.min(neg_sum);
            val_max = val_max.max(pos_sum);
        }
    }

    let val_cfg = value_axis_config(orientation, x_axis, y_axis);
    let mut val_domain = if any_finite {
        let mut dom = NumericDomain {
            min: val_min,
            max: val_max,
        };
        if val_cfg.include_zero {
            dom = dom.include_zero();
        }
        dom.padded(0.06)
    } else {
        NumericDomain { min: 0.0, max: 1.0 }
    };

    if let Some(min_o) = val_cfg.min
        && min_o.is_finite()
    {
        val_domain.min = min_o;
    }
    if let Some(max_o) = val_cfg.max
        && max_o.is_finite()
    {
        val_domain.max = max_o;
    }
    let val_domain = val_domain.normalize();

    let has_data = any_finite && !cat_range.is_empty();
    Ok(ResolvedBarFrame {
        cats,
        cat_range,
        full_cat_domain,
        value_slices: visible_values,
        val_domain,
        has_data,
    })
}

fn build_bar_hit(
    frame: &ResolvedBarFrame<'_>,
    series: &[BarSeries],
    style: &ChartStyle,
    spec: BarFrameSpec<'_>,
    hidden_mask: u64,
    global_cat_idx: usize,
    plot_size: Size,
) -> Option<ChartHit> {
    let BarFrameSpec {
        orientation,
        layout,
        x_axis,
        y_axis,
    } = spec;
    if !frame.has_data || !frame.cat_range.contains(&global_cat_idx) {
        return None;
    }
    let w = plot_size.width.get();
    let h = plot_size.height.get();
    if w < 1.0 || h < 1.0 {
        return None;
    }
    let local_idx = global_cat_idx - frame.cat_range.start;
    let vis_count = frame.cat_range.len();
    let val_cfg = value_axis_config(orientation, x_axis, y_axis);
    let val_step = frame.val_domain.span() / val_cfg.tick_count.max(2) as f64;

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
        BarOrientation::Vertical => LinearScale::new(frame.val_domain, h, 0.0),
        BarOrientation::Horizontal => LinearScale::new(frame.val_domain, 0.0, w),
    };

    let mut entries = Vec::new();
    let mut pos_stack = 0.0_f64;
    for (idx, slice) in &frame.value_slices {
        if is_hidden(hidden_mask, *idx) {
            continue;
        }
        let Some(&val) = slice.get(global_cat_idx) else {
            continue;
        };
        if !val.is_finite() {
            continue;
        }
        let plotted_val = match layout {
            BarLayout::Grouped => val,
            BarLayout::Stacked => {
                if val >= 0.0 {
                    pos_stack += val;
                    pos_stack
                } else {
                    val
                }
            }
        };
        let color = series[*idx]
            .color
            .unwrap_or_else(|| style.series_color(*idx));
        let entry_y = match orientation {
            BarOrientation::Vertical => val_scale.value_to_px(plotted_val).clamp(0.0, h),
            BarOrientation::Horizontal => default_y_px,
        };
        entries.push(ChartHitEntry {
            series_index: *idx,
            name: series[*idx].name.clone(),
            color,
            value: val,
            formatted_value: format_val(val_cfg, val, val_step),
            y_px: entry_y,
        });
    }

    if entries.is_empty() {
        return None;
    }
    let anchor_y = entries.iter().map(|e| e.y_px).sum::<f32>() / entries.len() as f32;
    Some(ChartHit {
        x: global_cat_idx as f64,
        x_label: frame.cats[global_cat_idx].clone(),
        x_fraction,
        y_fraction: (anchor_y / h).clamp(0.0, 1.0),
        x_px,
        y_px: anchor_y,
        entries,
    })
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
        let hidden_mask = cx.signal(0_u64);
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
        let refs_rc = Rc::new(self.reference_lines);
        let orientation = self.orientation;
        let layout = self.layout;
        let bar_radius = self.bar_radius;
        let grid = self.grid;
        let tooltip_enabled = self.tooltip;
        let zoomable = self.zoomable;
        let pannable = self.pannable;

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
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let frame = resolve_bar_frame(
                    &cats,
                    &series,
                    r,
                    mask,
                    BarFrameSpec {
                        orientation,
                        layout,
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                    },
                    &viewport,
                )?;
                if !frame.has_data || !y_ax.visible {
                    return Ok(Vec::new());
                }
                match orientation {
                    BarOrientation::Vertical => {
                        let ticks =
                            nice_ticks(frame.val_domain.min, frame.val_domain.max, y_ax.tick_count);
                        let step = if ticks.len() >= 2 {
                            ticks[1] - ticks[0]
                        } else {
                            1.0
                        };
                        let span = frame.val_domain.span().max(f64::EPSILON);
                        Ok(ticks
                            .into_iter()
                            .enumerate()
                            .filter_map(|(i, v)| {
                                let frac = ((v - frame.val_domain.min) / span) as f32;
                                (-0.02..=1.02).contains(&frac).then(|| {
                                    AxisTickLabel::new(i, format_val(&y_ax, v, step), frac)
                                })
                            })
                            .collect())
                    }
                    BarOrientation::Horizontal => {
                        let count = frame.cat_range.len();
                        let band = BandScale::new(count, 0.0, 1.0);
                        let step = category_tick_step(count, false);
                        Ok((0..count)
                            .step_by(step)
                            .map(|local_i| {
                                let global_i = frame.cat_range.start + local_i;
                                let frac = 1.0 - band.center(local_i);
                                AxisTickLabel::new(local_i, frame.cats[global_i].clone(), frac)
                            })
                            .collect())
                    }
                }
            })
            .expect("bar y ticks")
        };

        let x_ticks_sig: Signal<Vec<AxisTickLabel>> = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let frame = resolve_bar_frame(
                    &cats,
                    &series,
                    r,
                    mask,
                    BarFrameSpec {
                        orientation,
                        layout,
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                    },
                    &viewport,
                )?;
                if !frame.has_data || !x_ax.visible {
                    return Ok(Vec::new());
                }
                match orientation {
                    BarOrientation::Vertical => {
                        let count = frame.cat_range.len();
                        let band = BandScale::new(count, 0.0, 1.0);
                        let step = category_tick_step(count, true);
                        Ok((0..count)
                            .step_by(step)
                            .map(|local_i| {
                                let global_i = frame.cat_range.start + local_i;
                                AxisTickLabel::new(
                                    local_i,
                                    frame.cats[global_i].clone(),
                                    band.center(local_i),
                                )
                            })
                            .collect())
                    }
                    BarOrientation::Horizontal => {
                        let ticks =
                            nice_ticks(frame.val_domain.min, frame.val_domain.max, x_ax.tick_count);
                        let step = if ticks.len() >= 2 {
                            ticks[1] - ticks[0]
                        } else {
                            1.0
                        };
                        let span = frame.val_domain.span().max(f64::EPSILON);
                        Ok(ticks
                            .into_iter()
                            .enumerate()
                            .filter_map(|(i, v)| {
                                let frac = ((v - frame.val_domain.min) / span) as f32;
                                (-0.02..=1.02).contains(&frac).then(|| {
                                    AxisTickLabel::new(i, format_val(&x_ax, v, step), frac)
                                })
                            })
                            .collect())
                    }
                }
            })
            .expect("bar x ticks")
        };

        let empty_visible_sig = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let frame = resolve_bar_frame(
                    &cats,
                    &series,
                    r,
                    mask,
                    BarFrameSpec {
                        orientation,
                        layout,
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                    },
                    &viewport,
                )?;
                Ok(!frame.has_data)
            })
            .expect("bar empty vis")
        };

        let hit_sig: Signal<Option<ChartHit>> = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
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
                };
                let frame = resolve_bar_frame(&cats, &series, r, mask, spec, &viewport)?;
                Ok(build_bar_hit(
                    &frame, &series, style, spec, mask, cat_idx, size,
                ))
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

        let paint_canvas = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let refs = Rc::clone(&refs_rc);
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

                struct BarDrawCommand {
                    origin: Origin,
                    size: Size,
                    radii: Corners<Pixels>,
                    color: Rgba,
                }
                struct RuleDrawCommand {
                    a: Origin,
                    b: Origin,
                    color: Rgba,
                    dash: Option<StrokeDash>,
                }

                let (style, has_data, x_ticks, y_ticks, hover_band, bars, ref_rules) = {
                    let style = paint_cx.read(style_sig)?.clone();
                    let mask = *paint_cx.read(hidden_mask)?;
                    let hover_opt = *paint_cx.read(hovered_cat)?;
                    let frame = resolve_bar_frame(
                        &cats,
                        &series,
                        paint_cx,
                        mask,
                        BarFrameSpec {
                            orientation,
                            layout,
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                        },
                        &viewport,
                    )?;

                    let val_cfg = value_axis_config(orientation, &x_ax, &y_ax);
                    let val_scale = match orientation {
                        BarOrientation::Vertical => LinearScale::new(frame.val_domain, h, 0.0),
                        BarOrientation::Horizontal => LinearScale::new(frame.val_domain, 0.0, w),
                    };

                    let val_ticks: Vec<f32> = if frame.has_data {
                        nice_ticks(
                            frame.val_domain.min,
                            frame.val_domain.max,
                            val_cfg.tick_count,
                        )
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

                    let (x_ticks, y_ticks) = match orientation {
                        BarOrientation::Vertical => (Vec::new(), val_ticks),
                        BarOrientation::Horizontal => (val_ticks, Vec::new()),
                    };

                    if !frame.has_data {
                        (style, false, x_ticks, y_ticks, None, Vec::new(), Vec::new())
                    } else {
                        let hover_band = hover_opt.filter(|idx| frame.cat_range.contains(idx)).map(
                            |hover_idx| {
                                let local_i = hover_idx - frame.cat_range.start;
                                match orientation {
                                    BarOrientation::Vertical => {
                                        let band = BandScale::new(frame.cat_range.len(), 0.0, w);
                                        (
                                            Origin {
                                                x: px(band.band_start(local_i)),
                                                y: px(0.0),
                                            },
                                            Size {
                                                width: px(band.band_width()),
                                                height: px(h),
                                            },
                                            style.bar_hover_fill,
                                        )
                                    }
                                    BarOrientation::Horizontal => {
                                        let band = BandScale::new(frame.cat_range.len(), 0.0, h);
                                        (
                                            Origin {
                                                x: px(0.0),
                                                y: px(band.band_start(local_i)),
                                            },
                                            Size {
                                                width: px(w),
                                                height: px(band.band_width()),
                                            },
                                            style.bar_hover_fill,
                                        )
                                    }
                                }
                            },
                        );

                        let active_series: Vec<(usize, &[f64])> = frame
                            .value_slices
                            .iter()
                            .filter(|(i, _)| !is_hidden(mask, *i))
                            .copied()
                            .collect();

                        let mut bars = Vec::new();
                        if !active_series.is_empty() {
                            let vis_count = frame.cat_range.len();
                            let zero_px = val_scale.value_to_px(
                                0.0_f64.clamp(frame.val_domain.min, frame.val_domain.max),
                            );
                            match orientation {
                                BarOrientation::Vertical => {
                                    let cat_band = BandScale::new(vis_count, 0.0, w);
                                    let cat_w = cat_band.band_width().max(1.0);
                                    let sub_band = BandScale::new(active_series.len(), 0.0, cat_w)
                                        .padding(0.14, 0.0);

                                    for (local_i, global_i) in frame.cat_range.clone().enumerate() {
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
                                            let (rect_x, rect_w, y_a, y_b, radii) = match layout {
                                                BarLayout::Grouped => {
                                                    let bx = band_x + sub_band.band_start(sub_i);
                                                    let bw = sub_band.band_width().max(1.0);
                                                    let yv = val_scale.value_to_px(v);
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
                                                        yv.min(zero_px),
                                                        yv.max(zero_px),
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
                                                    let y0 = val_scale.value_to_px(base_v);
                                                    let y1 = val_scale.value_to_px(top_v);
                                                    let r = bar_radius.min(px(cat_w * 0.5));
                                                    let corners =
                                                        if sub_i + 1 == active_series.len() {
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
                                                }
                                            };
                                            let rect_h = (y_b - y_a).max(0.0);
                                            if rect_h > 0.0 {
                                                bars.push(BarDrawCommand {
                                                    origin: Origin {
                                                        x: px(rect_x),
                                                        y: px(y_a),
                                                    },
                                                    size: Size {
                                                        width: px(rect_w),
                                                        height: px(rect_h),
                                                    },
                                                    radii,
                                                    color,
                                                });
                                            }
                                        }
                                    }
                                }
                                BarOrientation::Horizontal => {
                                    let cat_band = BandScale::new(vis_count, 0.0, h);
                                    let cat_h = cat_band.band_width().max(1.0);
                                    let sub_band = BandScale::new(active_series.len(), 0.0, cat_h)
                                        .padding(0.14, 0.0);

                                    for (local_i, global_i) in frame.cat_range.clone().enumerate() {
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
                                            let (rect_y, rect_h, x_a, x_b, radii) = match layout {
                                                BarLayout::Grouped => {
                                                    let by = band_y + sub_band.band_start(sub_i);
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
                                                    (band_y, cat_h, x0.min(x1), x0.max(x1), corners)
                                                }
                                            };
                                            let rect_w = (x_b - x_a).max(0.0);
                                            if rect_w > 0.0 {
                                                bars.push(BarDrawCommand {
                                                    origin: Origin {
                                                        x: px(x_a),
                                                        y: px(rect_y),
                                                    },
                                                    size: Size {
                                                        width: px(rect_w),
                                                        height: px(rect_h),
                                                    },
                                                    radii,
                                                    color,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        let mut ref_rules = Vec::new();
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
                                        ref_rules.push(RuleDrawCommand {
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
                                        ref_rules.push(RuleDrawCommand {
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
                                if idx >= frame.cat_range.start as isize
                                    && (idx as usize) < frame.cat_range.end
                                {
                                    let local = idx as usize - frame.cat_range.start;
                                    match orientation {
                                        BarOrientation::Vertical => {
                                            let cx = BandScale::new(frame.cat_range.len(), 0.0, w)
                                                .center(local);
                                            ref_rules.push(RuleDrawCommand {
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
                                            let cy = BandScale::new(frame.cat_range.len(), 0.0, h)
                                                .center(local);
                                            ref_rules.push(RuleDrawCommand {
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

                        (style, true, x_ticks, y_ticks, hover_band, bars, ref_rules)
                    }
                };

                if !matches!(style.plot_bg, Fill::Solid(c) if c.alpha == 0) {
                    paint_cx.fill(size, style.plot_bg.clone());
                }
                paint_grid_and_axes(
                    paint_cx,
                    &style,
                    grid,
                    &x_ticks,
                    &y_ticks,
                    x_ax.visible,
                    y_ax.visible,
                )?;
                if !has_data {
                    return Ok(());
                }
                if let Some((origin, rect_size, fill)) = hover_band {
                    paint_cx.fill_rect(origin, rect_size, fill)?;
                }
                paint_cx.with_clip(Origin::default(), size, |clipped| {
                    for bar in bars {
                        clipped.fill_rounded_rect(bar.origin, bar.size, bar.radii, bar.color)?;
                    }
                    Ok(())
                })?;
                for rule in ref_rules {
                    draw_rule_line(paint_cx, rule.a, rule.b, rule.color, px(1.25), rule.dash)?;
                }
                Ok(())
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
                text(self.empty_label)
                    .text_size(px(13.0))
                    .text_color(Property::from_signal(style_sig, |s| s.tick_color)),
            );

        let on_hover = self.on_hover;
        let last_emitted_cat: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let emit_hover: BarHoverEmitter = {
            let cats = Rc::clone(&cats_rc);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let last_emitted = Rc::clone(&last_emitted_cat);
            let on_hover = on_hover.clone();
            let viewport = viewport.clone();
            Rc::new(
                move |cx: &mut Context<'_>, next_cat: Option<usize>, bounds: Size| -> Result<()> {
                    cx.set(plot_size_sig, bounds)?;
                    if *cx.read(hovered_cat)? != next_cat {
                        cx.set(hovered_cat, next_cat)?;
                    }
                    if let Some(cb) = &on_hover
                        && *last_emitted.borrow() != next_cat
                    {
                        *last_emitted.borrow_mut() = next_cat;
                        if let Some(cat_idx) = next_cat {
                            let hit = {
                                let mask = *cx.read(hidden_mask)?;
                                let style = cx.read(style_sig)?.clone();
                                let spec = BarFrameSpec {
                                    orientation,
                                    layout,
                                    x_axis: &x_ax,
                                    y_axis: &y_ax,
                                };
                                let frame =
                                    resolve_bar_frame(&cats, &series, cx, mask, spec, &viewport)?;
                                build_bar_hit(&frame, &series, &style, spec, mask, cat_idx, bounds)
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

        let pick_cat_at_pos =
            move |pos: Origin, bounds: Size, frame: &ResolvedBarFrame<'_>| -> Option<usize> {
                if !frame.has_data {
                    return None;
                }
                let vis = frame.cat_range.len();
                let local_idx = match orientation {
                    BarOrientation::Vertical => {
                        BandScale::new(vis, 0.0, bounds.width.get()).index_at_px(pos.x.get())?
                    }
                    BarOrientation::Horizontal => {
                        BandScale::new(vis, 0.0, bounds.height.get()).index_at_px(pos.y.get())?
                    }
                };
                Some(frame.cat_range.start + local_idx)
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
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |v, cx| cx.set(focus_visible, v))
            .cursor(Property::from_signal(cursor_sig, |&c| c))
            .child(paint_canvas)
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
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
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
                        let frame = resolve_bar_frame(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                            },
                            &viewport,
                        )?;
                        pick_cat_at_pos(hover.position, hover.size, &frame)
                    };
                    emit(cx, cat, hover.size)
                }
            })
            .on_pointer_down({
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
                let emit = Rc::clone(&emit_hover);
                let viewport = viewport.clone();
                move |event, cx| {
                    if !event.is_primary_action() {
                        return Ok(());
                    }
                    cx.focus(focus)?;
                    let bounds = event.bounds().size;
                    let pos = event.sample.position;
                    if zoomable && viewport.record_click_is_double(Instant::now(), pos) {
                        viewport.reset(cx)?;
                        return emit(cx, None, bounds);
                    }
                    let (zoomed, cat) = {
                        let mask = *cx.read(hidden_mask)?;
                        let frame = resolve_bar_frame(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                            },
                            &viewport,
                        )?;
                        let zoomed = viewport.zoom_level(cx, frame.full_cat_domain)? > 1.001;
                        let cat = if !pannable || !zoomed {
                            pick_cat_at_pos(pos, bounds, &frame)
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
                    }
                    Ok(())
                }
            })
            .on_pointer_move({
                let cats = Rc::clone(&cats_rc);
                let series = Rc::clone(&series_rc);
                let x_ax = Rc::clone(&x_axis_rc);
                let y_ax = Rc::clone(&y_axis_rc);
                let emit = Rc::clone(&emit_hover);
                let viewport = viewport.clone();
                move |event, cx| {
                    let axis_pos = match orientation {
                        BarOrientation::Vertical => event.sample.position.x.get(),
                        BarOrientation::Horizontal => event.sample.position.y.get(),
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
                        let frame = resolve_bar_frame(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                            },
                            &viewport,
                        )?;
                        let zoomed = viewport.zoom_level(cx, frame.full_cat_domain)? > 1.001;
                        let cat = if !(pannable && zoomed) {
                            pick_cat_at_pos(event.sample.position, bounds, &frame)
                        } else {
                            None
                        };
                        (zoomed, frame.full_cat_domain, cat)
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
                        let frame = resolve_bar_frame(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                            },
                            &viewport,
                        )?;
                        if !frame.has_data {
                            return Ok(());
                        }
                        frame.full_cat_domain
                    };
                    let bounds = event.pointer.bounds().size;
                    cx.set(plot_size_sig, bounds)?;
                    let (pos, span) = match orientation {
                        BarOrientation::Vertical => (
                            event.pointer.sample.position.x.get(),
                            bounds.width.get().max(1.0),
                        ),
                        BarOrientation::Horizontal => (
                            event.pointer.sample.position.y.get(),
                            bounds.height.get().max(1.0),
                        ),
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
                        Zoom(f64, NumericDomain),
                        Reset,
                    }
                    let op = {
                        let mask = *cx.read(hidden_mask)?;
                        let cur = *cx.read(hovered_cat)?;
                        let frame = resolve_bar_frame(
                            &cats,
                            &series,
                            cx,
                            mask,
                            BarFrameSpec {
                                orientation,
                                layout,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                            },
                            &viewport,
                        )?;
                        if !frame.has_data {
                            KeyOp::None
                        } else {
                            let min_i = frame.cat_range.start;
                            let max_i = frame.cat_range.end - 1;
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
                                Key::Character('+' | '=') if zoomable => {
                                    KeyOp::Zoom(1.35, frame.full_cat_domain)
                                }
                                Key::Character('-' | '_') if zoomable => {
                                    KeyOp::Zoom(1.0 / 1.35, frame.full_cat_domain)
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
            Some(build_legend_bar(legend_items, hidden_mask, style_sig))
        };
        let y_strip = y_axis_rc
            .visible
            .then(|| build_y_axis_strip(y_ticks_sig, style_sig));
        let x_strip = x_axis_rc
            .visible
            .then(|| build_x_axis_strip(x_ticks_sig, style_sig, y_axis_rc.visible));

        assemble_chart_shell(
            self.height,
            style_sig,
            legend_bar,
            self.legend,
            y_strip,
            plot_area,
            x_strip,
            self.accessible_label,
            self.user_style,
            self.decorator,
            cx,
        )
    }
}
