//! Interactive [`PieChart`] and [`DonutChart`] components with smooth sector geometry,
//! corner rounding, hover pop-out, interactive legend filtering, and center summary slot.
use std::{cell::RefCell, f32::consts::TAU, rc::Rc};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, FillRule, IntoElement, Length, PaintContext,
    Pixels, ReadContext, Render, Rgba, SharedString, Signal, StyleRefinement, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    layout::{Origin, Size},
    px,
    style::{Cursor, PointerEvents, Property},
    text,
};

use super::{
    frame::{
        AxisFormatter, ChartDecorator, ChartHit, ChartHitEntry, ChartLayerPainter, ChartLegendItem,
        ChartLegendPosition, ChartLegendRenderer, ChartPaintArea, ChartSeriesVisibility,
        ChartStyleHook, ChartTooltipRenderer, TooltipRenderModel, assemble_chart_shell,
        bind_focus_outline, build_empty_overlay, build_legend_element, build_tooltip_overlay,
        compute_tooltip_model,
    },
    scale::{AxisScaleKind, format_tick_value},
};
use crate::appearance::{
    ChartSpec, ChartStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, color_with_alpha,
    resolve_widget_theme,
};

pub(crate) type PieHoverCallback = Rc<dyn Fn(Option<&PieHit>, &mut Context<'_>) -> Result<()>>;
pub(crate) type PieSelectCallback = Rc<dyn Fn(&PieHit, &mut Context<'_>) -> Result<()>>;
pub(crate) type PieDataLabelFormatter = Rc<dyn Fn(&PieSlice, f64) -> SharedString>;

/// One weighted slice displayed inside [`PieChart`] or [`DonutChart`].
#[derive(Clone, Debug, PartialEq)]
pub struct PieSlice {
    /// Display label shown in the legend and tooltip.
    pub label: SharedString,
    /// Numeric slice magnitude (non-finite or `<= 0.0` slices are omitted from the arc layout).
    pub value: f64,
    /// Optional explicit slice fill color (defaults to the theme categorical cycle).
    pub color: Option<Rgba>,
    /// Optional custom [`Fill`] (for example a gradient) overriding the solid slice color.
    pub fill: Option<Fill>,
}

impl PieSlice {
    /// Creates a slice with `label` and `value` using the theme's categorical palette.
    pub fn new(label: impl Into<SharedString>, value: f64) -> Self {
        Self {
            label: label.into(),
            value,
            color: None,
            fill: None,
        }
    }

    /// Sets an explicit fill color for this slice.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets a custom [`Fill`] (such as a linear gradient) for this slice.
    pub fn fill(mut self, fill: impl Into<Fill>) -> Self {
        self.fill = Some(fill.into());
        self
    }
}

/// Active pointer or keyboard inspection state for a [`PieChart`] or [`DonutChart`] slice.
#[derive(Clone, Debug, PartialEq)]
pub struct PieHit {
    /// Zero-based index of the slice in the original slice list.
    pub index: usize,
    /// Slice display label.
    pub label: SharedString,
    /// Resolved slice fill color.
    pub color: Rgba,
    /// Numeric slice value.
    pub value: f64,
    /// Share percentage (`0.0..=100.0`) across currently visible slices.
    pub percentage: f64,
    /// Formatted display text for `value`.
    pub formatted_value: SharedString,
    /// Bisector angle of the slice in radians.
    pub mid_angle: f32,
    /// Plot-local anchor position near the outer edge of the slice for tooltips.
    pub anchor_px: Origin,
}

#[derive(Clone, Copy)]
struct PieGeometryCfg {
    inner_ratio: f32,
    start_angle_deg: f32,
    pad_angle_deg: f32,
    corner_radius: Pixels,
    hover_offset: Pixels,
}

#[derive(Clone)]
struct ComputedSlice {
    index: usize,
    label: SharedString,
    color: Rgba,
    fill: Option<Fill>,
    value: f64,
    percentage: f64,
    start_rad: f32,
    end_rad: f32,
    mid_rad: f32,
}

struct PieLayout {
    center: Origin,
    inner_r: f32,
    outer_r: f32,
    slices: Vec<ComputedSlice>,
}

fn is_hidden(mask: u64, index: usize) -> bool {
    index < 64 && (mask & (1_u64 << index)) != 0
}

fn polar(center: Origin, r: f32, angle: f32) -> Origin {
    Origin {
        x: px(center.x.get() + r * angle.cos()),
        y: px(center.y.get() + r * angle.sin()),
    }
}

fn push_quad_bezier(out: &mut Vec<Origin>, p0: Origin, p1: Origin, p2: Origin, steps: usize) {
    let n = steps.max(2);
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let inv = 1.0 - t;
        out.push(Origin {
            x: px(inv * inv * p0.x.get() + 2.0 * inv * t * p1.x.get() + t * t * p2.x.get()),
            y: px(inv * inv * p0.y.get() + 2.0 * inv * t * p1.y.get() + t * t * p2.y.get()),
        });
    }
}

fn push_arc(out: &mut Vec<Origin>, center: Origin, r: f32, a_from: f32, a_to: f32) {
    let arc_len = r * (a_to - a_from).abs();
    let steps = (arc_len / 3.0).ceil().clamp(2.0, 64.0) as usize;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let angle = a_from + (a_to - a_from) * t;
        out.push(polar(center, r, angle));
    }
}

