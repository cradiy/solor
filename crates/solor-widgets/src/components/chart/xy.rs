//! Shared XY coordinate plotting, caching, downsampling, and interaction controller
//! powering [`super::LineChart`] and [`super::AreaChart`].
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    AnyElement, Fill, Instant, Length, LineCap, Rgba, SharedString, Signal, Stroke,
    StyleRefinement, Styled, color_stop, div, gradient_bottom_to_top,
    keyboard::{Key, KeyState, NamedKey},
    layout::{Origin, Size},
    px,
    style::{Cursor, Property},
    text,
};

use super::{
    data::{ChartPoint, ChartReadContext, ChartReferenceLine, ChartSeries, CurveMode},
    downsample::{
        build_polyline_points, is_sorted_by_x, lttb_downsample, split_finite_runs,
        visible_slice_indices,
    },
    frame::{
        AxisTickLabel, ChartAxisConfig, ChartDecorator, ChartGridConfig, ChartHit, ChartHitEntry,
        ChartHoverCallback, ChartLegendPosition, ChartStyleHook, LegendItemSpec,
        TooltipRenderModel, assemble_chart_shell, bind_focus_outline, build_legend_bar,
        build_tooltip_card, build_x_axis_strip, build_y_axis_strip, compute_tooltip_model,
        paint_crosshair, paint_grid_and_axes, paint_reference_lines,
    },
    scale::{LinearScale, NumericDomain, format_tick_value, nice_ticks},
    viewport::ChartViewportState,
};
use crate::appearance::{
    ChartSpec, ChartStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, color_with_alpha,
    resolve_widget_theme,
};
use solor::Context;

/// Stacking behavior for multi-series [`super::AreaChart`] plots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AreaStackMode {
    /// Draws each series independently down to the chart baseline with translucent gradient fill.
    #[default]
    None,
    /// Accumulates visible series cumulatively on top of previous series.
    Stacked,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum XyPlotKind {
    Line {
        show_dots: bool,
    },
    Area {
        stack_mode: AreaStackMode,
        default_fill_opacity: f32,
    },
}

pub(crate) struct XyChartConfig {
    pub kind: XyPlotKind,
    pub series: Vec<ChartSeries>,
    pub curve: CurveMode,
    pub max_render_points: usize,
    pub x_axis: ChartAxisConfig,
    pub y_axis: ChartAxisConfig,
    pub grid: ChartGridConfig,
    pub legend: ChartLegendPosition,
    pub tooltip: bool,
    pub reference_lines: Vec<ChartReferenceLine>,
    pub viewport: Option<ChartViewportState>,
    pub zoomable: bool,
    pub pannable: bool,
    pub height: Length,
    pub empty_label: SharedString,
    pub accessible_label: SharedString,
    pub on_hover: Option<ChartHoverCallback>,
    pub variant: Option<String>,
    pub theme: Option<WidgetThemeRuntime>,
    pub user_style: StyleRefinement,
    pub style_hook: Option<ChartStyleHook>,
    pub decorator: Option<ChartDecorator>,
}

#[derive(Clone, PartialEq, Eq)]
struct XyCacheKey {
    revisions: Vec<u64>,
    x_min_bits: u64,
    x_max_bits: u64,
    y_min_bits: u64,
    y_max_bits: u64,
    width_bits: u32,
    height_bits: u32,
    hidden_mask: u64,
    series_colors: Vec<Rgba>,
    dot_stroke_color: Rgba,
}

struct BuiltAreaPolygon {
    points: Rc<[Origin]>,
    fill: Fill,
}

struct BuiltStrokeRun {
    points: Rc<[Origin]>,
    stroke: Stroke,
    color: Rgba,
}

#[derive(Default)]
struct XyGeometryCache {
    key: Option<XyCacheKey>,
    areas: Vec<BuiltAreaPolygon>,
    strokes: Vec<BuiltStrokeRun>,
    dots: Vec<(Origin, Rgba)>,
}

struct ResolvedXyFrame<'a> {
    slices: Vec<(usize, &'a [ChartPoint], u64)>,
    full_x: NumericDomain,
    eff_x: NumericDomain,
    y_domain: NumericDomain,
    revisions: Vec<u64>,
    has_data: bool,
}

fn is_hidden(mask: u64, index: usize) -> bool {
    index < 64 && (mask & (1_u64 << index)) != 0
}

fn resolve_full_x_domain(
    raw_series: &[(&[ChartPoint], u64)],
    hidden_mask: u64,
    x_axis: &ChartAxisConfig,
) -> Option<NumericDomain> {
    let any_visible = raw_series
        .iter()
        .enumerate()
        .any(|(i, (pts, _))| !is_hidden(hidden_mask, i) && !pts.is_empty());

    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut found = false;
    for (idx, (pts, _)) in raw_series.iter().enumerate() {
        if any_visible && is_hidden(hidden_mask, idx) {
            continue;
        }
        for pt in *pts {
            if pt.x.is_finite() {
                min = min.min(pt.x);
                max = max.max(pt.x);
                found = true;
            }
        }
    }
    let mut domain = if found {
        NumericDomain { min, max }
    } else if let (Some(a), Some(b)) = (x_axis.min, x_axis.max) {
        NumericDomain::new(a, b)?
    } else {
        return None;
    };
    if let Some(a) = x_axis.min
        && a.is_finite()
    {
        domain.min = a;
    }
    if let Some(b) = x_axis.max
        && b.is_finite()
    {
        domain.max = b;
    }
    Some(NumericDomain::new(domain.min, domain.max)?.normalize())
}

