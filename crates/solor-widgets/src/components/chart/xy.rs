//! Shared XY coordinate plotting, caching, downsampling, and interaction controller
//! powering [`super::LineChart`] and [`super::AreaChart`].
use std::{cell::RefCell, ops::Range, rc::Rc};

use anyhow::Result;
use solor::{
    AnyElement, Context, Fill, Instant, Length, LineCap, Rgba, SharedString, Signal, Stroke,
    StyleRefinement, Styled, color_stop, div, gradient_bottom_to_top,
    keyboard::{Key, KeyState, NamedKey},
    layout::{Origin, Size},
    px,
    style::{Cursor, PointerEvents, Property},
};

use super::{
    data::{
        ChartPoint, ChartReadContext, ChartReferenceLine, ChartSeries, ChartYAxis, CurveMode,
        SeriesIndex,
    },
    downsample::{build_polyline_points, lttb_downsample_into, split_finite_runs},
    frame::{
        AxisTickLabel, ChartAxisConfig, ChartDecorator, ChartGridConfig, ChartHit, ChartHitEntry,
        ChartHoverCallback, ChartLayerPainter, ChartLegendItem, ChartLegendPosition,
        ChartLegendRenderer, ChartPaintArea, ChartSelectCallback, ChartSeriesVisibility,
        ChartStyleHook, ChartTooltipRenderer, PlotLabelItem, TooltipRenderModel,
        assemble_chart_shell, bind_focus_outline, build_empty_overlay, build_legend_element,
        build_plot_labels_overlay, build_right_y_axis_strip, build_tooltip_overlay,
        build_x_axis_strip, build_y_axis_strip, collect_xy_reference_labels, compute_tooltip_model,
        paint_crosshair, paint_grid_and_axes, paint_reference_lines, paint_right_y_baseline,
    },
    scale::{
        AxisScaleKind, NumericDomain, NumericScale, axis_ticks, format_tick_value, pad_axis_domain,
    },
    viewport::{ChartViewport, ChartViewportState},
};
use crate::appearance::{
    ChartSpec, ChartStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, color_with_alpha,
    resolve_widget_theme,
};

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
    pub secondary_y_axis: Option<ChartAxisConfig>,
    pub grid: ChartGridConfig,
    pub legend: ChartLegendPosition,
    pub tooltip: bool,
    pub reference_lines: Vec<ChartReferenceLine>,
    pub viewport: Option<ChartViewportState>,
    pub visibility: Option<ChartSeriesVisibility>,
    pub zoomable: bool,
    pub pannable: bool,
    pub height: Length,
    pub empty_label: SharedString,
    pub empty_content: Option<AnyElement>,
    pub accessible_label: SharedString,
    pub on_hover: Option<ChartHoverCallback>,
    pub on_select: Option<ChartSelectCallback>,
    pub underlay: Option<ChartLayerPainter>,
    pub overlay: Option<ChartLayerPainter>,
    pub tooltip_renderer: Option<ChartTooltipRenderer>,
    pub legend_renderer: Option<ChartLegendRenderer>,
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
    sec_y_min_bits: Option<u64>,
    sec_y_max_bits: Option<u64>,
    x_scale_kind: AxisScaleKind,
    y_scale_kind: AxisScaleKind,
    sec_y_scale_kind: Option<AxisScaleKind>,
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
    lttb_scratch: Vec<ChartPoint>,
    origins_scratch: Vec<Origin>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ViewportKey {
    x_min_bits: Option<u64>,
    x_max_bits: Option<u64>,
    min_zoom_bits: u64,
    max_zoom_bits: u64,
    follow_latest: bool,
}

impl From<ChartViewport> for ViewportKey {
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
struct XyFrameMeta {
    stamps: Rc<[u64]>,
    hidden_mask: u64,
    viewport_key: ViewportKey,
    ranges: Rc<[Range<usize>]>,
    has_nan: Rc<[bool]>,
    full_x: NumericDomain,
    eff_x: NumericDomain,
    y_domain: NumericDomain,
    secondary_y_domain: Option<NumericDomain>,
    has_data: bool,
}

struct XySharedCache {
    series_indexes: Vec<Option<(u64, SeriesIndex)>>,
    last_meta: Option<XyFrameMeta>,
    meta_lttb_scratch: Vec<ChartPoint>,
    meta_sum_scratch: Vec<f64>,
}

impl XySharedCache {
    fn new(series_count: usize) -> Self {
        Self {
            series_indexes: vec![None; series_count],
            last_meta: None,
            meta_lttb_scratch: Vec::with_capacity(256),
            meta_sum_scratch: Vec::with_capacity(256),
        }
    }

    fn with_series_slice<R>(
        &mut self,
        idx: usize,
        series: &ChartSeries,
        cx: &impl ChartReadContext,
        f: impl FnOnce(&[ChartPoint], &SeriesIndex, &[ChartPoint], usize, u64) -> R,
    ) -> Result<R> {
        let slot = &mut self.series_indexes[idx];
        series.data.with_data(cx, |active, stream_opt, stamp| {
            if let Some((stream_idx, full_storage, active_offset)) = stream_opt {
                f(active, stream_idx, full_storage, active_offset, stamp)
            } else {
                let rebuild = slot.as_ref().is_none_or(|(s, _)| *s != stamp);
                if rebuild {
                    *slot = Some((stamp, SeriesIndex::build(active)));
                }
                let idx_ref = &slot.as_ref().expect("populated index").1;
                f(active, idx_ref, active, 0, stamp)
            }
        })
    }
}

fn is_hidden(mask: u64, index: usize) -> bool {
    index < 64 && (mask & (1_u64 << index)) != 0
}

#[derive(Clone, Copy)]
struct XyAxesSpec<'a> {
    x_axis: &'a ChartAxisConfig,
    y_axis: &'a ChartAxisConfig,
    secondary_y_axis: Option<&'a ChartAxisConfig>,
    kind: XyPlotKind,
}