fn build_sector_polygon(
    center: Origin,
    inner_r: f32,
    outer_r: f32,
    start_rad: f32,
    end_rad: f32,
    corner_radius: f32,
) -> Vec<Origin> {
    let sweep = end_rad - start_rad;
    if sweep <= 1e-4 || outer_r <= inner_r + 0.5 {
        return Vec::new();
    }
    let dr = outer_r - inner_r;
    let cr_out = if corner_radius > 0.5 {
        corner_radius.min(dr * 0.45).min((outer_r * sweep) * 0.45)
    } else {
        0.0
    };
    let cr_in = if corner_radius > 0.5 && inner_r > 1.0 {
        corner_radius.min(dr * 0.45).min((inner_r * sweep) * 0.45)
    } else {
        0.0
    };

    let da_out = (cr_out / outer_r.max(1.0)).min(sweep * 0.45);
    let da_in = if inner_r > 1.0 {
        (cr_in / inner_r).min(sweep * 0.45)
    } else {
        0.0
    };
    let r_out_inset = outer_r - cr_out;
    let r_in_inset = inner_r + cr_in;

    let mut pts = Vec::with_capacity(72);
    if inner_r > 0.5 {
        pts.push(polar(center, r_in_inset, start_rad));
    } else {
        pts.push(center);
    }

    if cr_out > 0.5 {
        pts.push(polar(center, r_out_inset, start_rad));
        push_quad_bezier(
            &mut pts,
            polar(center, r_out_inset, start_rad),
            polar(center, outer_r, start_rad),
            polar(center, outer_r, start_rad + da_out),
            4,
        );
    } else {
        pts.push(polar(center, outer_r, start_rad));
    }

    push_arc(
        &mut pts,
        center,
        outer_r,
        start_rad + da_out,
        end_rad - da_out,
    );

    if cr_out > 0.5 {
        push_quad_bezier(
            &mut pts,
            polar(center, outer_r, end_rad - da_out),
            polar(center, outer_r, end_rad),
            polar(center, r_out_inset, end_rad),
            4,
        );
    }

    if inner_r > 0.5 {
        if cr_in > 0.5 {
            pts.push(polar(center, r_in_inset, end_rad));
            push_quad_bezier(
                &mut pts,
                polar(center, r_in_inset, end_rad),
                polar(center, inner_r, end_rad),
                polar(center, inner_r, end_rad - da_in),
                4,
            );
            push_arc(
                &mut pts,
                center,
                inner_r,
                end_rad - da_in,
                start_rad + da_in,
            );
            push_quad_bezier(
                &mut pts,
                polar(center, inner_r, start_rad + da_in),
                polar(center, inner_r, start_rad),
                polar(center, r_in_inset, start_rad),
                4,
            );
        } else {
            pts.push(polar(center, inner_r, end_rad));
            push_arc(&mut pts, center, inner_r, end_rad, start_rad);
        }
    } else {
        pts.push(center);
    }

    pts
}

fn build_ring_contour(center: Origin, radius: f32, steps: usize) -> Vec<Origin> {
    (0..steps)
        .map(|i| {
            let angle = (i as f32 / steps as f32) * TAU;
            polar(center, radius, angle)
        })
        .collect()
}

fn compute_pie_layout(
    slices: &[PieSlice],
    style: &ChartStyle,
    hidden_mask: u64,
    geom: PieGeometryCfg,
    bounds: Size,
) -> Option<PieLayout> {
    let w = bounds.width.get();
    let h = bounds.height.get();
    if w < 8.0 || h < 8.0 {
        return None;
    }

    let valid: Vec<(usize, &PieSlice)> = slices
        .iter()
        .enumerate()
        .filter(|(idx, s)| !is_hidden(hidden_mask, *idx) && s.value.is_finite() && s.value > 0.0)
        .collect();
    if valid.is_empty() {
        return None;
    }

    let total: f64 = valid.iter().map(|(_, s)| s.value).sum();
    if !total.is_finite() || total <= 0.0 {
        return None;
    }

    let max_r = (w.min(h) * 0.5) - geom.hover_offset.get().max(0.0) - 4.0;
    let outer_r = max_r.max(8.0);
    let inner_r = (outer_r * geom.inner_ratio.clamp(0.0, 0.92)).max(0.0);
    let center = Origin {
        x: px(w * 0.5),
        y: px(h * 0.5),
    };

    let pad_rad = if valid.len() > 1 {
        geom.pad_angle_deg.max(0.0).to_radians()
    } else {
        0.0
    };
    let mut cursor = geom.start_angle_deg.to_radians();
    let mut out = Vec::with_capacity(valid.len());

    for (idx, slice) in valid {
        let frac = (slice.value / total) as f32;
        let full_sweep = (frac * TAU).max(0.0);
        let pad = pad_rad.min(full_sweep * 0.45);
        let a0 = cursor + pad * 0.5;
        let a1 = cursor + full_sweep - pad * 0.5;
        let mid = cursor + full_sweep * 0.5;
        cursor += full_sweep;

        let color = slice.color.unwrap_or_else(|| style.series_color(idx));
        out.push(ComputedSlice {
            index: idx,
            label: slice.label.clone(),
            color,
            fill: slice.fill.clone(),
            value: slice.value,
            percentage: (slice.value / total) * 100.0,
            start_rad: a0,
            end_rad: a1.max(a0 + 1e-4),
            mid_rad: mid,
        });
    }

    Some(PieLayout {
        center,
        inner_r,
        outer_r,
        slices: out,
    })
}

fn format_pie_value(formatter: Option<&AxisFormatter>, value: f64) -> SharedString {
    if let Some(fmt) = formatter {
        fmt(value)
    } else {
        format_tick_value(value, value.abs().max(1.0) * 0.01)
    }
}

fn build_pie_hit(
    layout: &PieLayout,
    slice: &ComputedSlice,
    formatter: Option<&AxisFormatter>,
) -> PieHit {
    let anchor_r = if layout.inner_r > 0.5 {
        (layout.inner_r + layout.outer_r) * 0.5
    } else {
        layout.outer_r * 0.68
    };
    PieHit {
        index: slice.index,
        label: slice.label.clone(),
        color: slice.color,
        value: slice.value,
        percentage: slice.percentage,
        formatted_value: format_pie_value(formatter, slice.value),
        mid_angle: slice.mid_rad,
        anchor_px: polar(layout.center, anchor_r, slice.mid_rad),
    }
}