fn resolve_xy_frame<'a>(
    series_list: &'a [ChartSeries],
    cx: &'a impl ChartReadContext,
    hidden_mask: u64,
    x_axis: &ChartAxisConfig,
    y_axis: &ChartAxisConfig,
    viewport: &ChartViewportState,
    kind: XyPlotKind,
) -> Result<ResolvedXyFrame<'a>> {
    let mut raw_series = Vec::with_capacity(series_list.len());
    let mut revisions = Vec::with_capacity(series_list.len());
    for s in series_list {
        let (pts, rev) = s.data.read(cx)?;
        raw_series.push((pts, rev));
        revisions.push(rev);
    }

    let Some(full_x) = resolve_full_x_domain(&raw_series, hidden_mask, x_axis) else {
        let fallback = NumericDomain { min: 0.0, max: 1.0 };
        return Ok(ResolvedXyFrame {
            slices: Vec::new(),
            full_x: fallback,
            eff_x: fallback,
            y_domain: fallback,
            revisions,
            has_data: false,
        });
    };

    let eff_x = viewport.effective_x_domain(cx, full_x)?;
    let any_visible = raw_series
        .iter()
        .enumerate()
        .any(|(i, (pts, _))| !is_hidden(hidden_mask, i) && !pts.is_empty());

    let mut slices = Vec::with_capacity(series_list.len());
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut has_finite_y = false;

    for (idx, (pts, rev)) in raw_series.iter().enumerate() {
        let range = visible_slice_indices(pts, eff_x.min, eff_x.max);
        let slice = &pts[range];
        slices.push((idx, slice, *rev));
        if any_visible && is_hidden(hidden_mask, idx) {
            continue;
        }
        for pt in slice {
            if pt.y.is_finite() {
                y_min = y_min.min(pt.y);
                y_max = y_max.max(pt.y);
                has_finite_y = true;
            }
        }
    }

    // Stacked AreaChart accumulates visible series heights on the reference grid.
    if let XyPlotKind::Area {
        stack_mode: AreaStackMode::Stacked,
        ..
    } = kind
        && has_finite_y
        && let Some((_, ref_slice, _)) = slices
            .iter()
            .find(|(idx, s, _)| !is_hidden(hidden_mask, *idx) && !s.is_empty())
    {
        let grid_pts = lttb_downsample(ref_slice, 256);
        let mut max_sum = 0.0_f64;
        for pt in &grid_pts {
            if !pt.x.is_finite() {
                continue;
            }
            let mut sum = 0.0_f64;
            for (idx, slice, _) in &slices {
                if !is_hidden(hidden_mask, *idx)
                    && let Some(val) = sample_y_at_x(slice, pt.x)
                {
                    sum += val.max(0.0);
                }
            }
            max_sum = max_sum.max(sum);
        }
        y_min = 0.0;
        y_max = max_sum.max(1e-6);
    }

    let mut y_domain = if has_finite_y {
        let mut dom = NumericDomain {
            min: y_min,
            max: y_max,
        };
        if y_axis.include_zero
            || matches!(
                kind,
                XyPlotKind::Area {
                    stack_mode: AreaStackMode::Stacked,
                    ..
                }
            )
        {
            dom = dom.include_zero();
        }
        dom.padded(0.06)
    } else {
        NumericDomain { min: 0.0, max: 1.0 }
    };

    if let Some(min_o) = y_axis.min
        && min_o.is_finite()
    {
        y_domain.min = min_o;
    }
    if let Some(max_o) = y_axis.max
        && max_o.is_finite()
    {
        y_domain.max = max_o;
    }
    let y_domain = y_domain.normalize();

    Ok(ResolvedXyFrame {
        slices,
        full_x,
        eff_x,
        y_domain,
        revisions,
        has_data: has_finite_y,
    })
}