fn resolve_xy_meta(
    series_list: &[ChartSeries],
    cx: &impl ChartReadContext,
    hidden_mask: u64,
    axes: XyAxesSpec<'_>,
    viewport: &ChartViewportState,
    shared: &Rc<RefCell<XySharedCache>>,
) -> Result<XyFrameMeta> {
    let XyAxesSpec {
        x_axis,
        y_axis,
        secondary_y_axis,
        kind,
    } = axes;
    let vp_snap = viewport.viewport(cx)?;
    let vp_key = ViewportKey::from(vp_snap);

    let mut stamps = Vec::with_capacity(series_list.len());
    for s in series_list {
        stamps.push(s.data.stamp(cx)?);
    }

    {
        let cache = shared.borrow();
        if let Some(meta) = &cache.last_meta
            && meta.hidden_mask == hidden_mask
            && meta.viewport_key == vp_key
            && meta.stamps.as_ref() == stamps.as_slice()
        {
            return Ok(meta.clone());
        }
    }

    let mut cache = shared.borrow_mut();

    // Pass 1: derive X domain and structural flags using O(1) index metadata.
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut all_x_min = f64::INFINITY;
    let mut all_x_max = f64::NEG_INFINITY;
    let mut any_visible = false;
    let mut has_nan = Vec::with_capacity(series_list.len());

    for (i, ser) in series_list.iter().enumerate() {
        let (len, has_fx, sx_min, sx_max, s_nan) =
            cache.with_series_slice(i, ser, cx, |active, idx, _, _, _| {
                (
                    active.len(),
                    idx.has_finite_x,
                    idx.x_min,
                    idx.x_max,
                    idx.has_nan,
                )
            })?;
        has_nan.push(s_nan);
        let visible = !is_hidden(hidden_mask, i);
        if visible && len > 0 {
            any_visible = true;
        }
        if has_fx {
            all_x_min = all_x_min.min(sx_min);
            all_x_max = all_x_max.max(sx_max);
            if visible {
                x_min = x_min.min(sx_min);
                x_max = x_max.max(sx_max);
            }
        }
    }
    if !any_visible {
        x_min = all_x_min;
        x_max = all_x_max;
    }

    let mut full_x = if x_min.is_finite() && x_max.is_finite() {
        NumericDomain {
            min: x_min,
            max: x_max,
        }
    } else if let (Some(a), Some(b)) = (x_axis.min, x_axis.max)
        && let Some(dom) = NumericDomain::new(a, b)
    {
        dom
    } else {
        let fallback = NumericDomain { min: 0.0, max: 1.0 };
        let meta = XyFrameMeta {
            stamps: Rc::from(stamps),
            hidden_mask,
            viewport_key: vp_key,
            ranges: Rc::from(vec![0..0; series_list.len()]),
            has_nan: Rc::from(has_nan),
            full_x: fallback,
            eff_x: fallback,
            y_domain: fallback,
            secondary_y_domain: None,
            has_data: false,
        };
        cache.last_meta = Some(meta.clone());
        return Ok(meta);
    };

    if let Some(a) = x_axis.min
        && a.is_finite()
    {
        full_x.min = a;
    }
    if let Some(b) = x_axis.max
        && b.is_finite()
    {
        full_x.max = b;
    }
    let mut full_x = full_x.normalize();
    if x_axis.scale == AxisScaleKind::Log {
        full_x.min = full_x.min.max(1e-9);
        if full_x.max <= full_x.min {
            full_x.max = full_x.min * 10.0;
        }
    }
    let eff_x = viewport.effective_x_domain(cx, full_x)?;

    // Pass 2: binary visible slices + O(N/256) block Y extrema (split primary vs secondary Y).
    let mut ranges = Vec::with_capacity(series_list.len());
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut has_finite_y = false;
    let mut sec_y_min = f64::INFINITY;
    let mut sec_y_max = f64::NEG_INFINITY;
    let mut has_sec_y = false;

    for (i, ser) in series_list.iter().enumerate() {
        let count_for_y = !any_visible || !is_hidden(hidden_mask, i);
        let (range, extrema) =
            cache.with_series_slice(i, ser, cx, |active, idx, full_storage, offset, _| {
                let r = idx.visible_range(active, eff_x.min, eff_x.max);
                let ex = if count_for_y {
                    idx.y_extrema_in_range(full_storage, offset, r.clone())
                } else {
                    None
                };
                (r, ex)
            })?;
        ranges.push(range);
        if let Some((lo, hi)) = extrema {
            match ser.y_axis {
                ChartYAxis::Primary => {
                    y_min = y_min.min(lo);
                    y_max = y_max.max(hi);
                    has_finite_y = true;
                }
                ChartYAxis::Secondary => {
                    sec_y_min = sec_y_min.min(lo);
                    sec_y_max = sec_y_max.max(hi);
                    has_sec_y = true;
                }
            }
        }
    }

    // Stacked AreaChart: compute upper cumulative sum over primary series via O(log N) indexed sampling.
    if let XyPlotKind::Area {
        stack_mode: AreaStackMode::Stacked,
        ..
    } = kind
        && has_finite_y
        && let Some(primary_idx) = (0..series_list.len()).find(|&i| {
            !is_hidden(hidden_mask, i)
                && series_list[i].y_axis == ChartYAxis::Primary
                && !ranges[i].is_empty()
        })
    {
        let primary_range = ranges[primary_idx].clone();
        let primary_has_nan = has_nan[primary_idx];
        let mut lttb_buf = std::mem::take(&mut cache.meta_lttb_scratch);
        let mut sum_buf = std::mem::take(&mut cache.meta_sum_scratch);
        lttb_buf.clear();
        sum_buf.clear();

        cache.with_series_slice(
            primary_idx,
            &series_list[primary_idx],
            cx,
            |active, _, _, _, _| {
                lttb_downsample_into(
                    &active[primary_range],
                    256,
                    Some(primary_has_nan),
                    &mut lttb_buf,
                );
            },
        )?;
        lttb_buf.retain(|pt| pt.x.is_finite());
        sum_buf.resize(lttb_buf.len(), 0.0);

        for (i, ser) in series_list.iter().enumerate() {
            if is_hidden(hidden_mask, i)
                || ser.y_axis != ChartYAxis::Primary
                || ranges[i].is_empty()
            {
                continue;
            }
            let r = ranges[i].clone();
            cache.with_series_slice(i, ser, cx, |active, idx, _, _, _| {
                let slice = &active[r];
                for (k, pt) in lttb_buf.iter().enumerate() {
                    if let Some(val) = idx.sample_y(slice, pt.x) {
                        sum_buf[k] += val.max(0.0);
                    }
                }
            })?;
        }

        let max_sum = sum_buf.iter().copied().fold(0.0_f64, f64::max);
        y_min = 0.0;
        y_max = max_sum.max(1e-6);

        cache.meta_lttb_scratch = lttb_buf;
        cache.meta_sum_scratch = sum_buf;
    }

    let y_domain = if has_finite_y {
        let include_zero = y_axis.include_zero
            || matches!(
                kind,
                XyPlotKind::Area {
                    stack_mode: AreaStackMode::Stacked,
                    ..
                }
            );
        pad_axis_domain(
            NumericDomain {
                min: y_min,
                max: y_max,
            },
            include_zero,
            y_axis.min,
            y_axis.max,
            y_axis.scale,
        )
    } else {
        let raw = if y_axis.scale == AxisScaleKind::Log {
            NumericDomain {
                min: 1.0,
                max: 100.0,
            }
        } else {
            NumericDomain { min: 0.0, max: 1.0 }
        };
        let mut dom = NumericDomain::new(
            y_axis.min.filter(|v| v.is_finite()).unwrap_or(raw.min),
            y_axis.max.filter(|v| v.is_finite()).unwrap_or(raw.max),
        )
        .unwrap_or(raw)
        .normalize();
        if y_axis.scale == AxisScaleKind::Log {
            dom = pad_axis_domain(dom, false, y_axis.min, y_axis.max, AxisScaleKind::Log);
        }
        dom
    };

    let secondary_y_domain = if secondary_y_axis.is_some()
        || series_list
            .iter()
            .any(|s| s.y_axis == ChartYAxis::Secondary)
    {
        let sec_kind = secondary_y_axis.map_or(AxisScaleKind::Linear, |a| a.scale);
        let sec_include_zero = secondary_y_axis.is_some_and(|a| a.include_zero);
        let sec_min_override = secondary_y_axis.and_then(|a| a.min);
        let sec_max_override = secondary_y_axis.and_then(|a| a.max);
        let dom = if has_sec_y {
            pad_axis_domain(
                NumericDomain {
                    min: sec_y_min,
                    max: sec_y_max,
                },
                sec_include_zero,
                sec_min_override,
                sec_max_override,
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
            pad_axis_domain(raw, false, sec_min_override, sec_max_override, sec_kind)
        };
        Some(dom)
    } else {
        None
    };

    let meta = XyFrameMeta {
        stamps: Rc::from(stamps),
        hidden_mask,
        viewport_key: vp_key,
        ranges: Rc::from(ranges),
        has_nan: Rc::from(has_nan),
        full_x,
        eff_x,
        y_domain,
        secondary_y_domain,
        has_data: has_finite_y || has_sec_y,
    };
    cache.last_meta = Some(meta.clone());
    Ok(meta)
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
    secondary_y_axis: Option<&'a ChartAxisConfig>,
}

type XyHoverEmitter = Rc<dyn Fn(&mut Context<'_>, Option<f64>, Size) -> Result<()>>;

fn rebuild_geometry_cache(
    cache: &mut XyGeometryCache,
    key: XyCacheKey,
    meta: &XyFrameMeta,
    series_list: &[ChartSeries],
    style: &ChartStyle,
    spec: XyEvalSpec<'_>,
    ctx_and_shared: (&impl ChartReadContext, &Rc<RefCell<XySharedCache>>),
) -> Result<()> {
    let hidden_mask = key.hidden_mask;
    let w = f32::from_bits(key.width_bits);
    let h = f32::from_bits(key.height_bits);
    let XyEvalSpec {
        kind,
        curve,
        max_render_points,
        x_axis,
        y_axis,
        secondary_y_axis,
    } = spec;
    cache.areas.clear();
    cache.strokes.clear();
    cache.dots.clear();
    cache.key = Some(key);

    if w < 1.0 || h < 1.0 || !meta.has_data {
        return Ok(());
    }

    let x_scale = NumericScale::new(meta.eff_x, 0.0, w, x_axis.scale);
    let primary_y_scale = NumericScale::new(meta.y_domain, h, 0.0, y_axis.scale);
    let sec_y_scale = meta.secondary_y_domain.map(|d| {
        NumericScale::new(
            d,
            h,
            0.0,
            secondary_y_axis.map_or(AxisScaleKind::Linear, |a| a.scale),
        )
    });
    let budget = max_render_points.max(16);
    let (cx, shared) = ctx_and_shared;
    let mut shared_ref = shared.borrow_mut();

    let is_stacked = matches!(
        kind,
        XyPlotKind::Area {
            stack_mode: AreaStackMode::Stacked,
            ..
        }
    );
    if let XyPlotKind::Area {
        stack_mode: AreaStackMode::Stacked,
        default_fill_opacity,
    } = kind
    {
        let visible_indices: Vec<usize> = (0..series_list.len())
            .filter(|&i| {
                !is_hidden(hidden_mask, i)
                    && series_list[i].y_axis == ChartYAxis::Primary
                    && !meta.ranges[i].is_empty()
            })
            .collect();
        if let Some(&primary_idx) = visible_indices.first() {
            let primary_range = meta.ranges[primary_idx].clone();
            let primary_nan = meta.has_nan[primary_idx];
            shared_ref.with_series_slice(
                primary_idx,
                &series_list[primary_idx],
                cx,
                |active, _, _, _, _| {
                    lttb_downsample_into(
                        &active[primary_range],
                        budget,
                        Some(primary_nan),
                        &mut cache.lttb_scratch,
                    );
                },
            )?;
            let finite_xs: Vec<f64> = cache
                .lttb_scratch
                .iter()
                .filter(|p| p.is_finite())
                .map(|p| p.x)
                .collect();
            if finite_xs.len() >= 2 {
                let mut cumulative = vec![0.0_f64; finite_xs.len()];
                let mut prev_curve: Option<Rc<[Origin]>> = None;

                for idx in visible_indices {
                    let color = series_list[idx]
                        .color
                        .unwrap_or_else(|| style.series_color(idx));
                    let stroke_width = series_list[idx].stroke_width.unwrap_or(px(2.0));
                    let fill_alpha = series_list[idx]
                        .fill_opacity
                        .unwrap_or(default_fill_opacity);
                    let range = meta.ranges[idx].clone();

                    cache.origins_scratch.clear();
                    shared_ref.with_series_slice(
                        idx,
                        &series_list[idx],
                        cx,
                        |active, s_idx, _, _, _| {
                            let slice = &active[range];
                            for (k, &x_val) in finite_xs.iter().enumerate() {
                                let add = s_idx.sample_y(slice, x_val).unwrap_or(0.0).max(0.0);
                                cumulative[k] += add;
                                cache.origins_scratch.push(Origin {
                                    x: px(x_scale.value_to_px(x_val)),
                                    y: px(primary_y_scale.value_to_px(cumulative[k])),
                                });
                            }
                        },
                    )?;
                    let upper_curve = build_polyline_points(&cache.origins_scratch, curve);
                    let lower_points: Rc<[Origin]> = match &prev_curve {
                        Some(prev) => Rc::clone(prev),
                        None => {
                            let base_val = if primary_y_scale.kind == AxisScaleKind::Linear {
                                0.0
                            } else {
                                primary_y_scale.domain.min
                            };
                            let base_y = px(primary_y_scale.value_to_px(base_val).clamp(0.0, h));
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
                        fill: series_list[idx]
                            .fill
                            .clone()
                            .unwrap_or_else(|| make_gradient_fill(color, fill_alpha)),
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
            }
        }
    }

    for (idx, series) in series_list.iter().enumerate() {
        let range = meta.ranges[idx].clone();
        if is_hidden(hidden_mask, idx)
            || range.is_empty()
            || (is_stacked && series.y_axis == ChartYAxis::Primary)
        {
            continue;
        }
        let y_scale = if series.y_axis == ChartYAxis::Secondary {
            sec_y_scale.unwrap_or(primary_y_scale)
        } else {
            primary_y_scale
        };
        let baseline_val = if y_scale.kind == AxisScaleKind::Linear
            && y_scale.domain.min <= 0.0
            && y_scale.domain.max >= 0.0
        {
            0.0
        } else {
            y_scale.domain.min
        };
        let baseline_y = px(y_scale.value_to_px(baseline_val).clamp(0.0, h));
        let color = series.color.unwrap_or_else(|| style.series_color(idx));
        let stroke_width = series.stroke_width.unwrap_or(px(2.25));
        let has_nan = meta.has_nan[idx];
        shared_ref.with_series_slice(idx, series, cx, |active, _, _, _, _| {
            lttb_downsample_into(
                &active[range],
                budget,
                Some(has_nan),
                &mut cache.lttb_scratch,
            );
        })?;

        let downsampled_len = cache.lttb_scratch.len();
        let draw_dots = match kind {
            XyPlotKind::Line { show_dots } => series.show_dots.unwrap_or(show_dots),
            XyPlotKind::Area { .. } => series.show_dots.unwrap_or(false),
        };

        if !has_nan {
            cache.origins_scratch.clear();
            cache
                .origins_scratch
                .extend(cache.lttb_scratch.iter().map(|pt| Origin {
                    x: px(x_scale.value_to_px(pt.x)),
                    y: px(y_scale.value_to_px(pt.y)),
                }));
            if draw_dots && downsampled_len <= 72 {
                for &origin in &cache.origins_scratch {
                    cache.dots.push((origin, color));
                }
            }
            if cache.origins_scratch.len() == 1 {
                cache.dots.push((cache.origins_scratch[0], color));
                continue;
            }
            if cache.origins_scratch.len() >= 2 {
                let poly_points = build_polyline_points(&cache.origins_scratch, curve);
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
                        fill: series
                            .fill
                            .clone()
                            .unwrap_or_else(|| make_gradient_fill(color, fill_alpha)),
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
        } else {
            let runs = split_finite_runs(&cache.lttb_scratch);
            for run in runs {
                if run.is_empty() {
                    continue;
                }
                cache.origins_scratch.clear();
                cache.origins_scratch.extend(run.iter().map(|pt| Origin {
                    x: px(x_scale.value_to_px(pt.x)),
                    y: px(y_scale.value_to_px(pt.y)),
                }));
                if draw_dots && downsampled_len <= 72 {
                    for &origin in &cache.origins_scratch {
                        cache.dots.push((origin, color));
                    }
                }
                if cache.origins_scratch.len() == 1 {
                    cache.dots.push((cache.origins_scratch[0], color));
                    continue;
                }
                let poly_points = build_polyline_points(&cache.origins_scratch, curve);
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
                        fill: series
                            .fill
                            .clone()
                            .unwrap_or_else(|| make_gradient_fill(color, fill_alpha)),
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
    Ok(())
}

fn find_nearest_x(
    series_list: &[ChartSeries],
    meta: &XyFrameMeta,
    hidden_mask: u64,
    target_x: f64,
    cx: &impl ChartReadContext,
    shared: &Rc<RefCell<XySharedCache>>,
) -> Result<Option<f64>> {
    let mut best: Option<(f64, f64)> = None;
    let mut cache = shared.borrow_mut();
    for (idx, ser) in series_list.iter().enumerate() {
        let range = meta.ranges[idx].clone();
        if is_hidden(hidden_mask, idx) || range.is_empty() {
            continue;
        }
        let cand = cache.with_series_slice(idx, ser, cx, |active, s_idx, _, _, _| {
            s_idx.nearest_x(&active[range], target_x)
        })?;
        if let Some(cx_val) = cand {
            let dist = (cx_val - target_x).abs();
            if best.is_none_or(|(bd, _)| dist < bd) {
                best = Some((dist, cx_val));
            }
        }
    }
    Ok(best.map(|(_, x)| x))
}

#[derive(Clone, Copy)]
struct XyHitTarget {
    snap_x: f64,
    hidden_mask: u64,
    plot_size: Size,
}

fn build_hit_at_x(
    meta: &XyFrameMeta,
    series_list: &[ChartSeries],
    style: &ChartStyle,
    spec: XyEvalSpec<'_>,
    target: XyHitTarget,
    ctx_and_shared: (&impl ChartReadContext, &Rc<RefCell<XySharedCache>>),
) -> Result<Option<ChartHit>> {
    let XyEvalSpec {
        kind,
        x_axis,
        y_axis,
        secondary_y_axis,
        ..
    } = spec;
    let XyHitTarget {
        snap_x,
        hidden_mask,
        plot_size,
    } = target;
    let w = plot_size.width.get();
    let h = plot_size.height.get();
    if w < 1.0 || h < 1.0 || !snap_x.is_finite() {
        return Ok(None);
    }
    let x_scale = NumericScale::new(meta.eff_x, 0.0, w, x_axis.scale);
    let primary_y_scale = NumericScale::new(meta.y_domain, h, 0.0, y_axis.scale);
    let sec_y_scale = meta.secondary_y_domain.map(|d| {
        NumericScale::new(
            d,
            h,
            0.0,
            secondary_y_axis.map_or(AxisScaleKind::Linear, |a| a.scale),
        )
    });
    let x_px = x_scale.value_to_px(snap_x);
    let x_fraction = (x_px / w).clamp(0.0, 1.0);

    let x_step = if x_axis.scale == AxisScaleKind::Log {
        snap_x.abs() * 0.1
    } else {
        meta.eff_x.span() / (x_axis.tick_count.max(2) as f64)
    };

    let mut entries = Vec::with_capacity(series_list.len());
    let mut cumulative_y = 0.0_f64;
    let is_stacked = matches!(
        kind,
        XyPlotKind::Area {
            stack_mode: AreaStackMode::Stacked,
            ..
        }
    );

    let (cx, shared) = ctx_and_shared;
    let mut cache = shared.borrow_mut();

    for (idx, ser) in series_list.iter().enumerate() {
        let range = meta.ranges[idx].clone();
        if is_hidden(hidden_mask, idx) || range.is_empty() {
            continue;
        }
        let sampled = cache.with_series_slice(idx, ser, cx, |active, s_idx, _, _, _| {
            s_idx.sample_y(&active[range], snap_x)
        })?;
        let Some(val) = sampled else {
            continue;
        };
        let plotted_y = if is_stacked && ser.y_axis == ChartYAxis::Primary {
            cumulative_y += val.max(0.0);
            cumulative_y
        } else {
            val
        };
        let (y_scale, target_y_ax) = if ser.y_axis == ChartYAxis::Secondary {
            (
                sec_y_scale.unwrap_or(primary_y_scale),
                secondary_y_axis.unwrap_or(y_axis),
            )
        } else {
            (primary_y_scale, y_axis)
        };
        let y_step = if y_scale.kind == AxisScaleKind::Log {
            val.abs() * 0.1
        } else {
            y_scale.domain.span() / (target_y_ax.tick_count.max(2) as f64)
        };
        let y_px = y_scale.value_to_px(plotted_y).clamp(0.0, h);
        let color = ser.color.unwrap_or_else(|| style.series_color(idx));
        entries.push(ChartHitEntry {
            series_index: idx,
            name: ser.name.clone(),
            color,
            value: val,
            formatted_value: format_axis_val(target_y_ax, val, y_step),
            y_px,
        });
    }

    if entries.is_empty() {
        return Ok(None);
    }

    let anchor_y_px = entries.iter().map(|e| e.y_px).sum::<f32>() / entries.len() as f32;
    Ok(Some(ChartHit {
        x: snap_x,
        x_label: format_axis_val(x_axis, snap_x, x_step),
        x_fraction,
        y_fraction: (anchor_y_px / h).clamp(0.0, 1.0),
        x_px,
        y_px: anchor_y_px,
        entries,
    }))
}

fn step_snap_x(
    series_list: &[ChartSeries],
    meta: &XyFrameMeta,
    hidden_mask: u64,
    current_x: Option<f64>,
    step_delta: isize,
    cx_and_shared: (&impl ChartReadContext, &Rc<RefCell<XySharedCache>>),
) -> Result<Option<f64>> {
    let Some(primary_idx) = (0..series_list.len())
        .find(|&idx| !is_hidden(hidden_mask, idx) && !meta.ranges[idx].is_empty())
    else {
        return Ok(None);
    };
    let range = meta.ranges[primary_idx].clone();
    let (cx, shared) = cx_and_shared;
    let mut cache = shared.borrow_mut();
    cache.with_series_slice(
        primary_idx,
        &series_list[primary_idx],
        cx,
        |active, idx, _, _, _| {
            let slice = &active[range];
            if idx.is_sorted_by_x && !idx.has_nan {
                if slice.is_empty() {
                    return None;
                }
                let next_idx = match current_x {
                    None => {
                        if step_delta < 0 {
                            slice.len() - 1
                        } else {
                            0
                        }
                    }
                    Some(cur) => {
                        let pos = slice.partition_point(|p| p.x < cur);
                        let cur_idx = pos.min(slice.len() - 1);
                        (cur_idx as isize + step_delta).clamp(0, (slice.len() - 1) as isize)
                            as usize
                    }
                };
                return Some(slice[next_idx].x);
            }
            let finite_xs: Vec<f64> = slice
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
                    (cur_idx as isize + step_delta).clamp(0, (finite_xs.len() - 1) as isize)
                        as usize
                }
            };
            Some(finite_xs[next_idx])
        },
    )
}

fn first_or_last_finite_x(
    series_list: &[ChartSeries],
    meta: &XyFrameMeta,
    hidden_mask: u64,
    first: bool,
    cx_and_shared: (&impl ChartReadContext, &Rc<RefCell<XySharedCache>>),
) -> Result<Option<f64>> {
    let Some(primary_idx) = (0..series_list.len())
        .find(|&idx| !is_hidden(hidden_mask, idx) && !meta.ranges[idx].is_empty())
    else {
        return Ok(None);
    };
    let range = meta.ranges[primary_idx].clone();
    let (cx, shared) = cx_and_shared;
    let mut cache = shared.borrow_mut();
    cache.with_series_slice(
        primary_idx,
        &series_list[primary_idx],
        cx,
        |active, _, _, _, _| {
            let slice = &active[range];
            if first {
                slice.iter().find(|p| p.is_finite()).map(|p| p.x)
            } else {
                slice.iter().rev().find(|p| p.is_finite()).map(|p| p.x)
            }
        },
    )
}

fn build_numeric_ticks(domain: NumericDomain, axis: &ChartAxisConfig) -> Vec<AxisTickLabel> {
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
                .then(|| AxisTickLabel::new(i, format_axis_val(axis, v, step), frac))
        })
        .collect()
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
    let visibility = cfg
        .visibility
        .unwrap_or_else(|| ChartSeriesVisibility::new(cx));
    let hidden_mask = visibility.signal();
    let inspected_x: Signal<Option<f64>> = cx.signal(None);
    let plot_size_sig = cx.signal(Size {
        width: px(320.0),
        height: px(180.0),
    });
    let focus = solor::FocusHandle::new();
    let focus_visible = cx.signal(false);

    let series_rc = Rc::new(cfg.series);
    let shared_cache = Rc::new(RefCell::new(XySharedCache::new(series_rc.len())));
    let x_axis_rc = Rc::new(cfg.x_axis);
    let y_axis_rc = Rc::new(cfg.y_axis);
    let has_secondary_series = series_rc.iter().any(|s| s.y_axis == ChartYAxis::Secondary);
    let sec_y_axis_rc: Option<Rc<ChartAxisConfig>> = cfg
        .secondary_y_axis
        .or_else(|| has_secondary_series.then(ChartAxisConfig::default))
        .map(Rc::new);
    let refs_rc = Rc::new(cfg.reference_lines);
    let underlay_rc = cfg.underlay;
    let overlay_rc = cfg.overlay;
    let on_select = cfg.on_select;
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
    let legend_items: Vec<ChartLegendItem> = series_meta
        .iter()
        .enumerate()
        .map(|(i, (name, color))| ChartLegendItem {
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
        let sec_y_ax = sec_y_axis_rc.clone();
        let shared = Rc::clone(&shared_cache);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let meta = resolve_xy_meta(
                &series,
                r,
                mask,
                XyAxesSpec {
                    x_axis: &x_ax,
                    y_axis: &y_ax,
                    secondary_y_axis: sec_y_ax.as_deref(),
                    kind,
                },
                &viewport,
                &shared,
            )?;
            if !meta.has_data || !y_ax.visible {
                return Ok(Vec::new());
            }
            Ok(build_numeric_ticks(meta.y_domain, &y_ax))
        })
        .expect("chart y ticks")
    };

    let sec_y_ticks_sig: Option<Signal<Vec<AxisTickLabel>>> = sec_y_axis_rc
        .as_ref()
        .filter(|ax| ax.visible)
        .map(|sec_ax| {
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_ax = Rc::clone(sec_ax);
            let shared = Rc::clone(&shared_cache);
            let viewport = viewport.clone();
            cx.derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let meta = resolve_xy_meta(
                    &series,
                    r,
                    mask,
                    XyAxesSpec {
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                        secondary_y_axis: Some(&sec_ax),
                        kind,
                    },
                    &viewport,
                    &shared,
                )?;
                let Some(dom) = meta.secondary_y_domain else {
                    return Ok(Vec::new());
                };
                if !meta.has_data {
                    return Ok(Vec::new());
                }
                Ok(build_numeric_ticks(dom, &sec_ax))
            })
            .expect("chart secondary y ticks")
        });

    let x_ticks_sig: Signal<Vec<AxisTickLabel>> = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let sec_y_ax = sec_y_axis_rc.clone();
        let shared = Rc::clone(&shared_cache);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let meta = resolve_xy_meta(
                &series,
                r,
                mask,
                XyAxesSpec {
                    x_axis: &x_ax,
                    y_axis: &y_ax,
                    secondary_y_axis: sec_y_ax.as_deref(),
                    kind,
                },
                &viewport,
                &shared,
            )?;
            if !meta.has_data || !x_ax.visible {
                return Ok(Vec::new());
            }
            Ok(build_numeric_ticks(meta.eff_x, &x_ax))
        })
        .expect("chart x ticks")
    };

    let empty_visible_sig = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let sec_y_ax = sec_y_axis_rc.clone();
        let shared = Rc::clone(&shared_cache);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let meta = resolve_xy_meta(
                &series,
                r,
                mask,
                XyAxesSpec {
                    x_axis: &x_ax,
                    y_axis: &y_ax,
                    secondary_y_axis: sec_y_ax.as_deref(),
                    kind,
                },
                &viewport,
                &shared,
            )?;
            Ok(!meta.has_data)
        })
        .expect("chart empty visibility")
    };

    let hit_sig: Signal<Option<ChartHit>> = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let sec_y_ax = sec_y_axis_rc.clone();
        let shared = Rc::clone(&shared_cache);
        let viewport = viewport.clone();
        cx.derived(move |r| {
            let Some(snap_x) = *r.read(inspected_x)? else {
                return Ok(None);
            };
            let mask = *r.read(hidden_mask)?;
            let size = *r.read(plot_size_sig)?;
            let style = r.read(style_sig)?;
            let meta = resolve_xy_meta(
                &series,
                r,
                mask,
                XyAxesSpec {
                    x_axis: &x_ax,
                    y_axis: &y_ax,
                    secondary_y_axis: sec_y_ax.as_deref(),
                    kind,
                },
                &viewport,
                &shared,
            )?;
            if !meta.has_data {
                return Ok(None);
            }
            build_hit_at_x(
                &meta,
                &series,
                style,
                XyEvalSpec {
                    kind,
                    curve,
                    max_render_points,
                    x_axis: &x_ax,
                    y_axis: &y_ax,
                    secondary_y_axis: sec_y_ax.as_deref(),
                },
                XyHitTarget {
                    snap_x,
                    hidden_mask: mask,
                    plot_size: size,
                },
                (r, &shared),
            )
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

    // Base canvas NEVER reads `hit_sig` / `inspected_x` so hover relies on Solor's retained paint cache.
    let base_canvas = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let sec_y_ax = sec_y_axis_rc.clone();
        let refs = Rc::clone(&refs_rc);
        let underlay = underlay_rc.clone();
        let overlay = overlay_rc.clone();
        let cache_rc = Rc::clone(&geometry_cache);
        let shared = Rc::clone(&shared_cache);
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

            let (style, has_data, paint_area, x_scale, y_scale, x_tick_px, y_tick_px) = {
                let style = paint_cx.read(style_sig)?.clone();
                let mask = *paint_cx.read(hidden_mask)?;
                let meta = resolve_xy_meta(
                    &series,
                    paint_cx,
                    mask,
                    XyAxesSpec {
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                        secondary_y_axis: sec_y_ax.as_deref(),
                        kind,
                    },
                    &viewport,
                    &shared,
                )?;
                let x_scale = NumericScale::new(meta.eff_x, 0.0, w, x_ax.scale);
                let y_scale = NumericScale::new(meta.y_domain, h, 0.0, y_ax.scale);

                let y_tick_px: Vec<f32> = if meta.has_data && grid.horizontal {
                    axis_ticks(meta.y_domain, y_ax.tick_count, y_ax.scale)
                        .into_iter()
                        .map(|v| y_scale.value_to_px(v))
                        .filter(|&y| y >= -1.0 && y <= h + 1.0)
                        .collect()
                } else {
                    Vec::new()
                };
                let x_tick_px: Vec<f32> = if meta.has_data && grid.vertical {
                    axis_ticks(meta.eff_x, x_ax.tick_count, x_ax.scale)
                        .into_iter()
                        .map(|v| x_scale.value_to_px(v))
                        .filter(|&x| x >= -1.0 && x <= w + 1.0)
                        .collect()
                } else {
                    Vec::new()
                };

                if meta.has_data {
                    let series_colors: Vec<Rgba> = (0..series.len())
                        .map(|i| series[i].color.unwrap_or_else(|| style.series_color(i)))
                        .collect();
                    let key = XyCacheKey {
                        revisions: meta.stamps.to_vec(),
                        x_min_bits: meta.eff_x.min.to_bits(),
                        x_max_bits: meta.eff_x.max.to_bits(),
                        y_min_bits: meta.y_domain.min.to_bits(),
                        y_max_bits: meta.y_domain.max.to_bits(),
                        sec_y_min_bits: meta.secondary_y_domain.map(|d| d.min.to_bits()),
                        sec_y_max_bits: meta.secondary_y_domain.map(|d| d.max.to_bits()),
                        x_scale_kind: x_ax.scale,
                        y_scale_kind: y_ax.scale,
                        sec_y_scale_kind: sec_y_ax.as_ref().map(|a| a.scale),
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
                            &meta,
                            &series,
                            &style,
                            XyEvalSpec {
                                kind,
                                curve,
                                max_render_points,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                            },
                            (paint_cx, &shared),
                        )?;
                    }
                }
                let paint_area = ChartPaintArea {
                    size,
                    x_domain: meta.has_data.then_some(meta.eff_x),
                    y_domain: meta.has_data.then_some(meta.y_domain),
                    secondary_y_domain: meta.has_data.then_some(meta.secondary_y_domain).flatten(),
                    x_scale_kind: x_ax.scale,
                    y_scale_kind: y_ax.scale,
                    secondary_y_scale_kind: sec_y_ax
                        .as_ref()
                        .map_or(AxisScaleKind::Linear, |a| a.scale),
                };
                (
                    style,
                    meta.has_data,
                    paint_area,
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
            if sec_y_ax.as_ref().is_some_and(|a| a.visible) {
                paint_right_y_baseline(paint_cx, &style)?;
            }
            if let Some(layer) = &underlay {
                layer(paint_cx, &paint_area, &style)?;
            }

            if has_data {
                paint_reference_lines(paint_cx, &style, &refs, Some(x_scale), y_scale)?;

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
            if let Some(layer) = &overlay {
                layer(paint_cx, &paint_area, &style)?;
            }
            Ok(())
        })
    };

    let hover_overlay = div()
        .absolute()
        .inset(px(0.0))
        .pointer_events(PointerEvents::None)
        .paint(move |paint_cx| {
            let hit_opt = paint_cx.read(hit_sig)?.clone();
            if let Some(hit) = hit_opt {
                let style = paint_cx.read(style_sig)?.clone();
                paint_crosshair(paint_cx, &style, &hit, true)?;
            }
            Ok(())
        });

    let empty_overlay = build_empty_overlay(
        empty_visible_sig,
        cfg.empty_label,
        cfg.empty_content,
        style_sig,
    );

    let on_hover = cfg.on_hover;
    let last_emitted_x: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));
    let emit_hover: XyHoverEmitter = {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let sec_y_ax = sec_y_axis_rc.clone();
        let shared = Rc::clone(&shared_cache);
        let last_emitted = Rc::clone(&last_emitted_x);
        let on_hover = on_hover.clone();
        let viewport = viewport.clone();
        Rc::new(
            move |cx: &mut Context<'_>, next_x: Option<f64>, bounds: Size| -> Result<()> {
                if *cx.read(plot_size_sig)? != bounds {
                    cx.set(plot_size_sig, bounds)?;
                }
                if *cx.read(inspected_x)? == next_x {
                    return Ok(());
                }
                cx.set(inspected_x, next_x)?;
                if let Some(cb) = &on_hover
                    && *last_emitted.borrow() != next_x
                {
                    *last_emitted.borrow_mut() = next_x;
                    if let Some(x) = next_x {
                        let hit = {
                            let mask = *cx.read(hidden_mask)?;
                            let style = cx.read(style_sig)?;
                            let meta = resolve_xy_meta(
                                &series,
                                cx,
                                mask,
                                XyAxesSpec {
                                    x_axis: &x_ax,
                                    y_axis: &y_ax,
                                    secondary_y_axis: sec_y_ax.as_deref(),
                                    kind,
                                },
                                &viewport,
                                &shared,
                            )?;
                            build_hit_at_x(
                                &meta,
                                &series,
                                style,
                                XyEvalSpec {
                                    kind,
                                    curve,
                                    max_render_points,
                                    x_axis: &x_ax,
                                    y_axis: &y_ax,
                                    secondary_y_axis: sec_y_ax.as_deref(),
                                },
                                XyHitTarget {
                                    snap_x: x,
                                    hidden_mask: mask,
                                    plot_size: bounds,
                                },
                                (cx, &shared),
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
        .child(base_canvas)
        .child(hover_overlay)
        .child(empty_overlay);

    if refs_rc.iter().any(|r| r.label.is_some()) {
        let series = Rc::clone(&series_rc);
        let x_ax = Rc::clone(&x_axis_rc);
        let y_ax = Rc::clone(&y_axis_rc);
        let sec_y_ax = sec_y_axis_rc.clone();
        let refs = Rc::clone(&refs_rc);
        let shared = Rc::clone(&shared_cache);
        let viewport = viewport.clone();
        let ref_labels_sig: Signal<Vec<PlotLabelItem>> = cx
            .derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let meta = resolve_xy_meta(
                    &series,
                    r,
                    mask,
                    XyAxesSpec {
                        x_axis: &x_ax,
                        y_axis: &y_ax,
                        secondary_y_axis: sec_y_ax.as_deref(),
                        kind,
                    },
                    &viewport,
                    &shared,
                )?;
                let mut out = Vec::new();
                if meta.has_data {
                    collect_xy_reference_labels(
                        &refs,
                        Some((meta.eff_x, x_ax.scale)),
                        (meta.y_domain, y_ax.scale),
                        &mut out,
                    );
                }
                Ok(out)
            })
            .expect("xy reference labels");
        plot_area = plot_area.child(build_plot_labels_overlay(ref_labels_sig, style_sig));
    }

    if tooltip_enabled {
        plot_area = plot_area.child(build_tooltip_overlay(
            cx,
            &series_meta,
            hit_sig,
            tooltip_model_sig,
            style_sig,
            cfg.tooltip_renderer,
        ));
    }
    plot_area = bind_focus_outline(plot_area, active_ring);

    plot_area = plot_area
        .on_hover_position({
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let shared = Rc::clone(&shared_cache);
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
                    let meta = resolve_xy_meta(
                        &series,
                        cx,
                        mask,
                        XyAxesSpec {
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: sec_y_ax.as_deref(),
                            kind,
                        },
                        &viewport,
                        &shared,
                    )?;
                    if !meta.has_data {
                        None
                    } else {
                        let x_scale = NumericScale::new(meta.eff_x, 0.0, w, x_ax.scale);
                        let target_x = x_scale.px_to_value(hover.position.x.get());
                        find_nearest_x(&series, &meta, mask, target_x, cx, &shared)?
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
            let sec_y_ax = sec_y_axis_rc.clone();
            let shared = Rc::clone(&shared_cache);
            let viewport = viewport.clone();
            let on_select = on_select.clone();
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
                let w = bounds.width.get();
                let (has_data, zoomed, snap) = {
                    let mask = *cx.read(hidden_mask)?;
                    let meta = resolve_xy_meta(
                        &series,
                        cx,
                        mask,
                        XyAxesSpec {
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: sec_y_ax.as_deref(),
                            kind,
                        },
                        &viewport,
                        &shared,
                    )?;
                    let zoomed = viewport.zoom_level(cx, meta.full_x)? > 1.001;
                    let snap = if w >= 1.0 && meta.has_data && (!pannable || !zoomed) {
                        let x_scale = NumericScale::new(meta.eff_x, 0.0, w, x_ax.scale);
                        let target_x = x_scale.px_to_value(pos.x.get());
                        find_nearest_x(&series, &meta, mask, target_x, cx, &shared)?
                    } else {
                        None
                    };
                    (meta.has_data, zoomed, snap)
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
                    if let (Some(cb), Some(snap_x)) = (&on_select, snap) {
                        let mask = *cx.read(hidden_mask)?;
                        let style = cx.read(style_sig)?;
                        let meta = resolve_xy_meta(
                            &series,
                            cx,
                            mask,
                            XyAxesSpec {
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                                kind,
                            },
                            &viewport,
                            &shared,
                        )?;
                        if let Some(hit) = build_hit_at_x(
                            &meta,
                            &series,
                            style,
                            XyEvalSpec {
                                kind,
                                curve,
                                max_render_points,
                                x_axis: &x_ax,
                                y_axis: &y_ax,
                                secondary_y_axis: sec_y_ax.as_deref(),
                            },
                            XyHitTarget {
                                snap_x,
                                hidden_mask: mask,
                                plot_size: bounds,
                            },
                            (cx, &shared),
                        )? {
                            cb(&hit, cx)?;
                        }
                    }
                }
                Ok(())
            }
        })
        .on_pointer_move({
            let series = Rc::clone(&series_rc);
            let x_ax = Rc::clone(&x_axis_rc);
            let y_ax = Rc::clone(&y_axis_rc);
            let sec_y_ax = sec_y_axis_rc.clone();
            let shared = Rc::clone(&shared_cache);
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
                let (has_data, zoomed, full_x, snap) = {
                    let mask = *cx.read(hidden_mask)?;
                    let meta = resolve_xy_meta(
                        &series,
                        cx,
                        mask,
                        XyAxesSpec {
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: sec_y_ax.as_deref(),
                            kind,
                        },
                        &viewport,
                        &shared,
                    )?;
                    let zoomed = viewport.zoom_level(cx, meta.full_x)? > 1.001;
                    let snap = if meta.has_data && !(pannable && zoomed) {
                        let x_scale = NumericScale::new(meta.eff_x, 0.0, w, x_ax.scale);
                        let target_x = x_scale.px_to_value(pos.x.get());
                        find_nearest_x(&series, &meta, mask, target_x, cx, &shared)?
                    } else {
                        None
                    };
                    (meta.has_data, zoomed, meta.full_x, snap)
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
            let sec_y_ax = sec_y_axis_rc.clone();
            let shared = Rc::clone(&shared_cache);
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
                    let meta = resolve_xy_meta(
                        &series,
                        cx,
                        mask,
                        XyAxesSpec {
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: sec_y_ax.as_deref(),
                            kind,
                        },
                        &viewport,
                        &shared,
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
            let sec_y_ax = sec_y_axis_rc.clone();
            let shared = Rc::clone(&shared_cache);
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
                    Activate(f64),
                    Zoom(f64),
                    Reset,
                }
                let op = {
                    let mask = *cx.read(hidden_mask)?;
                    let cur = *cx.read(inspected_x)?;
                    let meta = resolve_xy_meta(
                        &series,
                        cx,
                        mask,
                        XyAxesSpec {
                            x_axis: &x_ax,
                            y_axis: &y_ax,
                            secondary_y_axis: sec_y_ax.as_deref(),
                            kind,
                        },
                        &viewport,
                        &shared,
                    )?;
                    if !meta.has_data {
                        KeyOp::None
                    } else {
                        match &event.key {
                            Key::Named(NamedKey::ArrowLeft) => KeyOp::Inspect(step_snap_x(
                                &series,
                                &meta,
                                mask,
                                cur,
                                -step,
                                (cx, &shared),
                            )?),
                            Key::Named(NamedKey::ArrowRight) => KeyOp::Inspect(step_snap_x(
                                &series,
                                &meta,
                                mask,
                                cur,
                                step,
                                (cx, &shared),
                            )?),
                            Key::Named(NamedKey::Home) => KeyOp::Inspect(first_or_last_finite_x(
                                &series,
                                &meta,
                                mask,
                                true,
                                (cx, &shared),
                            )?),
                            Key::Named(NamedKey::End) => KeyOp::Inspect(first_or_last_finite_x(
                                &series,
                                &meta,
                                mask,
                                false,
                                (cx, &shared),
                            )?),
                            Key::Named(NamedKey::Escape) => KeyOp::Inspect(None),
                            Key::Named(NamedKey::Enter) | Key::Character(' ') => {
                                if let (Some(_), Some(sx)) = (&on_select, cur) {
                                    KeyOp::Activate(sx)
                                } else {
                                    KeyOp::None
                                }
                            }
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
                    KeyOp::Activate(snap_x) => {
                        if let Some(cb) = &on_select {
                            let mask = *cx.read(hidden_mask)?;
                            let style = cx.read(style_sig)?;
                            let meta = resolve_xy_meta(
                                &series,
                                cx,
                                mask,
                                XyAxesSpec {
                                    x_axis: &x_ax,
                                    y_axis: &y_ax,
                                    secondary_y_axis: sec_y_ax.as_deref(),
                                    kind,
                                },
                                &viewport,
                                &shared,
                            )?;
                            if let Some(hit) = build_hit_at_x(
                                &meta,
                                &series,
                                style,
                                XyEvalSpec {
                                    kind,
                                    curve,
                                    max_render_points,
                                    x_axis: &x_ax,
                                    y_axis: &y_ax,
                                    secondary_y_axis: sec_y_ax.as_deref(),
                                },
                                XyHitTarget {
                                    snap_x,
                                    hidden_mask: mask,
                                    plot_size: bounds,
                                },
                                (cx, &shared),
                            )? {
                                cb(&hit, cx)?;
                            }
                        }
                        cx.prevent_default();
                    }
                    KeyOp::Zoom(factor) => {
                        let full_x = {
                            let mask = *cx.read(hidden_mask)?;
                            resolve_xy_meta(
                                &series,
                                cx,
                                mask,
                                XyAxesSpec {
                                    x_axis: &x_ax,
                                    y_axis: &y_ax,
                                    secondary_y_axis: sec_y_ax.as_deref(),
                                    kind,
                                },
                                &viewport,
                                &shared,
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
        Some(build_legend_element(
            legend_items,
            visibility,
            style_sig,
            cfg.legend_renderer,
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
        cfg.height,
        style_sig,
        legend_bar,
        cfg.legend,
        y_strip,
        y_right_strip,
        plot_area,
        x_strip,
        cfg.accessible_label,
        cfg.user_style,
        cfg.decorator,
        cx,
    )
}