fn hit_test_pie_layout(layout: &PieLayout, pos: Origin, hover_offset: f32) -> Option<usize> {
    let dx = pos.x.get() - layout.center.x.get();
    let dy = pos.y.get() - layout.center.y.get();
    let dist = dx.hypot(dy);
    let min_r = if layout.inner_r > 0.5 {
        (layout.inner_r - 2.0).max(0.0)
    } else {
        0.0
    };
    if dist < min_r || dist > layout.outer_r + hover_offset.max(0.0) + 4.0 {
        return None;
    }

    if layout.slices.len() == 1 {
        return Some(layout.slices[0].index);
    }

    let theta = dy.atan2(dx);
    for slice in &layout.slices {
        let rel = (theta - slice.start_rad).rem_euclid(TAU);
        let sweep = (slice.end_rad - slice.start_rad).max(0.0);
        if rel <= sweep {
            return Some(slice.index);
        }
    }
    None
}

#[derive(Clone, PartialEq, Eq)]
struct PieCacheKey {
    hidden_mask: u64,
    width_bits: u32,
    height_bits: u32,
    slice_colors: Vec<Rgba>,
}

struct CachedPieSector {
    index: usize,
    fill: Fill,
    dimmed_fill: Fill,
    normal_poly: Rc<[Origin]>,
    popped_poly: Rc<[Origin]>,
}

#[derive(Default)]
struct PieGeometryCache {
    key: Option<PieCacheKey>,
    layout: Option<PieLayout>,
    single_full: bool,
    single_ring_normal: Option<[Rc<[Origin]>; 2]>,
    single_ring_popped: Option<[Rc<[Origin]>; 2]>,
    sectors: Vec<CachedPieSector>,
}

fn ensure_pie_cache(
    cache: &mut PieGeometryCache,
    slices: &[PieSlice],
    style: &ChartStyle,
    hidden_mask: u64,
    geom: PieGeometryCfg,
    bounds: Size,
) {
    let slice_colors: Vec<Rgba> = slices
        .iter()
        .enumerate()
        .map(|(i, s)| s.color.unwrap_or_else(|| style.series_color(i)))
        .collect();
    let key = PieCacheKey {
        hidden_mask,
        width_bits: bounds.width.get().to_bits(),
        height_bits: bounds.height.get().to_bits(),
        slice_colors,
    };
    if cache.key.as_ref() == Some(&key) {
        return;
    }
    cache.key = Some(key);
    cache.sectors.clear();
    cache.single_ring_normal = None;
    cache.single_ring_popped = None;
    cache.single_full = false;
    cache.layout = compute_pie_layout(slices, style, hidden_mask, geom, bounds);

    let Some(layout) = &cache.layout else {
        return;
    };
    let corner_r = geom.corner_radius.get().max(0.0);
    let hover_shift = geom.hover_offset.get().max(0.0);
    let single_full = layout.slices.len() == 1
        && (layout.slices[0].end_rad - layout.slices[0].start_rad) >= TAU - 0.02;
    cache.single_full = single_full;

    if single_full {
        let slice = &layout.slices[0];
        if layout.inner_r > 0.5 {
            let pop_center = polar(layout.center, hover_shift * 0.5, slice.mid_rad);
            cache.single_ring_normal = Some([
                Rc::from(build_ring_contour(layout.center, layout.outer_r, 72)),
                Rc::from(build_ring_contour(layout.center, layout.inner_r, 56)),
            ]);
            cache.single_ring_popped = Some([
                Rc::from(build_ring_contour(pop_center, layout.outer_r, 72)),
                Rc::from(build_ring_contour(pop_center, layout.inner_r, 56)),
            ]);
        }
        return;
    }

    cache.sectors.reserve(layout.slices.len());
    for slice in &layout.slices {
        let normal_poly = Rc::from(build_sector_polygon(
            layout.center,
            layout.inner_r,
            layout.outer_r,
            slice.start_rad,
            slice.end_rad,
            corner_r,
        ));
        let popped_poly = if hover_shift > 0.0 {
            let pop_center = polar(layout.center, hover_shift, slice.mid_rad);
            Rc::from(build_sector_polygon(
                pop_center,
                layout.inner_r,
                layout.outer_r,
                slice.start_rad,
                slice.end_rad,
                corner_r,
            ))
        } else {
            Rc::clone(&normal_poly)
        };
        let fill = slice.fill.clone().unwrap_or(Fill::Solid(slice.color));
        let dimmed_fill = slice
            .fill
            .clone()
            .unwrap_or_else(|| Fill::Solid(color_with_alpha(slice.color, 0.72)));
        cache.sectors.push(CachedPieSector {
            index: slice.index,
            fill,
            dimmed_fill,
            normal_poly,
            popped_poly,
        });
    }
}

fn paint_cached_pie(
    cx: &mut PaintContext<'_>,
    cache: &PieGeometryCache,
    geom: PieGeometryCfg,
    inspected: Option<usize>,
) -> Result<()> {
    let Some(layout) = &cache.layout else {
        return Ok(());
    };
    if cache.single_full {
        let slice = &layout.slices[0];
        let is_hovered = inspected == Some(slice.index);
        let fill = slice.fill.clone().unwrap_or(Fill::Solid(slice.color));
        if layout.inner_r <= 0.5 {
            let center = if is_hovered {
                polar(
                    layout.center,
                    geom.hover_offset.get().max(0.0) * 0.5,
                    slice.mid_rad,
                )
            } else {
                layout.center
            };
            cx.fill_circle(center, px(layout.outer_r), fill)?;
        } else if let Some(rings) = if is_hovered {
            cache.single_ring_popped.as_ref()
        } else {
            cache.single_ring_normal.as_ref()
        } {
            cx.fill_contours(
                [Rc::clone(&rings[0]), Rc::clone(&rings[1])],
                fill,
                FillRule::EvenOdd,
            )?;
        }
        return Ok(());
    }

    for sector in &cache.sectors {
        let is_hovered = inspected == Some(sector.index);
        let fill = if inspected.is_some() && !is_hovered {
            sector.dimmed_fill.clone()
        } else {
            sector.fill.clone()
        };
        let poly = if is_hovered {
            &sector.popped_poly
        } else {
            &sector.normal_poly
        };
        if poly.len() >= 3 {
            cx.fill_polygon(Rc::clone(poly), fill)?;
        }
    }
    Ok(())
}