fn sample_y_at_x(points: &[ChartPoint], target_x: f64) -> Option<f64> {
    if points.is_empty() || !target_x.is_finite() {
        return None;
    }
    if !is_sorted_by_x(points) {
        let mut best: Option<(f64, f64)> = None;
        for pt in points {
            if pt.is_finite() {
                let d = (pt.x - target_x).abs();
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, pt.y));
                }
            }
        }
        return best.map(|(_, y)| y);
    }

    let idx = points.partition_point(|p| p.x < target_x);
    if idx < points.len() && (points[idx].x - target_x).abs() <= 1e-9 {
        return points[idx].y.is_finite().then_some(points[idx].y);
    }
    if idx == 0 {
        let first = points[0];
        return ((first.x - target_x).abs() <= 1e-9 && first.y.is_finite()).then_some(first.y);
    }
    if idx >= points.len() {
        let last = points[points.len() - 1];
        return ((last.x - target_x).abs() <= 1e-9 && last.y.is_finite()).then_some(last.y);
    }
    let left = points[idx - 1];
    let right = points[idx];
    if !left.is_finite() || !right.is_finite() {
        return None;
    }
    let span = right.x - left.x;
    if span.abs() <= 1e-9 {
        return Some(left.y);
    }
    let t = (target_x - left.x) / span;
    Some(left.y + t * (right.y - left.y))
}

fn format_axis_val(axis: &ChartAxisConfig, value: f64, step: f64) -> SharedString {
    if let Some(fmt) = &axis.formatter {
        fmt(value)
    } else {
        format_tick_value(value, step)
    }
}

fn make_gradient_fill(color: Rgba, top_alpha: f32) -> Fill {
    let top = color_with_alpha(color, top_alpha);
    let bottom = color_with_alpha(color, (top_alpha * 0.12).min(0.05));
    let gradient = gradient_bottom_to_top([color_stop(bottom, 0.0), color_stop(top, 1.0)])
        .expect("valid gradient stops");
    Fill::Gradient(gradient)
}

#[derive(Clone, Copy)]
struct XyEvalSpec<'a> {
    kind: XyPlotKind,
    curve: CurveMode,
    max_render_points: usize,
    x_axis: &'a ChartAxisConfig,
    y_axis: &'a ChartAxisConfig,
}