struct PieChartConfig {
    slices: Vec<PieSlice>,
    geom: PieGeometryCfg,
    center_content: Option<AnyElement>,
    value_formatter: Option<AxisFormatter>,
    show_data_labels: bool,
    data_label_formatter: Option<PieDataLabelFormatter>,
    legend: ChartLegendPosition,
    visibility: Option<ChartSeriesVisibility>,
    tooltip: bool,
    height: Length,
    empty_label: SharedString,
    empty_content: Option<AnyElement>,
    accessible_label: SharedString,
    on_hover: Option<PieHoverCallback>,
    on_select: Option<PieSelectCallback>,
    underlay: Option<ChartLayerPainter>,
    overlay: Option<ChartLayerPainter>,
    tooltip_renderer: Option<ChartTooltipRenderer>,
    legend_renderer: Option<ChartLegendRenderer>,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ChartStyleHook>,
    decorator: Option<ChartDecorator>,
}

/// Interactive proportional pie chart supporting slice hover pop-out, tooltips,
/// interactive legend filtering, keyboard slice selection, and donut mode.
pub struct PieChart {
    cfg: PieChartConfig,
}

impl PieChart {
    /// Creates a [`PieChart`] from the supplied `slices`.
    pub fn new(slices: impl IntoIterator<Item = PieSlice>) -> Self {
        Self {
            cfg: PieChartConfig {
                slices: slices.into_iter().collect(),
                geom: PieGeometryCfg {
                    inner_ratio: 0.0,
                    start_angle_deg: -90.0,
                    pad_angle_deg: 1.0,
                    corner_radius: px(0.0),
                    hover_offset: px(6.0),
                },
                center_content: None,
                value_formatter: None,
                show_data_labels: false,
                data_label_formatter: None,
                legend: ChartLegendPosition::Top,
                visibility: None,
                tooltip: true,
                height: Length::from(px(240.0)),
                empty_label: SharedString::from_static("No chart data"),
                empty_content: None,
                accessible_label: SharedString::from_static("Pie chart"),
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
            },
        }
    }

    /// Creates a donut-configured [`PieChart`] (`inner_radius_ratio = 0.62`, rounded slice corners).
    pub fn donut(slices: impl IntoIterator<Item = PieSlice>) -> Self {
        Self::new(slices)
            .inner_radius_ratio(0.62)
            .pad_angle_deg(1.8)
            .corner_radius(px(3.0))
            .accessible_label("Donut chart")
    }

    /// Appends one additional [`PieSlice`].
    pub fn slice(mut self, slice: PieSlice) -> Self {
        self.cfg.slices.push(slice);
        self
    }

    /// Sets the hollow center radius as a ratio of outer radius (`0.0..=0.92`).
    pub fn inner_radius_ratio(mut self, ratio: f32) -> Self {
        self.cfg.geom.inner_ratio = ratio.clamp(0.0, 0.92);
        self
    }

    /// Sets the starting angle in degrees (`-90.0` starts at 12 o'clock).
    pub fn start_angle_deg(mut self, degrees: f32) -> Self {
        self.cfg.geom.start_angle_deg = degrees;
        self
    }

    /// Sets the angular gap in degrees inserted between adjacent slices.
    pub fn pad_angle_deg(mut self, degrees: f32) -> Self {
        self.cfg.geom.pad_angle_deg = degrees.max(0.0);
        self
    }

    /// Sets rounded corner radius for slice vertices.
    pub fn corner_radius(mut self, radius: Pixels) -> Self {
        self.cfg.geom.corner_radius = px(radius.get().max(0.0));
        self
    }

    /// Sets radial outward pop-out offset applied to the hovered/focused slice.
    pub fn hover_offset(mut self, offset: Pixels) -> Self {
        self.cfg.geom.hover_offset = px(offset.get().max(0.0));
        self
    }

    /// Sets custom non-interactive center content rendered inside a donut cutout.
    pub fn center_content(mut self, content: impl IntoElement) -> Self {
        self.cfg.center_content = Some(content.into_element());
        self
    }

    /// Sets a custom value formatter used in tooltip readouts and callbacks.
    pub fn value_formatter(mut self, f: impl Fn(f64) -> SharedString + 'static) -> Self {
        self.cfg.value_formatter = Some(Rc::new(f));
        self
    }

    /// Sets interactive legend placement (`Top`, `Bottom`, `None`).
    pub fn legend(mut self, legend: ChartLegendPosition) -> Self {
        self.cfg.legend = legend;
        self
    }

    /// Enables or disables the floating slice hover tooltip card.
    pub fn tooltip(mut self, enabled: bool) -> Self {
        self.cfg.tooltip = enabled;
        self
    }

    /// Sets the outer chart height (default `240px`).
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.cfg.height = height.into();
        self
    }

    /// Connects an external [`ChartSeriesVisibility`] state to synchronize or control hidden slices.
    pub fn visibility(mut self, visibility: impl Into<ChartSeriesVisibility>) -> Self {
        self.cfg.visibility = Some(visibility.into());
        self
    }

    /// Supplies a custom floating tooltip renderer driven by the reactive hover [`ChartHit`] signal.
    pub fn tooltip_renderer(
        mut self,
        f: impl FnOnce(Signal<Option<ChartHit>>, Signal<ChartStyle>, &mut Context<'_>) -> AnyElement
        + 'static,
    ) -> Self {
        self.cfg.tooltip_renderer = Some(Box::new(f) as ChartTooltipRenderer);
        self
    }

    /// Supplies a custom interactive legend renderer receiving slice items and [`ChartSeriesVisibility`].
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
        self.cfg.legend_renderer = Some(Box::new(f) as ChartLegendRenderer);
        self
    }

    /// Sets a custom element rendered inside the centered empty overlay when no positive finite slices exist.
    pub fn empty_content(mut self, content: impl IntoElement) -> Self {
        self.cfg.empty_content = Some(content.into_element());
        self
    }

    /// Sets the placeholder text displayed when no positive finite slices exist.
    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cfg.empty_label = label.into();
        self
    }

    /// Shows percentage or formatted data labels along slices when their angular span fits cleanly.
    pub fn show_data_labels(mut self, show: bool) -> Self {
        self.cfg.show_data_labels = show;
        self
    }

    /// Sets a custom formatter `(slice, percentage) -> label` and enables [`Self::show_data_labels`].
    pub fn data_label_formatter(
        mut self,
        f: impl Fn(&PieSlice, f64) -> SharedString + 'static,
    ) -> Self {
        self.cfg.data_label_formatter = Some(Rc::new(f));
        self.cfg.show_data_labels = true;
        self
    }

    /// Sets the accessibility label reported on the chart region.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cfg.accessible_label = label.into();
        self
    }

    /// Registers a callback invoked when hovered or keyboard-focused slice changes.
    pub fn on_hover(
        mut self,
        f: impl Fn(Option<&PieHit>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.cfg.on_hover = Some(Rc::new(f));
        self
    }

    /// Registers a callback invoked when a slice is clicked or activated with `Enter`/`Space`.
    pub fn on_select(
        mut self,
        f: impl Fn(&PieHit, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.cfg.on_select = Some(Rc::new(f));
        self
    }

    /// Registers a custom canvas paint hook invoked beneath plotted slices.
    pub fn underlay(
        mut self,
        f: impl Fn(&mut PaintContext<'_>, &ChartPaintArea, &ChartStyle) -> Result<()> + 'static,
    ) -> Self {
        self.cfg.underlay = Some(Rc::new(f) as ChartLayerPainter);
        self
    }

    /// Registers a custom canvas paint hook invoked above plotted slices.
    pub fn overlay(
        mut self,
        f: impl Fn(&mut PaintContext<'_>, &ChartPaintArea, &ChartStyle) -> Result<()> + 'static,
    ) -> Self {
        self.cfg.overlay = Some(Rc::new(f) as ChartLayerPainter);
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

impl Styled for PieChart {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.cfg.user_style
    }
}

impl Render for PieChart {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        render_pie_chart(self.cfg, cx)
    }
}

/// Interactive ring chart defaulting to an inner cutout (`0.62` radius ratio) and optional center content.
pub struct DonutChart {
    inner: PieChart,
}

impl DonutChart {
    /// Creates a [`DonutChart`] from the supplied `slices`.
    pub fn new(slices: impl IntoIterator<Item = PieSlice>) -> Self {
        Self {
            inner: PieChart::donut(slices),
        }
    }

    /// Appends one additional [`PieSlice`].
    pub fn slice(mut self, slice: PieSlice) -> Self {
        self.inner = self.inner.slice(slice);
        self
    }

    /// Sets the hollow center radius as a ratio of outer radius (`0.0..=0.92`, default `0.62`).
    pub fn inner_radius_ratio(mut self, ratio: f32) -> Self {
        self.inner = self.inner.inner_radius_ratio(ratio);
        self
    }

    /// Sets the starting angle in degrees (`-90.0` starts at 12 o'clock).
    pub fn start_angle_deg(mut self, degrees: f32) -> Self {
        self.inner = self.inner.start_angle_deg(degrees);
        self
    }

    /// Sets the angular gap in degrees inserted between adjacent slices.
    pub fn pad_angle_deg(mut self, degrees: f32) -> Self {
        self.inner = self.inner.pad_angle_deg(degrees);
        self
    }

    /// Sets rounded corner radius for slice vertices.
    pub fn corner_radius(mut self, radius: Pixels) -> Self {
        self.inner = self.inner.corner_radius(radius);
        self
    }

    /// Sets radial outward pop-out offset applied to the hovered/focused slice.
    pub fn hover_offset(mut self, offset: Pixels) -> Self {
        self.inner = self.inner.hover_offset(offset);
        self
    }

    /// Sets custom non-interactive center content rendered inside the donut cutout.
    pub fn center_content(mut self, content: impl IntoElement) -> Self {
        self.inner = self.inner.center_content(content);
        self
    }

    /// Sets a custom value formatter used in tooltip readouts and callbacks.
    pub fn value_formatter(mut self, f: impl Fn(f64) -> SharedString + 'static) -> Self {
        self.inner = self.inner.value_formatter(f);
        self
    }

    /// Sets interactive legend placement (`Top`, `Bottom`, `None`).
    pub fn legend(mut self, legend: ChartLegendPosition) -> Self {
        self.inner = self.inner.legend(legend);
        self
    }

    /// Enables or disables the floating slice hover tooltip card.
    pub fn tooltip(mut self, enabled: bool) -> Self {
        self.inner = self.inner.tooltip(enabled);
        self
    }

    /// Sets the outer chart height (default `240px`).
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.inner = self.inner.height(height);
        self
    }

    /// Connects an external [`ChartSeriesVisibility`] state to synchronize or control hidden slices.
    pub fn visibility(mut self, visibility: impl Into<ChartSeriesVisibility>) -> Self {
        self.inner = self.inner.visibility(visibility);
        self
    }

    /// Supplies a custom floating tooltip renderer driven by the reactive hover [`ChartHit`] signal.
    pub fn tooltip_renderer(
        mut self,
        f: impl FnOnce(Signal<Option<ChartHit>>, Signal<ChartStyle>, &mut Context<'_>) -> AnyElement
        + 'static,
    ) -> Self {
        self.inner = self.inner.tooltip_renderer(f);
        self
    }

    /// Supplies a custom interactive legend renderer receiving slice items and [`ChartSeriesVisibility`].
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
        self.inner = self.inner.legend_renderer(f);
        self
    }

    /// Sets a custom element rendered inside the centered empty overlay when no positive finite slices exist.
    pub fn empty_content(mut self, content: impl IntoElement) -> Self {
        self.inner = self.inner.empty_content(content);
        self
    }

    /// Sets the placeholder text displayed when no positive finite slices exist.
    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.inner = self.inner.empty_label(label);
        self
    }

    /// Shows percentage or formatted data labels along ring sectors when their angular span fits cleanly.
    pub fn show_data_labels(mut self, show: bool) -> Self {
        self.inner = self.inner.show_data_labels(show);
        self
    }

    /// Sets a custom formatter `(slice, percentage) -> label` and enables [`Self::show_data_labels`].
    pub fn data_label_formatter(
        mut self,
        f: impl Fn(&PieSlice, f64) -> SharedString + 'static,
    ) -> Self {
        self.inner = self.inner.data_label_formatter(f);
        self
    }

    /// Sets the accessibility label reported on the chart region.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.inner = self.inner.accessible_label(label);
        self
    }

    /// Registers a callback invoked when hovered or keyboard-focused slice changes.
    pub fn on_hover(
        mut self,
        f: impl Fn(Option<&PieHit>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.inner = self.inner.on_hover(f);
        self
    }

    /// Registers a callback invoked when a slice is clicked or activated with `Enter`/`Space`.
    pub fn on_select(
        mut self,
        f: impl Fn(&PieHit, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.inner = self.inner.on_select(f);
        self
    }

    /// Registers a custom canvas paint hook invoked beneath plotted ring slices.
    pub fn underlay(
        mut self,
        f: impl Fn(&mut PaintContext<'_>, &ChartPaintArea, &ChartStyle) -> Result<()> + 'static,
    ) -> Self {
        self.inner = self.inner.underlay(f);
        self
    }

    /// Registers a custom canvas paint hook invoked above plotted ring slices.
    pub fn overlay(
        mut self,
        f: impl Fn(&mut PaintContext<'_>, &ChartPaintArea, &ChartStyle) -> Result<()> + 'static,
    ) -> Self {
        self.inner = self.inner.overlay(f);
        self
    }

    /// Selects a styled variant (`"default"`, `"card"`, or `"plain"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.inner = self.inner.variant(variant);
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.inner = self.inner.theme(runtime);
        self
    }

    /// Customizes the resolved [`ChartStyle`].
    pub fn style_with(mut self, f: impl Fn(&mut ChartStyle) + 'static) -> Self {
        self.inner = self.inner.style_with(f);
        self
    }

    /// Customizes the resolved [`ChartStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ChartStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.inner = self.inner.style_with_cx(f);
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.inner = self.inner.decorate(f);
        self
    }
}

impl Styled for DonutChart {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}

impl Render for DonutChart {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        self.inner.render(cx)
    }
}

fn step_visible_slice(
    slices: &[PieSlice],
    hidden_mask: u64,
    current: Option<usize>,
    delta: isize,
) -> Option<usize> {
    let visible: Vec<usize> = slices
        .iter()
        .enumerate()
        .filter(|(idx, s)| !is_hidden(hidden_mask, *idx) && s.value.is_finite() && s.value > 0.0)
        .map(|(idx, _)| idx)
        .collect();
    if visible.is_empty() {
        return None;
    }
    let Some(cur) = current else {
        return Some(if delta >= 0 {
            visible[0]
        } else {
            visible[visible.len() - 1]
        });
    };
    let pos = visible.iter().position(|&idx| idx == cur).unwrap_or(0);
    let len = visible.len() as isize;
    let next = (pos as isize + delta).rem_euclid(len) as usize;
    Some(visible[next])
}

fn render_pie_chart(cfg: PieChartConfig, cx: &mut Context<'_>) -> AnyElement {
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
        .expect("pie chart style");

    let visibility = cfg
        .visibility
        .unwrap_or_else(|| ChartSeriesVisibility::new(cx));
    let hidden_mask = visibility.signal();
    let inspected_idx: Signal<Option<usize>> = cx.signal(None);
    let est_h = match cfg.height {
        Length::Absolute(AbsoluteLength::Pixels(h)) => (h.get() - 64.0).max(80.0),
        _ => 180.0,
    };
    let plot_size_sig = cx.signal(Size {
        width: px(240.0),
        height: px(est_h),
    });
    let focus = solor::FocusHandle::new();
    let focus_visible = cx.signal(false);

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
        .expect("pie chart focus ring");

    let slices_rc = Rc::new(cfg.slices);
    let geom = cfg.geom;
    let fmt_rc = cfg.value_formatter;
    let tooltip_enabled = cfg.tooltip;

    let series_meta: Vec<(SharedString, Rgba)> = {
        let style = cx.read(style_sig).expect("initial pie chart style");
        slices_rc
            .iter()
            .enumerate()
            .map(|(i, slice)| {
                (
                    slice.label.clone(),
                    slice.color.unwrap_or_else(|| style.series_color(i)),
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

    let empty_visible_sig = {
        let slices = Rc::clone(&slices_rc);
        cx.derived(move |r| {
            let mask = *r.read(hidden_mask)?;
            let any_visible = slices
                .iter()
                .enumerate()
                .any(|(idx, s)| !is_hidden(mask, idx) && s.value.is_finite() && s.value > 0.0);
            Ok(!any_visible)
        })
        .expect("pie empty visibility")
    };

    let geom_cache = Rc::new(RefCell::new(PieGeometryCache::default()));

    let hit_sig: Signal<Option<PieHit>> = {
        let slices = Rc::clone(&slices_rc);
        let cache_rc = Rc::clone(&geom_cache);
        let fmt = fmt_rc.clone();
        cx.derived(move |r| {
            let Some(idx) = *r.read(inspected_idx)? else {
                return Ok(None);
            };
            let mask = *r.read(hidden_mask)?;
            if is_hidden(mask, idx) {
                return Ok(None);
            }
            let size = *r.read(plot_size_sig)?;
            let style = r.read(style_sig)?;
            let mut cache = cache_rc.borrow_mut();
            ensure_pie_cache(&mut cache, &slices, style, mask, geom, size);
            let Some(layout) = &cache.layout else {
                return Ok(None);
            };
            let Some(slice) = layout.slices.iter().find(|s| s.index == idx) else {
                return Ok(None);
            };
            Ok(Some(build_pie_hit(layout, slice, fmt.as_ref())))
        })
        .expect("pie hit")
    };

    let chart_hit_sig: Signal<Option<ChartHit>> = cx
        .derived(move |r| {
            let Some(pie_hit) = r.read(hit_sig)? else {
                return Ok(None);
            };
            let bounds = *r.read(plot_size_sig)?;
            let w = bounds.width.get().max(1.0);
            let h = bounds.height.get().max(1.0);
            Ok(Some(ChartHit {
                x: pie_hit.index as f64,
                x_label: SharedString::from(format!("{:.1}%", pie_hit.percentage)),
                x_fraction: (pie_hit.anchor_px.x.get() / w).clamp(0.0, 1.0),
                y_fraction: (pie_hit.anchor_px.y.get() / h).clamp(0.0, 1.0),
                x_px: pie_hit.anchor_px.x.get(),
                y_px: pie_hit.anchor_px.y.get(),
                entries: vec![ChartHitEntry {
                    series_index: pie_hit.index,
                    name: pie_hit.label.clone(),
                    color: pie_hit.color,
                    value: pie_hit.value,
                    formatted_value: pie_hit.formatted_value.clone(),
                    y_px: pie_hit.anchor_px.y.get(),
                }],
            }))
        })
        .expect("pie chart hit");

    let tooltip_model_sig = cx
        .derived(move |r| {
            if !tooltip_enabled {
                return Ok(TooltipRenderModel::default());
            }
            let hit = r.read(chart_hit_sig)?;
            let bounds = *r.read(plot_size_sig)?;
            Ok(compute_tooltip_model(hit.as_ref(), bounds))
        })
        .expect("pie tooltip model");

    let last_recorded_bounds = Rc::new(RefCell::new(Size {
        width: px(240.0),
        height: px(180.0),
    }));

    let paint_canvas = {
        let slices = Rc::clone(&slices_rc);
        let cache_rc = Rc::clone(&geom_cache);
        let bounds_ref = Rc::clone(&last_recorded_bounds);
        let underlay = cfg.underlay;
        let overlay = cfg.overlay;
        div().w_full().h_full().paint(move |paint_cx| {
            *bounds_ref.borrow_mut() = paint_cx.size;
            let style = paint_cx.read(style_sig)?.clone();
            let mask = *paint_cx.read(hidden_mask)?;
            let inspected = *paint_cx.read(inspected_idx)?;
            let paint_area = ChartPaintArea {
                size: paint_cx.size,
                x_domain: None,
                y_domain: None,
                secondary_y_domain: None,
                x_scale_kind: AxisScaleKind::Linear,
                y_scale_kind: AxisScaleKind::Linear,
                secondary_y_scale_kind: AxisScaleKind::Linear,
            };
            if let Some(layer) = &underlay {
                layer(paint_cx, &paint_area, &style)?;
            }
            let mut cache = cache_rc.borrow_mut();
            ensure_pie_cache(&mut cache, &slices, &style, mask, geom, paint_cx.size);
            paint_cached_pie(paint_cx, &cache, geom, inspected)?;
            if let Some(layer) = &overlay {
                layer(paint_cx, &paint_area, &style)?;
            }
            Ok(())
        })
    };

    let empty_overlay = build_empty_overlay(
        empty_visible_sig,
        cfg.empty_label,
        cfg.empty_content,
        style_sig,
    );

    type PieHoverEmitter = Rc<dyn Fn(&mut Context<'_>, Option<usize>, Size) -> Result<()>>;

    let on_hover = cfg.on_hover;
    let on_select = cfg.on_select;
    let last_emitted_idx: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
    let emit_hover: PieHoverEmitter = {
        let slices = Rc::clone(&slices_rc);
        let cache_rc = Rc::clone(&geom_cache);
        let fmt = fmt_rc.clone();
        let last_emitted = Rc::clone(&last_emitted_idx);
        let on_hover = on_hover.clone();
        Rc::new(
            move |cx: &mut Context<'_>, next_idx: Option<usize>, bounds: Size| -> Result<()> {
                if *cx.read(plot_size_sig)? != bounds {
                    cx.set(plot_size_sig, bounds)?;
                }
                if *cx.read(inspected_idx)? == next_idx {
                    return Ok(());
                }
                cx.set(inspected_idx, next_idx)?;
                if let Some(cb) = &on_hover
                    && *last_emitted.borrow() != next_idx
                {
                    *last_emitted.borrow_mut() = next_idx;
                    let hit = if let Some(idx) = next_idx {
                        let mask = *cx.read(hidden_mask)?;
                        let style = cx.read(style_sig)?;
                        let mut cache = cache_rc.borrow_mut();
                        ensure_pie_cache(&mut cache, &slices, style, mask, geom, bounds);
                        cache.layout.as_ref().and_then(|layout| {
                            layout
                                .slices
                                .iter()
                                .find(|s| s.index == idx)
                                .map(|s| build_pie_hit(layout, s, fmt.as_ref()))
                        })
                    } else {
                        None
                    };
                    cb(hit.as_ref(), cx)?;
                }
                Ok(())
            },
        )
    };

    let mut plot_area = div()
        .relative()
        .overflow_hidden()
        .tab_stop(true)
        .track_focus(focus)
        .on_focus_visible(move |v, cx| cx.set(focus_visible, v))
        .cursor(Cursor::Pointer)
        .child(paint_canvas)
        .child(empty_overlay);

    if let Some(center_content) = cfg.center_content {
        plot_area = plot_area.child(
            div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .items_center()
                .justify_center()
                .child(center_content),
        );
    }

    if cfg.show_data_labels {
        let slices = Rc::clone(&slices_rc);
        let cache_rc = Rc::clone(&geom_cache);
        let label_fmt = cfg.data_label_formatter;
        let pie_labels_sig: Signal<Vec<(usize, SharedString, u32, u32)>> = cx
            .derived(move |r| {
                let mask = *r.read(hidden_mask)?;
                let size = *r.read(plot_size_sig)?;
                let style = r.read(style_sig)?;
                let mut cache = cache_rc.borrow_mut();
                ensure_pie_cache(&mut cache, &slices, style, mask, geom, size);
                let Some(layout) = &cache.layout else {
                    return Ok(Vec::new());
                };
                let label_r = if layout.outer_r - layout.inner_r < 22.0 {
                    layout.outer_r + 14.0
                } else if layout.inner_r > 0.5 {
                    (layout.inner_r + layout.outer_r) * 0.5
                } else {
                    layout.outer_r * 0.62
                };
                let mut out = Vec::with_capacity(layout.slices.len());
                for slice in &layout.slices {
                    if (slice.end_rad - slice.start_rad) < 0.22 {
                        continue;
                    }
                    let txt = match &label_fmt {
                        Some(f) => f(&slices[slice.index], slice.percentage),
                        None => SharedString::from(format!("{:.0}%", slice.percentage)),
                    };
                    let dx = label_r * slice.mid_rad.cos();
                    let dy = label_r * slice.mid_rad.sin();
                    out.push((slice.index, txt, dx.to_bits(), dy.to_bits()));
                }
                Ok(out)
            })
            .expect("pie data labels");
        plot_area = plot_area.child(
            div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .items_center()
                .justify_center()
                .child(div().w(px(0.0)).h(px(0.0)).relative().keyed_children(
                    pie_labels_sig,
                    move |(_id, label_txt, dx_bits, dy_bits)| {
                        let dx = f32::from_bits(dx_bits);
                        let dy = f32::from_bits(dy_bits);
                        let est_half = (label_txt.len() as f32 * 3.1).clamp(8.0, 48.0);
                        div()
                            .absolute()
                            .left(px(dx - est_half))
                            .top(px(dy - 7.0))
                            .child(
                                text(label_txt)
                                    .text_size(px(10.5))
                                    .text_color(Property::from_signal(style_sig, |s| s.tick_color))
                                    .whitespace_nowrap(),
                            )
                    },
                )),
        );
    }

    if tooltip_enabled {
        plot_area = plot_area.child(build_tooltip_overlay(
            cx,
            &series_meta,
            chart_hit_sig,
            tooltip_model_sig,
            style_sig,
            cfg.tooltip_renderer,
        ));
    }
    plot_area = bind_focus_outline(plot_area, active_ring);

    plot_area = plot_area
        .on_hover_position({
            let slices = Rc::clone(&slices_rc);
            let cache_rc = Rc::clone(&geom_cache);
            let emit = Rc::clone(&emit_hover);
            move |hover, cx| {
                let Some(hover) = hover else {
                    return emit(cx, None, *cx.read(plot_size_sig)?);
                };
                let bounds = hover.size;
                let hit_idx = {
                    let mask = *cx.read(hidden_mask)?;
                    let style = cx.read(style_sig)?;
                    let mut cache = cache_rc.borrow_mut();
                    ensure_pie_cache(&mut cache, &slices, style, mask, geom, bounds);
                    cache.layout.as_ref().and_then(|layout| {
                        hit_test_pie_layout(layout, hover.position, geom.hover_offset.get())
                    })
                };
                emit(cx, hit_idx, bounds)
            }
        })
        .on_pointer_down({
            let slices = Rc::clone(&slices_rc);
            let cache_rc = Rc::clone(&geom_cache);
            let fmt = fmt_rc.clone();
            let emit = Rc::clone(&emit_hover);
            let on_select = on_select.clone();
            move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                cx.focus(focus)?;
                let bounds = event.bounds().size;
                let (hit_idx, pie_hit) = {
                    let mask = *cx.read(hidden_mask)?;
                    let style = cx.read(style_sig)?;
                    let mut cache = cache_rc.borrow_mut();
                    ensure_pie_cache(&mut cache, &slices, style, mask, geom, bounds);
                    if let Some(layout) = &cache.layout {
                        let idx = hit_test_pie_layout(
                            layout,
                            event.local_position(),
                            geom.hover_offset.get(),
                        );
                        let hit = idx.and_then(|i| {
                            layout
                                .slices
                                .iter()
                                .find(|s| s.index == i)
                                .map(|s| build_pie_hit(layout, s, fmt.as_ref()))
                        });
                        (idx, hit)
                    } else {
                        (None, None)
                    }
                };
                emit(cx, hit_idx, bounds)?;
                if let (Some(cb), Some(hit)) = (&on_select, &pie_hit) {
                    cb(hit, cx)?;
                }
                Ok(())
            }
        })
        .on_blur({
            let emit = Rc::clone(&emit_hover);
            move |cx| emit(cx, None, *cx.read(plot_size_sig)?)
        })
        .on_key_down({
            let slices = Rc::clone(&slices_rc);
            let fmt = fmt_rc;
            let emit = emit_hover;
            let bounds_ref = last_recorded_bounds;
            move |event, cx| {
                if event.state != KeyState::Down {
                    return Ok(());
                }
                let bounds = *bounds_ref.borrow();
                let mask = *cx.read(hidden_mask)?;
                let cur = *cx.read(inspected_idx)?;
                match &event.key {
                    Key::Named(NamedKey::ArrowRight | NamedKey::ArrowDown) => {
                        let next = step_visible_slice(&slices, mask, cur, 1);
                        emit(cx, next, bounds)?;
                        cx.prevent_default();
                    }
                    Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowUp) => {
                        let next = step_visible_slice(&slices, mask, cur, -1);
                        emit(cx, next, bounds)?;
                        cx.prevent_default();
                    }
                    Key::Named(NamedKey::Escape) => {
                        emit(cx, None, bounds)?;
                        cx.prevent_default();
                    }
                    Key::Named(NamedKey::Enter) | Key::Character(' ') => {
                        if let (Some(cb), Some(idx)) = (&on_select, cur) {
                            let style = cx.read(style_sig)?;
                            if let Some(layout) =
                                compute_pie_layout(&slices, style, mask, geom, bounds)
                                && let Some(slice) = layout.slices.iter().find(|s| s.index == idx)
                            {
                                let hit = build_pie_hit(&layout, slice, fmt.as_ref());
                                cb(&hit, cx)?;
                            }
                            cx.prevent_default();
                        }
                    }
                    _ => {}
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

    assemble_chart_shell(
        cfg.height,
        style_sig,
        legend_bar,
        cfg.legend,
        None,
        None,
        plot_area,
        None,
        cfg.accessible_label,
        cfg.user_style,
        cfg.decorator,
        cx,
    )
}