type XyHoverEmitter = Rc<dyn Fn(&mut Context<'_>, Option<f64>, Size) -> Result<()>>;

fn rebuild_geometry_cache(
    cache: &mut XyGeometryCache,
    key: XyCacheKey,
    frame: &ResolvedXyFrame<'_>,
    series_list: &[ChartSeries],
    style: &ChartStyle,
    spec: XyEvalSpec<'_>,
    size: Size,
) {
    let hidden_mask = key.hidden_mask;
    let XyEvalSpec {
        kind,
        curve,
        max_render_points,
        ..
    } = spec;
    cache.areas.clear();
    cache.strokes.clear();
    cache.dots.clear();
    cache.key = Some(key);

    let w = size.width.get();
    let h = size.height.get();
    if w < 1.0 || h < 1.0 || !frame.has_data {
        return;
    }

    let x_scale = LinearScale::new(frame.eff_x, 0.0, w);
    let y_scale = LinearScale::new(frame.y_domain, h, 0.0);
    let budget = max_render_points.max(16);

    if let XyPlotKind::Area {
        stack_mode: AreaStackMode::Stacked,
        default_fill_opacity,
    } = kind
    {
        let visible_slices: Vec<(usize, &[ChartPoint])> = frame
            .slices
            .iter()
            .filter(|(idx, s, _)| !is_hidden(hidden_mask, *idx) && !s.is_empty())
            .map(|(idx, s, _)| (*idx, *s))
            .collect();
        let Some((_, primary)) = visible_slices.first().copied() else {
            return;
        };
        let grid_pts = lttb_downsample(primary, budget);
        let finite_xs: Vec<f64> = grid_pts
            .into_iter()
            .filter(|p| p.is_finite())
            .map(|p| p.x)
            .collect();
        if finite_xs.len() < 2 {
            return;
        }

        let mut cumulative = vec![0.0_f64; finite_xs.len()];
        let mut prev_curve: Option<Rc<[Origin]>> = None;

        for (idx, slice) in visible_slices {
            let color = series_list[idx]
                .color
                .unwrap_or_else(|| style.series_color(idx));
            let stroke_width = series_list[idx].stroke_width.unwrap_or(px(2.0));
            let fill_alpha = series_list[idx]
                .fill_opacity
                .unwrap_or(default_fill_opacity);

            let mut upper_raw = Vec::with_capacity(finite_xs.len());
            for (k, &x_val) in finite_xs.iter().enumerate() {
                let add = sample_y_at_x(slice, x_val).unwrap_or(0.0).max(0.0);
                cumulative[k] += add;
                upper_raw.push(Origin {
                    x: px(x_scale.value_to_px(x_val)),
                    y: px(y_scale.value_to_px(cumulative[k])),
                });
            }
            let upper_curve = build_polyline_points(&upper_raw, curve);
            let lower_points: Rc<[Origin]> = match &prev_curve {
                Some(prev) => Rc::clone(prev),
                None => {
                    let base_y = px(y_scale.value_to_px(0.0).clamp(0.0, h));
                    Rc::from([
                        Origin {
                            x: upper_curve[0].x,
                            y: base_y,
                        },
                        Origin {
                            x: upper_curve[upper_curve.len() - 1].x,
                            y: base_y,
                        },
                    ])
                }
            };

            let mut poly = Vec::with_capacity(upper_curve.len() + lower_points.len());
            poly.extend_from_slice(&upper_curve);
            poly.extend(lower_points.iter().rev().copied());
            cache.areas.push(BuiltAreaPolygon {
                points: Rc::from(poly),
                fill: make_gradient_fill(color, fill_alpha),
            });

            let mut stroke = Stroke::new(stroke_width).with_cap(LineCap::Round);
            if let Some(dash) = series_list[idx].dash {
                stroke = stroke.with_cap(LineCap::Butt).with_dash(dash);
            }
            cache.strokes.push(BuiltStrokeRun {
                points: Rc::clone(&upper_curve),
                stroke,
                color,
            });
            prev_curve = Some(upper_curve);
        }
        return;
    }

    let baseline_val = if frame.y_domain.min <= 0.0 && frame.y_domain.max >= 0.0 {
        0.0
    } else {
        frame.y_domain.min
    };
    let baseline_y = px(y_scale.value_to_px(baseline_val).clamp(0.0, h));

    for (idx, slice, _) in &frame.slices {
        if is_hidden(hidden_mask, *idx) || slice.is_empty() {
            continue;
        }
        let series = &series_list[*idx];
        let color = series.color.unwrap_or_else(|| style.series_color(*idx));
        let stroke_width = series.stroke_width.unwrap_or(px(2.25));
        let downsampled = lttb_downsample(slice, budget);
        let runs = split_finite_runs(&downsampled);

        for run in runs {
            if run.is_empty() {
                continue;
            }
            let raw_origins: Vec<Origin> = run
                .iter()
                .map(|pt| Origin {
                    x: px(x_scale.value_to_px(pt.x)),
                    y: px(y_scale.value_to_px(pt.y)),
                })
                .collect();

            let draw_dots = match kind {
                XyPlotKind::Line { show_dots } => series.show_dots.unwrap_or(show_dots),
                XyPlotKind::Area { .. } => series.show_dots.unwrap_or(false),
            };
            if draw_dots && downsampled.len() <= 72 {
                for &origin in &raw_origins {
                    cache.dots.push((origin, color));
                }
            }

            if raw_origins.len() == 1 {
                cache.dots.push((raw_origins[0], color));
                continue;
            }

            let poly_points = build_polyline_points(&raw_origins, curve);
            if let XyPlotKind::Area {
                stack_mode: AreaStackMode::None,
                default_fill_opacity,
            } = kind
                && poly_points.len() >= 2
            {
                let fill_alpha = series.fill_opacity.unwrap_or(default_fill_opacity);
                let mut area_poly = Vec::with_capacity(poly_points.len() + 2);
                area_poly.extend_from_slice(&poly_points);
                area_poly.push(Origin {
                    x: poly_points[poly_points.len() - 1].x,
                    y: baseline_y,
                });
                area_poly.push(Origin {
                    x: poly_points[0].x,
                    y: baseline_y,
                });
                cache.areas.push(BuiltAreaPolygon {
                    points: Rc::from(area_poly),
                    fill: make_gradient_fill(color, fill_alpha),
                });
            }

            let mut stroke = Stroke::new(stroke_width).with_cap(LineCap::Round);
            if let Some(dash) = series.dash {
                stroke = stroke.with_cap(LineCap::Butt).with_dash(dash);
            }
            cache.strokes.push(BuiltStrokeRun {
                points: poly_points,
                stroke,
                color,
            });
        }
    }
}

fn find_nearest_x_in_slices(slices: &[&(usize, &[ChartPoint], u64)], target_x: f64) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for &(_, slice, _) in slices {
        if slice.is_empty() {
            continue;
        }
        if is_sorted_by_x(slice) {
            let pos = slice.partition_point(|p| p.x < target_x);
            for cand_idx in [pos.saturating_sub(1), pos] {
                if let Some(pt) = slice.get(cand_idx)
                    && pt.is_finite()
                {
                    let dist = (pt.x - target_x).abs();
                    if best.is_none_or(|(bd, _)| dist < bd) {
                        best = Some((dist, pt.x));
                    }
                }
            }
        } else {
            for pt in slice.iter() {
                if pt.is_finite() {
                    let dist = (pt.x - target_x).abs();
                    if best.is_none_or(|(bd, _)| dist < bd) {
                        best = Some((dist, pt.x));
                    }
                }
            }
        }
    }
    best.map(|(_, x)| x)
}

fn build_hit_at_x(
    frame: &ResolvedXyFrame<'_>,
    series_list: &[ChartSeries],
    style: &ChartStyle,
    spec: XyEvalSpec<'_>,
    hidden_mask: u64,
    snap_x: f64,
    plot_size: Size,
) -> Option<ChartHit> {
    let XyEvalSpec {
        kind,
        x_axis,
        y_axis,
        ..
    } = spec;
    let w = plot_size.width.get();
    let h = plot_size.height.get();
    if w < 1.0 || h < 1.0 || !snap_x.is_finite() {
        return None;
    }
    let x_scale = LinearScale::new(frame.eff_x, 0.0, w);
    let y_scale = LinearScale::new(frame.y_domain, h, 0.0);
    let x_px = x_scale.value_to_px(snap_x);
    let x_fraction = (x_px / w).clamp(0.0, 1.0);

    let y_step = frame.y_domain.span() / (y_axis.tick_count.max(2) as f64);
    let x_step = frame.eff_x.span() / (x_axis.tick_count.max(2) as f64);

    let mut entries = Vec::new();
    let mut cumulative_y = 0.0_f64;
    let is_stacked = matches!(
        kind,
        XyPlotKind::Area {
            stack_mode: AreaStackMode::Stacked,
            ..
        }
    );

    for (idx, slice, _) in &frame.slices {
        if is_hidden(hidden_mask, *idx) {
            continue;
        }
        let Some(val) = sample_y_at_x(slice, snap_x) else {
            continue;
        };
        let plotted_y = if is_stacked {
            cumulative_y += val.max(0.0);
            cumulative_y
        } else {
            val
        };
        let y_px = y_scale.value_to_px(plotted_y).clamp(0.0, h);
        let color = series_list[*idx]
            .color
            .unwrap_or_else(|| style.series_color(*idx));
        entries.push(ChartHitEntry {
            series_index: *idx,
            name: series_list[*idx].name.clone(),
            color,
            value: val,
            formatted_value: format_axis_val(y_axis, val, y_step),
            y_px,
        });
    }

    if entries.is_empty() {
        return None;
    }

    let anchor_y_px = entries.iter().map(|e| e.y_px).sum::<f32>() / entries.len() as f32;
    Some(ChartHit {
        x: snap_x,
        x_label: format_axis_val(x_axis, snap_x, x_step),
        x_fraction,
        y_fraction: (anchor_y_px / h).clamp(0.0, 1.0),
        x_px,
        y_px: anchor_y_px,
        entries,
    })
}

fn step_snap_x(
    frame: &ResolvedXyFrame<'_>,
    hidden_mask: u64,
    current_x: Option<f64>,
    step_delta: isize,
) -> Option<f64> {
    let primary = frame
        .slices
        .iter()
        .find(|(idx, s, _)| !is_hidden(hidden_mask, *idx) && !s.is_empty())
        .map(|(_, s, _)| *s)?;
    let finite_xs: Vec<f64> = primary
        .iter()
        .filter(|p| p.is_finite())
        .map(|p| p.x)
        .collect();
    if finite_xs.is_empty() {
        return None;
    }
    let next_idx = match current_x {
        None => {
            if step_delta < 0 {
                finite_xs.len() - 1
            } else {
                0
            }
        }
        Some(cur) => {
            let pos = finite_xs.partition_point(|&x| x < cur);
            let cur_idx = pos.min(finite_xs.len() - 1);
            (cur_idx as isize + step_delta).clamp(0, (finite_xs.len() - 1) as isize) as usize
        }
    };
    Some(finite_xs[next_idx])
}

pub(crate) fn render_xy_chart(cfg: XyChartConfig, cx: &mut Context<'_>) -> AnyElement {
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
        .expect("chart style");

    let viewport = cfg.viewport.unwrap_or_else(|| ChartViewportState::new(cx));
    let hidden_mask = cx.signal(0_u64);
    let inspected_x: Signal<Option<f64>> = cx.signal(None);
    let plot_size_sig = cx.signal(Size {
        width: px(320.0),
        height: px(180.0),
    });
    let focus = solor::FocusHandle::new();
    let focus_visible = cx.signal(false);

    let series_rc = Rc::new(cfg.series);
    let x_axis_rc = Rc::new(cfg.x_axis);
    let y_axis_rc = Rc::new(cfg.y_axis);
    let refs_rc = Rc::new(cfg.reference_lines);
    let kind = cfg.kind;
    let curve = cfg.curve;
    let max_render_points = cfg.max_render_points;
    let grid = cfg.grid;
    let tooltip_enabled = cfg.tooltip;
    let zoomable = cfg.zoomable;
    let pannable = cfg.pannable;

    let series_meta: Vec<(SharedString, Rgba)> = {
        let s = cx.read(style_sig).expect("initial chart style");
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
            is_bar: matches!(kind, XyPlotKind::Area { .. }),
        })
        .collect();

    let y_ticks_sig: Signal<Vec<AxisTickLabel>> = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let frame = resolve_xy_frame(&series, r, mask, &x_ax, &y_ax, &viewport, kind)?;
            if !frame.has_data || !y_ax.visible {
                return Ok(Vec::new());
            }
            let ticks = nice_ticks(frame.y_domain.min, frame.y_domain.max, y_ax.tick_count);
            let step = if ticks.len() >= 2 {
                ticks[1] - ticks[0]
            } else {
                1.0
            };
            let span = frame.y_domain.span().max(f64::EPSILON);
            Ok(ticks
                .into_iter()
                .enumerate()
                .filter_map(|(i, v)| {
                    let frac = ((v - frame.y_domain.min) / span) as f32;
                    (-0.02..=1.02)
                        .contains(&frac)
                        .then(|| AxisTickLabel::new(i, format_axis_val(&y_ax, v, step), frac))
                })
                .collect())
        })
        .expect("chart y ticks")
    };

    let x_ticks_sig: Signal<Vec<AxisTickLabel>> = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let frame = resolve_xy_frame(&series, r, mask, &x_ax, &y_ax, &viewport, kind)?;
            if !frame.has_data || !x_ax.visible {
                return Ok(Vec::new());
            }
            let ticks = nice_ticks(frame.eff_x.min, frame.eff_x.max, x_ax.tick_count);
            let step = if ticks.len() >= 2 {
                ticks[1] - ticks[0]
            } else {
                1.0
            };
            let span = frame.eff_x.span().max(f64::EPSILON);
            Ok(ticks
                .into_iter()
                .enumerate()
                .filter_map(|(i, v)| {
                    let frac = ((v - frame.eff_x.min) / span) as f32;
                    (-0.02..=1.02)
                        .contains(&frac)
                        .then(|| AxisTickLabel::new(i, format_axis_val(&x_ax, v, step), frac))
                })
                .collect())
        })
        .expect("chart x ticks")
    };

    let empty_visible_sig = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let frame = resolve_xy_frame(&series, r, mask, &x_ax, &y_ax, &viewport, kind)?;
            Ok(!frame.has_data)
        })
        .expect("chart empty visibility")
    };

    let hit_sig: Signal<Option<ChartHit>> = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let Some(snap_x) = *r.read(inspected_x)? else {
                return Ok(None);
            };
            let mask = *r.read(hidden_mask)?;
            let size = *r.read(plot_size_sig)?;
            let style = r.read(style_sig)?;
            let frame = resolve_xy_frame(&series, r, mask, &x_ax, &y_ax, &viewport, kind)?;
            if !frame.has_data {
                return Ok(None);
            }
            Ok(build_hit_at_x(
                &frame,
                &series,
                style,
                XyEvalSpec {
                    kind,
                    curve,
                    max_render_points,
                    x_axis: &x_ax,
                    y_axis: &y_ax,
                },
                mask,
                snap_x,
                size,
            ))
        })
        .expect("chart hit")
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
        .expect("chart tooltip model");

    let active_ring = cx
        .derived(move |r| {
            if *r.read(focus_visible)? {
                Ok(r.read(style_sig)?.focus_ring)
            } else {
                Ok(crate::appearance::FocusRingStyle::NONE)
            }
        })
        .expect("chart focus ring");

    let geometry_cache = Rc::new(RefCell::new(XyGeometryCache::default()));
    let last_recorded_bounds = Rc::new(RefCell::new(Size {
        width: px(320.0),
        height: px(180.0),
    }));

    let paint_canvas = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let refs = Rc::clone(&refs_rc);
        let cache_rc = Rc::clone(&geometry_cache);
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

            let (style, has_data, x_scale, y_scale, x_tick_px, y_tick_px) = {
                let style = paint_cx.read(style_sig)?.clone();
                let mask = *paint_cx.read(hidden_mask)?;
                let frame =
                    resolve_xy_frame(&series, paint_cx, mask, &x_ax, &y_ax, &viewport, kind)?;
                let x_scale = LinearScale::new(frame.eff_x, 0.0, w);
                let y_scale = LinearScale::new(frame.y_domain, h, 0.0);

                let y_tick_px: Vec<f32> = if frame.has_data && grid.horizontal {
                    nice_ticks(frame.y_domain.min, frame.y_domain.max, y_ax.tick_count)
                        .into_iter()
                        .map(|v| y_scale.value_to_px(v))
                        .filter(|&y| y >= -1.0 && y <= h + 1.0)
                        .collect()
                } else {
                    Vec::new()
                };
                let x_tick_px: Vec<f32> = if frame.has_data && grid.vertical {
                    nice_ticks(frame.eff_x.min, frame.eff_x.max, x_ax.tick_count)
                        .into_iter()
                        .map(|v| x_scale.value_to_px(v))
                        .filter(|&x| x >= -1.0 && x <= w + 1.0)
                        .collect()
                } else {
                    Vec::new()
                };

                if frame.has_data {
                    let series_colors: Vec<Rgba> = (0..series.len())
                        .map(|i| series[i].color.unwrap_or_else(|| style.series_color(i)))
                        .collect();
                    let key = XyCacheKey {
                        revisions: frame.revisions.clone(),
                        x_min_bits: frame.eff_x.min.to_bits(),
                        x_max_bits: frame.eff_x.max.to_bits(),
                        y_min_bits: frame.y_domain.min.to_bits(),
                        y_max_bits: frame.y_domain.max.to_bits(),
                        width_bits: w.to_bits(),
                        height_bits: h.to_bits(),
                        hidden_mask: mask,
                        series_colors,
                        dot_stroke_color: style.dot_stroke_color,
                    };
                    let mut cache = cache_rc.borrow_mut();
                    if cache.key.as_ref() != Some(&key) {
                        rebuild_geometry_cache(
                            &mut cache,
                            key,
                            &frame,
                            &series,
                            &style,
                            XyEvalSpec {
                                kind,
                                curve,
                                max_render_points,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                            },
                            size,
                        );
                    }
                }
                (
                    style,
                    frame.has_data,
                    x_scale,
                    y_scale,
                    x_tick_px,
                    y_tick_px,
                )
            };

            if !matches!(style.plot_bg, Fill::Solid(c) if c.alpha == 0) {
                paint_cx.fill(size, style.plot_bg.clone());
            }
            paint_grid_and_axes(
                paint_cx,
                &style,
                grid,
                &x_tick_px,
                &y_tick_px,
                x_ax.visible,
                y_ax.visible,
            )?;

            if !has_data {
                return Ok(());
            }

            paint_reference_lines(paint_cx, &style, &refs, Some(x_scale), y_scale)?;

            {
                let cache = cache_rc.borrow();
                paint_cx.with_clip(Origin::default(), size, |clipped| {
                    for area in &cache.areas {
                        clipped.fill_polygon(Rc::clone(&area.points), area.fill.clone())?;
                    }
                    for run in &cache.strokes {
                        clipped.stroke_polyline(Rc::clone(&run.points), run.stroke, run.color)?;
                    }
                    for &(origin, color) in &cache.dots {
                        clipped.fill_circle(origin, px(4.0), style.dot_stroke_color)?;
                        clipped.fill_circle(origin, px(2.75), color)?;
                    }
                    Ok(())
                })?;
            }

            if let Some(hit) = paint_cx.read(hit_sig)?.clone() {
                paint_crosshair(paint_cx, &style, &hit, true)?;
            }
            Ok(())
        })
    };

    let empty_overlay = div()
        .absolute()
        .inset(px(0.0))
        .pointer_events(solor::style::PointerEvents::None)
        .visible_when(empty_visible_sig)
        .items_center()
        .justify_center()
        .child(
            text(cfg.empty_label)
                .text_size(px(13.0))
                .text_color(Property::from_signal(style_sig, |s| s.tick_color)),
        );

    let on_hover = cfg.on_hover;
    let last_emitted_x: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));
    let emit_hover: XyHoverEmitter = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let last_emitted = Rc::clone(&last_emitted_x);
        let on_hover = on_hover.clone();
        let viewport = viewport.clone();
        Rc::new(
            move |cx: &mut Context<'_>, next_x: Option<f64>, bounds: Size| -> Result<()> {
                cx.set(plot_size_sig, bounds)?;
                if *cx.read(inspected_x)? != next_x {
                    cx.set(inspected_x, next_x)?;
                }
                if let Some(cb) = &on_hover {
                    let changed = *last_emitted.borrow() != next_x;
                    if changed {
                        *last_emitted.borrow_mut() = next_x;
                        if let Some(x) = next_x {
                            let hit = {
                                let mask = *cx.read(hidden_mask)?;
                                let style = cx.read(style_sig)?.clone();
                                let frame = resolve_xy_frame(
                                    &series, cx, mask, &x_ax, &y_ax, &viewport, kind,
                                )?;
                                build_hit_at_x(
                                    &frame,
                                    &series,
                                    &style,
                                    XyEvalSpec {
                                        kind,
                                        curve,
                                        max_render_points,
                                        x_axis: &x_ax,
                                        y_axis: &y_ax,
                                    },
                                    mask,
                                    x,
                                    bounds,
                                )
                            };
                            cb(hit.as_ref(), cx)?;
                        } else {
                            cb(None, cx)?;
                        }
                    }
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
        .expect("chart cursor")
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

    // Interaction handlers
    plot_area = plot_area
        .on_hover_position({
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
                let bounds = hover.size;
                let w = bounds.width.get();
                if w < 1.0 {
                    return Ok(());
                }
                let snap = {
                    let mask = *cx.read(hidden_mask)?;
                    let frame = resolve_xy_frame(&series, cx, mask, &x_ax, &y_ax, &viewport, kind)?;
                    if !frame.has_data {
                        None
                    } else {
                        let x_scale = LinearScale::new(frame.eff_x, 0.0, w);
                        let target_x = x_scale.px_to_value(hover.position.x.get());
                        let visible_refs: Vec<&(usize, &[ChartPoint], u64)> = frame
                            .slices
                            .iter()
                            .filter(|(idx, s, _)| !is_hidden(mask, *idx) && !s.is_empty())
                            .collect();
                        find_nearest_x_in_slices(&visible_refs, target_x)
                    }
                };
                emit(cx, snap, bounds)
            }
        })
        .on_pointer_down({
            let emit = Rc::clone(&emit_hover);
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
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
                let w = bounds.width.get();
                let (has_data, zoomed, snap) = {
                    let mask = *cx.read(hidden_mask)?;
                    let frame = resolve_xy_frame(&series, cx, mask, &x_ax, &y_ax, &viewport, kind)?;
                    let zoomed = viewport.zoom_level(cx, frame.full_x)? > 1.001;
                    let snap = if w >= 1.0 && frame.has_data && (!pannable || !zoomed) {
                        let x_scale = LinearScale::new(frame.eff_x, 0.0, w);
                        let target_x = x_scale.px_to_value(pos.x.get());
                        let visible_refs: Vec<&(usize, &[ChartPoint], u64)> = frame
                            .slices
                            .iter()
                            .filter(|(idx, s, _)| !is_hidden(mask, *idx) && !s.is_empty())
                            .collect();
                        find_nearest_x_in_slices(&visible_refs, target_x)
                    } else {
                        None
                    };
                    (frame.has_data, zoomed, snap)
                };
                if pannable && zoomed {
                    viewport.begin_drag(event.pointer_id(), pos.x.get());
                    cx.capture_pointer();
                    return Ok(());
                }
                if w >= 1.0 && has_data {
                    viewport.begin_drag(event.pointer_id(), pos.x.get());
                    cx.capture_pointer();
                    emit(cx, snap, bounds)?;
                }
                Ok(())
            }
        })
        .on_pointer_move({
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let emit = Rc::clone(&emit_hover);
            let viewport = viewport.clone();
            move |event, cx| {
                let Some(dx) =
                    viewport.move_drag_dx(event.pointer_id(), event.sample.position.x.get())
                else {
                    return Ok(());
                };
                let bounds = event.bounds().size;
                let w = bounds.width.get();
                if w < 1.0 {
                    return Ok(());
                }
                let (has_data, zoomed, full_x, snap) = {
                    let mask = *cx.read(hidden_mask)?;
                    let frame = resolve_xy_frame(&series, cx, mask, &x_ax, &y_ax, &viewport, kind)?;
                    let zoomed = viewport.zoom_level(cx, frame.full_x)? > 1.001;
                    let snap = if frame.has_data && !(pannable && zoomed) {
                        let x_scale = LinearScale::new(frame.eff_x, 0.0, w);
                        let target_x = x_scale.px_to_value(event.sample.position.x.get());
                        let visible_refs: Vec<&(usize, &[ChartPoint], u64)> = frame
                            .slices
                            .iter()
                            .filter(|(idx, s, _)| !is_hidden(mask, *idx) && !s.is_empty())
                            .collect();
                        find_nearest_x_in_slices(&visible_refs, target_x)
                    } else {
                        None
                    };
                    (frame.has_data, zoomed, frame.full_x, snap)
                };
                if !has_data {
                    return Ok(());
                }
                if pannable && zoomed {
                    viewport.pan_by_fraction(cx, f64::from(-dx / w), full_x)?;
                } else {
                    emit(cx, snap, bounds)?;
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
                    let frame = resolve_xy_frame(&series, cx, mask, &x_ax, &y_ax, &viewport, kind)?;
                    if !frame.has_data {
                        return Ok(());
                    }
                    frame.full_x
                };
                let bounds = event.pointer.bounds().size;
                cx.set(plot_size_sig, bounds)?;
                let w = bounds.width.get().max(1.0);
                let anchor = (event.pointer.sample.position.x.get() / w).clamp(0.0, 1.0);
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
                    Inspect(Option<f64>),
                    Zoom(f64),
                    Reset,
                }
                let op = {
                    let mask = *cx.read(hidden_mask)?;
                    let cur = *cx.read(inspected_x)?;
                    let frame = resolve_xy_frame(&series, cx, mask, &x_ax, &y_ax, &viewport, kind)?;
                    if !frame.has_data {
                        KeyOp::None
                    } else {
                        match &event.key {
                            Key::Named(NamedKey::ArrowLeft) => {
                                KeyOp::Inspect(step_snap_x(&frame, mask, cur, -step))
                            }
                            Key::Named(NamedKey::ArrowRight) => {
                                KeyOp::Inspect(step_snap_x(&frame, mask, cur, step))
                            }
                            Key::Named(NamedKey::Home) => KeyOp::Inspect(
                                frame
                                    .slices
                                    .iter()
                                    .find(|(i, s, _)| !is_hidden(mask, *i) && !s.is_empty())
                                    .and_then(|(_, s, _)| {
                                        s.iter().find(|p| p.is_finite()).map(|p| p.x)
                                    }),
                            ),
                            Key::Named(NamedKey::End) => KeyOp::Inspect(
                                frame
                                    .slices
                                    .iter()
                                    .find(|(i, s, _)| !is_hidden(mask, *i) && !s.is_empty())
                                    .and_then(|(_, s, _)| {
                                        s.iter().rev().find(|p| p.is_finite()).map(|p| p.x)
                                    }),
                            ),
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
                            resolve_xy_frame(&series, cx, mask, &x_ax, &y_ax, &viewport, kind)?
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
