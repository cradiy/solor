//! Shared chart chrome: axes, dashed gridlines, reference lines, interactive legend,
//! hover crosshair, floating tooltip card, and geometry helpers.
use std::{rc::Rc, sync::Arc};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, FillRule, IntoElement, Length, LineCap, PaintContext,
    Pixels, ReadContext, Rgba, SharedString, Signal, Stroke, StrokeDash, StyleRefinement, Styled,
    div,
    layout::{Origin, Size},
    percent, px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Display, PointerEvents, Property},
    text,
};

use super::data::{ChartReadContext, ChartReferenceLine, ReferenceAxis};
use super::scale::{AxisScaleKind, NumericDomain, NumericScale};
use crate::appearance::{ChartStyle, FocusRingStyle};

pub(crate) type AxisFormatter = Rc<dyn Fn(f64) -> SharedString>;
pub(crate) type ChartHoverCallback = Rc<dyn Fn(Option<&ChartHit>, &mut Context<'_>) -> Result<()>>;
pub(crate) type ChartSelectCallback = Rc<dyn Fn(&ChartHit, &mut Context<'_>) -> Result<()>>;
pub(crate) type ChartStyleHook = Rc<dyn Fn(&mut ChartStyle, &ReadContext<'_>) -> Result<()>>;
pub(crate) type ChartDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

/// Resolved plot viewport geometry passed to custom [`ChartLayerPainter`] callbacks.
#[derive(Clone, Copy, Debug)]
pub struct ChartPaintArea {
    /// Local pixel extent of the plot viewport (`Origin::default()` .. `size`).
    pub size: Size,
    /// Active visible X domain for continuous XY/scatter charts, if applicable.
    pub x_domain: Option<NumericDomain>,
    /// Active primary (left) Y domain, if applicable.
    pub y_domain: Option<NumericDomain>,
    /// Active secondary (right) Y domain when dual Y-axis is present.
    pub secondary_y_domain: Option<NumericDomain>,
    /// Mapping mode of the X axis (`Linear` or `Log`).
    pub x_scale_kind: AxisScaleKind,
    /// Mapping mode of the primary Y axis (`Linear` or `Log`).
    pub y_scale_kind: AxisScaleKind,
    /// Mapping mode of the secondary Y axis (`Linear` or `Log`).
    pub secondary_y_scale_kind: AxisScaleKind,
}

impl ChartPaintArea {
    /// Maps a domain X coordinate to plot-local logical X pixels when `x_domain` is present.
    pub fn x_to_px(&self, x: f64) -> Option<f32> {
        self.x_domain.map(|d| {
            NumericScale::new(d, 0.0, self.size.width.get(), self.x_scale_kind).value_to_px(x)
        })
    }

    /// Maps a primary Y domain value to plot-local logical Y pixels (`0.0` at top).
    pub fn y_to_px(&self, y: f64) -> Option<f32> {
        self.y_domain.map(|d| {
            NumericScale::new(d, self.size.height.get(), 0.0, self.y_scale_kind).value_to_px(y)
        })
    }

    /// Maps a secondary Y domain value to plot-local logical Y pixels (`0.0` at top).
    pub fn secondary_y_to_px(&self, y: f64) -> Option<f32> {
        self.secondary_y_domain.map(|d| {
            NumericScale::new(d, self.size.height.get(), 0.0, self.secondary_y_scale_kind)
                .value_to_px(y)
        })
    }

    /// Maps an `(x, y)` data point on the primary Y axis to plot-local `Origin`.
    pub fn point_to_origin(&self, x: f64, y: f64) -> Option<Origin> {
        Some(Origin {
            x: px(self.x_to_px(x)?),
            y: px(self.y_to_px(y)?),
        })
    }

    /// Maps an `(x, y)` data point on the secondary Y axis to plot-local `Origin`.
    pub fn secondary_point_to_origin(&self, x: f64, y: f64) -> Option<Origin> {
        Some(Origin {
            x: px(self.x_to_px(x)?),
            y: px(self.secondary_y_to_px(y)?),
        })
    }
}

/// Custom canvas paint hook invoked inside a chart's retained base layer.
///
/// Receives a mutable [`PaintContext`], resolved [`ChartPaintArea`] coordinate domains,
/// and the active [`ChartStyle`].
pub type ChartLayerPainter =
    Rc<dyn Fn(&mut PaintContext<'_>, &ChartPaintArea, &ChartStyle) -> Result<()>>;
/// Custom floating tooltip card builder invoked once per chart mount.
///
/// The passed [`Signal<Option<ChartHit>>`] updates reactively whenever hover or
/// keyboard inspection changes, while positioning and visibility remain managed
/// by the chart shell.
pub type ChartTooltipRenderer =
    Box<dyn FnOnce(Signal<Option<ChartHit>>, Signal<ChartStyle>, &mut Context<'_>) -> AnyElement>;
/// Custom interactive legend bar builder invoked once per chart mount.
pub type ChartLegendRenderer = Box<
    dyn FnOnce(
        &[ChartLegendItem],
        ChartSeriesVisibility,
        Signal<ChartStyle>,
        &mut Context<'_>,
    ) -> AnyElement,
>;

/// Axis visibility, scale bounds, tick density, and label formatting options.
#[derive(Clone)]
pub struct ChartAxisConfig {
    /// Whether this axis strip and its tick labels are shown.
    pub visible: bool,
    /// Optional axis title rendered alongside the axis.
    pub label: Option<SharedString>,
    /// Target number of ticks generated automatically along the axis.
    pub tick_count: usize,
    /// Forces `0.0` inside automatically derived numeric domains.
    pub include_zero: bool,
    /// Optional explicit lower domain override.
    pub min: Option<f64>,
    /// Optional explicit upper domain override.
    pub max: Option<f64>,
    /// Optional custom formatter converting numeric tick values into labels.
    pub formatter: Option<AxisFormatter>,
    /// Continuous mapping mode (`Linear` or `Log`).
    pub scale: AxisScaleKind,
}

impl Default for ChartAxisConfig {
    fn default() -> Self {
        Self {
            visible: true,
            label: None,
            tick_count: 5,
            include_zero: false,
            min: None,
            max: None,
            formatter: None,
            scale: AxisScaleKind::Linear,
        }
    }
}

impl ChartAxisConfig {
    /// Creates an axis configuration with default visibility and 5 target ticks.
    pub fn new() -> Self {
        Self::default()
    }

    /// Shows or hides this axis strip and its tick labels.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Sets an optional axis title label.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the target number of ticks (`>= 2`).
    pub fn tick_count(mut self, count: usize) -> Self {
        self.tick_count = count.max(2);
        self
    }

    /// Forces zero (`0.0`) inside automatically derived domains.
    pub fn include_zero(mut self, include: bool) -> Self {
        self.include_zero = include;
        self
    }

    /// Pins explicit `(min, max)` bounds on this axis.
    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.min = Some(min);
        self.max = Some(max);
        self
    }

    /// Sets a custom numeric tick formatter for axis labels and tooltip readouts.
    pub fn formatter(mut self, f: impl Fn(f64) -> SharedString + 'static) -> Self {
        self.formatter = Some(Rc::new(f));
        self
    }

    /// Configures linear or base-10 logarithmic scaling for this axis.
    pub fn scale(mut self, scale: AxisScaleKind) -> Self {
        self.scale = scale;
        if scale == AxisScaleKind::Log {
            self.include_zero = false;
        }
        self
    }

    /// Convenience helper enabling base-10 logarithmic scaling on this axis.
    pub fn log_scale(self) -> Self {
        self.scale(AxisScaleKind::Log)
    }
}

/// Interior gridline visibility and stroke style for a chart plot area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartGridConfig {
    /// Draws horizontal gridlines aligned with Y-axis ticks.
    pub horizontal: bool,
    /// Draws vertical gridlines aligned with X-axis ticks or categories.
    pub vertical: bool,
    /// Uses the theme's dashed stroke pattern when `true`, or crisp solid hairlines when `false`.
    pub dashed: bool,
}

impl Default for ChartGridConfig {
    fn default() -> Self {
        Self {
            horizontal: true,
            vertical: false,
            dashed: true,
        }
    }
}

impl ChartGridConfig {
    /// Configures gridlines with horizontal ticks enabled by default.
    pub const fn new() -> Self {
        Self {
            horizontal: true,
            vertical: false,
            dashed: true,
        }
    }

    /// Enables or disables horizontal gridlines.
    pub const fn horizontal(mut self, enabled: bool) -> Self {
        self.horizontal = enabled;
        self
    }

    /// Enables or disables vertical gridlines.
    pub const fn vertical(mut self, enabled: bool) -> Self {
        self.vertical = enabled;
        self
    }

    /// Draws gridlines with dashes (`true`) or solid hairlines (`false`).
    pub const fn dashed(mut self, dashed: bool) -> Self {
        self.dashed = dashed;
        self
    }
}

/// Placement of the interactive series legend around a chart plot area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartLegendPosition {
    /// Places interactive series pills above the plot area.
    #[default]
    Top,
    /// Places interactive series pills below the X axis.
    Bottom,
    /// Hides the legend bar.
    None,
}

/// One series value entry captured in an active [`ChartHit`] inspection.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartHitEntry {
    /// Zero-based index of the series in the chart.
    pub series_index: usize,
    /// Series display name.
    pub name: SharedString,
    /// Resolved series color.
    pub color: Rgba,
    /// Numeric sample value at the inspected coordinate.
    pub value: f64,
    /// Formatted display string for `value`.
    pub formatted_value: SharedString,
    /// Plot-local Y coordinate in logical pixels (`0.0` = top of plot area).
    pub y_px: f32,
}

/// Active pointer, touch-scrub, or keyboard inspection state across a chart's series.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartHit {
    /// Domain X value (or category index as `f64`) at the inspected point.
    pub x: f64,
    /// Formatted X coordinate or category label shown as the tooltip header.
    pub x_label: SharedString,
    /// Normalized horizontal position inside the plot viewport (`0.0..=1.0`).
    pub x_fraction: f32,
    /// Normalized vertical position inside the plot viewport (`0.0..=1.0`).
    pub y_fraction: f32,
    /// Local pixel X position inside the plot viewport.
    pub x_px: f32,
    /// Local pixel Y position inside the plot viewport (for tooltip anchor height).
    pub y_px: f32,
    /// Visible series readouts aligned at this X coordinate.
    pub entries: Vec<ChartHitEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AxisTickLabel {
    pub id: usize,
    pub label: SharedString,
    pub fraction_bits: u32,
}

impl AxisTickLabel {
    pub(crate) fn new(id: usize, label: SharedString, fraction: f32) -> Self {
        Self {
            id,
            label,
            fraction_bits: fraction.clamp(0.0, 1.0).to_bits(),
        }
    }

    fn fraction(&self) -> f32 {
        f32::from_bits(self.fraction_bits)
    }
}

/// Reactive bitmask controlling which series (or pie slices) are hidden.
///
/// Create with [`ChartSeriesVisibility::new`] and pass to one or more charts via
/// `.visibility(...)` to synchronize legend toggles across dashboards or drive
/// visibility programmatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartSeriesVisibility {
    mask: Signal<u64>,
}

impl ChartSeriesVisibility {
    /// Creates a new visibility state with all series visible (`mask == 0`).
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self {
            mask: cx.signal(0_u64),
        }
    }

    /// Wraps an existing `Signal<u64>` hidden-bitmask signal.
    pub fn from_signal(mask: Signal<u64>) -> Self {
        Self { mask }
    }

    /// Returns the underlying `u64` hidden-series bitmask signal.
    pub fn signal(&self) -> Signal<u64> {
        self.mask
    }

    /// Reads the current raw hidden-series bitmask.
    pub fn mask(&self, cx: &impl ChartReadContext) -> Result<u64> {
        Ok(*cx.read_sig(self.mask)?)
    }

    /// Returns `true` when series `index` (`0..64`) is currently hidden.
    pub fn is_hidden(&self, cx: &impl ChartReadContext, index: usize) -> Result<bool> {
        if index >= 64 {
            return Ok(false);
        }
        Ok((*cx.read_sig(self.mask)? & (1_u64 << index)) != 0)
    }

    /// Explicitly shows or hides series `index` (`0..64`).
    pub fn set_hidden(&self, cx: &mut Context<'_>, index: usize, hidden: bool) -> Result<()> {
        if index >= 64 {
            return Ok(());
        }
        let bit = 1_u64 << index;
        let cur = *cx.read(self.mask)?;
        let next = if hidden { cur | bit } else { cur & !bit };
        if next != cur {
            cx.set(self.mask, next)?;
        }
        Ok(())
    }

    /// Toggles visibility of series `index` (`0..64`).
    pub fn toggle(&self, cx: &mut Context<'_>, index: usize) -> Result<()> {
        if index >= 64 {
            return Ok(());
        }
        let bit = 1_u64 << index;
        let cur = *cx.read(self.mask)?;
        cx.set(self.mask, cur ^ bit)
    }

    /// Resets visibility so all series are shown.
    pub fn show_all(&self, cx: &mut Context<'_>) -> Result<()> {
        if *cx.read(self.mask)? != 0 {
            cx.set(self.mask, 0)?;
        }
        Ok(())
    }
}

impl From<Signal<u64>> for ChartSeriesVisibility {
    fn from(mask: Signal<u64>) -> Self {
        Self::from_signal(mask)
    }
}

/// Descriptor for one item in a chart's series or slice legend.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartLegendItem {
    /// Zero-based series or slice index matching bits in [`ChartSeriesVisibility`].
    pub index: usize,
    /// Display name of the series or slice.
    pub name: SharedString,
    /// Resolved series or slice color.
    pub color: Rgba,
    /// `true` for bar/area/pie/scatter swatch shapes, `false` for line stroke swatches.
    pub is_bar: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TooltipRenderModel {
    pub visible: bool,
    pub left_px: f32,
    pub top_px: f32,
    pub header: SharedString,
    pub entries: Arc<[ChartHitEntry]>,
}

impl Default for TooltipRenderModel {
    fn default() -> Self {
        Self {
            visible: false,
            left_px: 0.0,
            top_px: 0.0,
            header: SharedString::from_static(""),
            entries: Arc::from([]),
        }
    }
}

pub(crate) fn compute_tooltip_model(hit: Option<&ChartHit>, plot_size: Size) -> TooltipRenderModel {
    let Some(hit) = hit else {
        return TooltipRenderModel::default();
    };
    if hit.entries.is_empty() {
        return TooltipRenderModel::default();
    }
    let w = plot_size.width.get().max(1.0);
    let h = plot_size.height.get().max(1.0);
    let est_w = 164.0_f32.min(w * 0.65).max(112.0);
    let est_h = (32.0 + hit.entries.len() as f32 * 20.0).min((h - 8.0).max(24.0));
    let left_px = if hit.x_fraction > 0.62 {
        (hit.x_px - est_w - 12.0).max(6.0)
    } else {
        (hit.x_px + 12.0).min((w - est_w - 6.0).max(6.0))
    };
    let top_px = (hit.y_px - est_h * 0.5).clamp(6.0, (h - est_h - 6.0).max(6.0));
    TooltipRenderModel {
        visible: true,
        left_px,
        top_px,
        header: hit.x_label.clone(),
        entries: Arc::from(hit.entries.as_slice()),
    }
}

pub(crate) fn build_legend_element(
    items: Vec<ChartLegendItem>,
    visibility: ChartSeriesVisibility,
    style: Signal<ChartStyle>,
    renderer: Option<ChartLegendRenderer>,
    cx: &mut Context<'_>,
) -> AnyElement {
    if let Some(render_fn) = renderer {
        render_fn(&items, visibility, style, cx)
    } else {
        build_legend_bar(items, visibility.signal(), style).into_element()
    }
}

pub(crate) fn build_legend_bar(
    items: Vec<ChartLegendItem>,
    hidden_mask: Signal<u64>,
    style: Signal<ChartStyle>,
) -> Div {
    let mut row = div().flex_row().flex_wrap().items_center().gap(px(14.0));
    for item in items {
        let idx = item.index;
        let bit = if idx < 64 { 1_u64 << idx } else { 0 };
        let color = item.color;
        let swatch = if item.is_bar {
            div().w(px(10.0)).h(px(10.0)).rounded(px(3.0)).bg(color)
        } else {
            div().w(px(12.0)).h(px(3.0)).rounded(px(1.5)).bg(color)
        };
        let label_color = Property::from_signal(style, |s| s.legend_text);
        let item_opacity = Property::from_signal(hidden_mask, move |&mask| {
            if bit != 0 && (mask & bit) != 0 {
                0.42
            } else {
                1.0
            }
        });
        let pill = div()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .py(px(2.0))
            .cursor(Cursor::Pointer)
            .opacity(item_opacity)
            .child(swatch)
            .child(
                text(item.name)
                    .text_size(Property::from_signal(style, |s| {
                        AbsoluteLength::from(s.legend_font_size)
                    }))
                    .text_color(label_color)
                    .whitespace_nowrap(),
            )
            .on_click(move |cx| {
                if bit == 0 {
                    return Ok(());
                }
                let mask = *cx.read(hidden_mask)?;
                cx.set(hidden_mask, mask ^ bit)
            });
        row = row.child(pill);
    }
    row
}

pub(crate) fn build_y_axis_strip(
    ticks: Signal<Vec<AxisTickLabel>>,
    style: Signal<ChartStyle>,
) -> Div {
    div()
        .w(px(50.0))
        .h_full()
        .relative()
        .overflow_hidden()
        .keyed_children(ticks, move |tick: AxisTickLabel| {
            let frac = tick.fraction();
            let mt = if frac > 0.94 {
                px(-1.0)
            } else if frac < 0.06 {
                px(-13.0)
            } else {
                px(-7.0)
            };
            let top_pct = ((1.0 - frac.clamp(0.0, 1.0)) * 100.0).clamp(0.0, 100.0);
            div()
                .absolute()
                .right(px(6.0))
                .top(percent(top_pct))
                .mt(mt)
                .child(
                    text(tick.label)
                        .text_size(Property::from_signal(style, |s| {
                            AbsoluteLength::from(s.tick_font_size)
                        }))
                        .text_color(Property::from_signal(style, |s| s.tick_color))
                        .whitespace_nowrap(),
                )
        })
}

pub(crate) fn build_right_y_axis_strip(
    ticks: Signal<Vec<AxisTickLabel>>,
    style: Signal<ChartStyle>,
) -> Div {
    div()
        .w(px(50.0))
        .h_full()
        .relative()
        .overflow_hidden()
        .keyed_children(ticks, move |tick: AxisTickLabel| {
            let frac = tick.fraction();
            let mt = if frac > 0.94 {
                px(-1.0)
            } else if frac < 0.06 {
                px(-13.0)
            } else {
                px(-7.0)
            };
            let top_pct = ((1.0 - frac.clamp(0.0, 1.0)) * 100.0).clamp(0.0, 100.0);
            div()
                .absolute()
                .left(px(6.0))
                .top(percent(top_pct))
                .mt(mt)
                .child(
                    text(tick.label)
                        .text_size(Property::from_signal(style, |s| {
                            AbsoluteLength::from(s.tick_font_size)
                        }))
                        .text_color(Property::from_signal(style, |s| s.tick_color))
                        .whitespace_nowrap(),
                )
        })
}

pub(crate) fn build_x_axis_strip(
    ticks: Signal<Vec<AxisTickLabel>>,
    style: Signal<ChartStyle>,
    left_offset_visible: bool,
    right_offset_visible: bool,
) -> Div {
    let mut strip = div()
        .h(px(22.0))
        .w_full()
        .relative()
        .overflow_hidden()
        .keyed_children(ticks, move |tick: AxisTickLabel| {
            let frac = tick.fraction();
            let est_half = (tick.label.len() as f32 * 3.1).min(42.0);
            let mut node = div().absolute().top(px(5.0)).child(
                text(tick.label)
                    .text_size(Property::from_signal(style, |s| {
                        AbsoluteLength::from(s.tick_font_size)
                    }))
                    .text_color(Property::from_signal(style, |s| s.tick_color))
                    .whitespace_nowrap(),
            );
            if frac < 0.06 {
                node = node.left(percent(frac * 100.0));
            } else if frac > 0.94 {
                node = node.right(percent((1.0 - frac) * 100.0));
            } else {
                node = node.left(percent(frac * 100.0)).ml(px(-est_half));
            }
            node
        });
    if left_offset_visible {
        strip = strip.ml(px(50.0));
    }
    if right_offset_visible {
        strip = strip.mr(px(50.0));
    }
    strip
}

fn build_tooltip_shell(
    cx: &mut Context<'_>,
    tooltip_model: Signal<TooltipRenderModel>,
    content: AnyElement,
) -> Div {
    let visible_sig = cx
        .derived(move |r| Ok(r.read(tooltip_model)?.visible))
        .expect("chart tooltip visible");

    div()
        .absolute()
        .pointer_events(PointerEvents::None)
        .z_index(10)
        .visible_when(visible_sig)
        .left(Property::from_signal(tooltip_model, |m| {
            Length::from(px(m.left_px))
        }))
        .top(Property::from_signal(tooltip_model, |m| {
            Length::from(px(m.top_px))
        }))
        .child(content)
}

pub(crate) fn build_tooltip_overlay(
    cx: &mut Context<'_>,
    series_meta: &[(SharedString, Rgba)],
    hit_sig: Signal<Option<ChartHit>>,
    tooltip_model: Signal<TooltipRenderModel>,
    style: Signal<ChartStyle>,
    custom_renderer: Option<ChartTooltipRenderer>,
) -> Div {
    if let Some(render_fn) = custom_renderer {
        let content = render_fn(hit_sig, style, cx);
        build_tooltip_shell(cx, tooltip_model, content)
    } else {
        build_tooltip_card(cx, series_meta, tooltip_model, style)
    }
}

pub(crate) fn build_empty_overlay(
    empty_visible_sig: Signal<bool>,
    empty_label: SharedString,
    empty_content: Option<AnyElement>,
    style_sig: Signal<ChartStyle>,
) -> Div {
    let display = Property::from_signal(empty_visible_sig, |&v| {
        if v { Display::Flex } else { Display::None }
    });
    let mut overlay = div()
        .absolute()
        .inset(px(0.0))
        .display(display)
        .items_center()
        .justify_center();
    if let Some(content) = empty_content {
        overlay = overlay.pointer_events(PointerEvents::Auto).child(content);
    } else {
        overlay = overlay.pointer_events(PointerEvents::None).child(
            text(empty_label)
                .text_size(px(13.0))
                .text_color(Property::from_signal(style_sig, |s| s.tick_color)),
        );
    }
    overlay
}

pub(crate) fn build_tooltip_card(
    cx: &mut Context<'_>,
    series_meta: &[(SharedString, Rgba)],
    tooltip_model: Signal<TooltipRenderModel>,
    style: Signal<ChartStyle>,
) -> Div {
    let header_sig = cx
        .derived(move |r| Ok(r.read(tooltip_model)?.header.clone()))
        .expect("chart tooltip header");

    let mut rows = div().gap(px(4.0));
    for (idx, (name, color)) in series_meta.iter().enumerate() {
        let value_sig = cx
            .derived(move |r| {
                let model = r.read(tooltip_model)?;
                Ok(model
                    .entries
                    .iter()
                    .find(|e| e.series_index == idx)
                    .map_or_else(
                        || SharedString::from_static(""),
                        |e| e.formatted_value.clone(),
                    ))
            })
            .expect("chart tooltip entry");
        let row_display = Property::from_signal(tooltip_model, move |m| {
            if m.entries.iter().any(|e| e.series_index == idx) {
                Display::Flex
            } else {
                Display::None
            }
        });
        rows = rows.child(
            div()
                .display(row_display)
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().w(px(7.0)).h(px(7.0)).rounded(px(2.0)).bg(*color))
                        .child(
                            text(name.clone())
                                .text_size(px(11.5))
                                .text_color(Property::from_signal(style, |s| s.tooltip_text))
                                .whitespace_nowrap(),
                        ),
                )
                .child(
                    text(value_sig)
                        .text_size(px(11.5))
                        .text_color(Property::from_signal(style, |s| s.tooltip_text))
                        .whitespace_nowrap(),
                ),
        );
    }

    let card = div()
        .min_w(px(116.0))
        .px(px(10.0))
        .py(px(8.0))
        .gap(px(5.0))
        .rounded(Property::from_signal(style, |s| {
            AbsoluteLength::from(s.tooltip_radius)
        }))
        .border(px(1.0))
        .border_style(BorderStyle::Solid)
        .border_color(Property::from_signal(style, |s| s.tooltip_border))
        .bg(Property::from_signal(style, |s| {
            Background::Fixed(s.tooltip_bg.clone())
        }))
        .shadow(Property::from_signal(style, |s| {
            Rc::clone(&s.tooltip_shadows)
        }))
        .child(
            text(header_sig)
                .text_size(px(11.0))
                .text_color(Property::from_signal(style, |s| s.tooltip_muted))
                .whitespace_nowrap(),
        )
        .child(rows);
    build_tooltip_shell(cx, tooltip_model, card.into_element())
}

pub(crate) fn paint_grid_and_axes(
    cx: &mut PaintContext<'_>,
    style: &ChartStyle,
    grid: ChartGridConfig,
    x_ticks: &[f32],
    y_ticks: &[f32],
    draw_x_baseline: bool,
    draw_y_baseline: bool,
) -> Result<()> {
    let w = cx.size.width.get();
    let h = cx.size.height.get();
    if w < 1.0 || h < 1.0 {
        return Ok(());
    }
    let mut dashed_quads: Vec<[Origin; 4]> = Vec::new();
    if grid.horizontal {
        let dash = if grid.dashed { style.grid_dash } else { None };
        for &y in y_ticks {
            let yy = y.clamp(0.0, h);
            if let Some(d) = dash {
                append_axis_dash_quads(&mut dashed_quads, 0.0, w, yy, 1.0, true, d);
            } else {
                cx.fill_rect(
                    Origin {
                        x: px(0.0),
                        y: px(yy - 0.5),
                    },
                    Size {
                        width: px(w),
                        height: px(1.0),
                    },
                    style.grid_color,
                )?;
            }
        }
    }
    if grid.vertical {
        let dash = if grid.dashed { style.grid_dash } else { None };
        for &x in x_ticks {
            let xx = x.clamp(0.0, w);
            if let Some(d) = dash {
                append_axis_dash_quads(&mut dashed_quads, 0.0, h, xx, 1.0, false, d);
            } else {
                cx.fill_rect(
                    Origin {
                        x: px(xx - 0.5),
                        y: px(0.0),
                    },
                    Size {
                        width: px(1.0),
                        height: px(h),
                    },
                    style.grid_color,
                )?;
            }
        }
    }
    if !dashed_quads.is_empty() {
        cx.fill_contours(dashed_quads, style.grid_color, FillRule::NonZero)?;
    }
    if draw_x_baseline {
        cx.fill_rect(
            Origin {
                x: px(0.0),
                y: px((h - 1.0).max(0.0)),
            },
            Size {
                width: px(w),
                height: px(1.0),
            },
            style.axis_color,
        )?;
    }
    if draw_y_baseline {
        cx.fill_rect(
            Origin::default(),
            Size {
                width: px(1.0),
                height: px(h),
            },
            style.axis_color,
        )?;
    }
    Ok(())
}

pub(crate) fn paint_right_y_baseline(cx: &mut PaintContext<'_>, style: &ChartStyle) -> Result<()> {
    let w = cx.size.width.get();
    let h = cx.size.height.get();
    if w < 1.0 || h < 1.0 {
        return Ok(());
    }
    cx.fill_rect(
        Origin {
            x: px((w - 1.0).max(0.0)),
            y: px(0.0),
        },
        Size {
            width: px(1.0),
            height: px(h),
        },
        style.axis_color,
    )
}

pub(crate) fn paint_reference_lines(
    cx: &mut PaintContext<'_>,
    style: &ChartStyle,
    lines: &[ChartReferenceLine],
    x_scale: Option<NumericScale>,
    y_scale: NumericScale,
) -> Result<()> {
    let w = cx.size.width.get();
    let h = cx.size.height.get();
    if w < 1.0 || h < 1.0 {
        return Ok(());
    }
    for line in lines {
        if !line.value.is_finite() {
            continue;
        }
        let color = line.color.unwrap_or(style.reference_line_color);
        let dash = line.dash.or(Some(StrokeDash::new(px(5.0), px(4.0))));
        match line.axis {
            ReferenceAxis::Y => {
                let y = y_scale.value_to_px(line.value);
                if y >= -1.0 && y <= h + 1.0 {
                    draw_rule_line(
                        cx,
                        Origin {
                            x: px(0.0),
                            y: px(y),
                        },
                        Origin { x: px(w), y: px(y) },
                        color,
                        px(1.25),
                        dash,
                    )?;
                }
            }
            ReferenceAxis::X => {
                if let Some(xs) = x_scale {
                    let x = xs.value_to_px(line.value);
                    if x >= -1.0 && x <= w + 1.0 {
                        draw_rule_line(
                            cx,
                            Origin {
                                x: px(x),
                                y: px(0.0),
                            },
                            Origin { x: px(x), y: px(h) },
                            color,
                            px(1.25),
                            dash,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn collect_xy_reference_labels(
    lines: &[ChartReferenceLine],
    x_domain: Option<(NumericDomain, AxisScaleKind)>,
    y_domain: (NumericDomain, AxisScaleKind),
    out: &mut Vec<PlotLabelItem>,
) {
    let y_scale = NumericScale::new(y_domain.0, 1.0, 0.0, y_domain.1);
    let x_scale = x_domain.map(|(d, kind)| NumericScale::new(d, 0.0, 1.0, kind));
    for (i, line) in lines.iter().enumerate() {
        if !line.value.is_finite() {
            continue;
        }
        let Some(label) = &line.label else {
            continue;
        };
        match line.axis {
            ReferenceAxis::Y => {
                let y_frac = y_scale.value_to_px(line.value);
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
            ReferenceAxis::X => {
                if let Some(xs) = x_scale {
                    let x_frac = xs.value_to_px(line.value);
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
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PlotLabelAnchor {
    RefHorizontal,
    RefVertical,
    BarVerticalAbove,
    BarVerticalBelow,
    BarHorizontalRight,
    BarHorizontalLeft,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PlotLabelItem {
    pub id: usize,
    pub text: SharedString,
    pub x_frac_bits: u32,
    pub y_frac_bits: u32,
    pub anchor: PlotLabelAnchor,
    pub pill: bool,
}

pub(crate) fn build_plot_labels_overlay(
    labels_sig: Signal<Vec<PlotLabelItem>>,
    style_sig: Signal<ChartStyle>,
) -> Div {
    div()
        .absolute()
        .inset(px(0.0))
        .pointer_events(PointerEvents::None)
        .overflow_hidden()
        .keyed_children(labels_sig, move |item: PlotLabelItem| {
            let x_frac = f32::from_bits(item.x_frac_bits).clamp(0.0, 1.0);
            let y_frac = f32::from_bits(item.y_frac_bits).clamp(0.0, 1.0);
            let est_w = (item.text.len() as f32 * 6.0).clamp(16.0, 96.0);
            let est_half = est_w * 0.5;
            let label_node = if item.pill {
                div()
                    .px(px(5.0))
                    .py(px(1.5))
                    .rounded(px(4.0))
                    .bg(Property::from_signal(style_sig, |s| {
                        Background::Fixed(s.reference_label_bg.clone())
                    }))
                    .child(
                        text(item.text)
                            .text_size(px(10.5))
                            .text_color(Property::from_signal(style_sig, |s| {
                                s.reference_label_text
                            }))
                            .whitespace_nowrap(),
                    )
                    .into_element()
            } else {
                text(item.text)
                    .text_size(px(10.5))
                    .text_color(Property::from_signal(style_sig, |s| s.tick_color))
                    .whitespace_nowrap()
                    .into_element()
            };

            let node = div().absolute().child(label_node);
            match item.anchor {
                PlotLabelAnchor::RefHorizontal => node
                    .right(px(6.0))
                    .top(percent(y_frac * 100.0))
                    .mt(if y_frac < 0.14 { px(4.0) } else { px(-20.0) }),
                PlotLabelAnchor::RefVertical => node
                    .left(percent(x_frac * 100.0))
                    .top(px(4.0))
                    .ml(if x_frac > 0.84 { px(-56.0) } else { px(6.0) }),
                PlotLabelAnchor::BarVerticalAbove => node
                    .left(percent(x_frac * 100.0))
                    .top(percent(y_frac * 100.0))
                    .ml(px(-est_half))
                    .mt(if y_frac < 0.1 { px(2.0) } else { px(-15.0) }),
                PlotLabelAnchor::BarVerticalBelow => node
                    .left(percent(x_frac * 100.0))
                    .top(percent(y_frac * 100.0))
                    .ml(px(-est_half))
                    .mt(if y_frac > 0.9 { px(-15.0) } else { px(2.0) }),
                PlotLabelAnchor::BarHorizontalRight => node
                    .left(percent(x_frac * 100.0))
                    .top(percent(y_frac * 100.0))
                    .ml(if x_frac > 0.88 {
                        px(-est_w - 4.0)
                    } else {
                        px(4.0)
                    })
                    .mt(px(-7.0)),
                PlotLabelAnchor::BarHorizontalLeft => node
                    .left(percent(x_frac * 100.0))
                    .top(percent(y_frac * 100.0))
                    .ml(if x_frac < 0.12 {
                        px(4.0)
                    } else {
                        px(-est_w - 4.0)
                    })
                    .mt(px(-7.0)),
            }
        })
}

pub(crate) fn paint_crosshair(
    cx: &mut PaintContext<'_>,
    style: &ChartStyle,
    hit: &ChartHit,
    draw_markers: bool,
) -> Result<()> {
    let h = cx.size.height.get();
    let x = hit.x_px.clamp(0.0, cx.size.width.get());
    draw_rule_line(
        cx,
        Origin {
            x: px(x),
            y: px(0.0),
        },
        Origin { x: px(x), y: px(h) },
        style.crosshair_color,
        px(1.0),
        style.crosshair_dash,
    )?;
    if draw_markers {
        for entry in &hit.entries {
            let center = Origin {
                x: px(x),
                y: px(entry.y_px),
            };
            cx.fill_circle(center, px(5.0), style.dot_stroke_color)?;
            cx.fill_circle(center, px(3.25), entry.color)?;
        }
    }
    Ok(())
}

fn append_axis_dash_quads(
    out: &mut Vec<[Origin; 4]>,
    start: f32,
    end: f32,
    fixed_coord: f32,
    width: f32,
    horizontal: bool,
    dash: StrokeDash,
) {
    let segs = dash.segments();
    if segs.is_empty() || end <= start || width <= 0.0 || !dash.offset().get().is_finite() {
        return;
    }
    let mut pattern = [0.0_f32; 8];
    let pat_len = if segs.len().is_multiple_of(2) {
        for (i, s) in segs.iter().enumerate() {
            let v = s.get();
            if !v.is_finite() || v < 0.0 {
                return;
            }
            pattern[i] = v;
        }
        segs.len()
    } else {
        for (i, s) in segs.iter().enumerate() {
            let v = s.get();
            if !v.is_finite() || v < 0.0 {
                return;
            }
            pattern[i] = v;
            pattern[i + segs.len()] = v;
        }
        segs.len() * 2
    };

    let cycle: f32 = pattern[..pat_len].iter().sum();
    if cycle <= 0.01 {
        return;
    }
    let half_w = width * 0.5;
    let phase = dash.offset().get().rem_euclid(cycle);
    let mut pos = start - phase;
    let mut idx = 0usize;

    while pos < end {
        let len = pattern[idx];
        let seg_end = pos + len;
        if idx.is_multiple_of(2) && seg_end > start {
            let a = pos.max(start);
            let b = seg_end.min(end);
            if b > a + 0.05 {
                let quad = if horizontal {
                    let y0 = px(fixed_coord - half_w);
                    let y1 = px(fixed_coord + half_w);
                    [
                        Origin { x: px(a), y: y0 },
                        Origin { x: px(b), y: y0 },
                        Origin { x: px(b), y: y1 },
                        Origin { x: px(a), y: y1 },
                    ]
                } else {
                    let x0 = px(fixed_coord - half_w);
                    let x1 = px(fixed_coord + half_w);
                    [
                        Origin { x: x0, y: px(a) },
                        Origin { x: x1, y: px(a) },
                        Origin { x: x1, y: px(b) },
                        Origin { x: x0, y: px(b) },
                    ]
                };
                out.push(quad);
            }
        }
        pos = seg_end;
        idx = (idx + 1) % pat_len;
    }
}

pub(crate) fn draw_rule_line(
    cx: &mut PaintContext<'_>,
    a: Origin,
    b: Origin,
    color: Rgba,
    width: Pixels,
    dash: Option<StrokeDash>,
) -> Result<()> {
    let horizontal = (a.y.get() - b.y.get()).abs() < 0.01;
    let vertical = (a.x.get() - b.x.get()).abs() < 0.01;
    if let Some(dash) = dash {
        if horizontal {
            let mut quads = Vec::with_capacity(64);
            append_axis_dash_quads(
                &mut quads,
                a.x.get().min(b.x.get()),
                a.x.get().max(b.x.get()),
                a.y.get(),
                width.get(),
                true,
                dash,
            );
            return if quads.is_empty() {
                Ok(())
            } else {
                cx.fill_contours(quads, color, FillRule::NonZero)
            };
        }
        if vertical {
            let mut quads = Vec::with_capacity(64);
            append_axis_dash_quads(
                &mut quads,
                a.y.get().min(b.y.get()),
                a.y.get().max(b.y.get()),
                a.x.get(),
                width.get(),
                false,
                dash,
            );
            return if quads.is_empty() {
                Ok(())
            } else {
                cx.fill_contours(quads, color, FillRule::NonZero)
            };
        }
        let stroke = Stroke::new(width).with_cap(LineCap::Butt).with_dash(dash);
        cx.stroke_polyline([a, b], stroke, color)
    } else if horizontal {
        let min_x = a.x.get().min(b.x.get());
        let len = (a.x.get() - b.x.get()).abs();
        cx.fill_rect(
            Origin {
                x: px(min_x),
                y: px(a.y.get() - width.get() * 0.5),
            },
            Size {
                width: px(len),
                height: width,
            },
            color,
        )
    } else if vertical {
        let min_y = a.y.get().min(b.y.get());
        let len = (a.y.get() - b.y.get()).abs();
        cx.fill_rect(
            Origin {
                x: px(a.x.get() - width.get() * 0.5),
                y: px(min_y),
            },
            Size {
                width,
                height: px(len),
            },
            color,
        )
    } else {
        cx.stroke_polyline([a, b], Stroke::new(width).with_cap(LineCap::Butt), color)
    }
}

pub(crate) fn bind_focus_outline(plot: Div, active_ring: Signal<FocusRingStyle>) -> Div {
    plot.outline_style(Property::from_signal(active_ring, |r| r.style))
        .outline_width(Property::from_signal(active_ring, |r| {
            AbsoluteLength::from(r.width)
        }))
        .outline_offset(Property::from_signal(active_ring, |r| {
            AbsoluteLength::from(r.offset)
        }))
        .outline_color(Property::from_signal(active_ring, |r| r.color))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn assemble_chart_shell(
    height: Length,
    style: Signal<ChartStyle>,
    legend_bar: Option<AnyElement>,
    legend_pos: ChartLegendPosition,
    y_strip: Option<Div>,
    y_right_strip: Option<Div>,
    plot_area: Div,
    x_strip: Option<Div>,
    accessible_label: SharedString,
    user_style: StyleRefinement,
    decorator: Option<ChartDecorator>,
    cx: &mut Context<'_>,
) -> AnyElement {
    let mut middle = div()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex_row()
        .items_stretch();
    if let Some(y) = y_strip {
        middle = middle.child(y);
    }
    middle = middle.child(plot_area.flex_1().h_full());
    if let Some(yr) = y_right_strip {
        middle = middle.child(yr);
    }

    let mut body = div().w_full().h_full().flex_1().gap(px(8.0));
    match legend_pos {
        ChartLegendPosition::Top => {
            if let Some(bar) = legend_bar {
                body = body.child(bar);
            }
            body = body.child(middle);
            if let Some(x) = x_strip {
                body = body.child(x);
            }
        }
        ChartLegendPosition::Bottom => {
            body = body.child(middle);
            if let Some(x) = x_strip {
                body = body.child(x);
            }
            if let Some(bar) = legend_bar {
                body = body.child(bar);
            }
        }
        ChartLegendPosition::None => {
            body = body.child(middle);
            if let Some(x) = x_strip {
                body = body.child(x);
            }
        }
    }

    let mut root = div()
        .h(height)
        .w_full()
        .role(Role::Region)
        .label(accessible_label)
        .bind_base_style(style, true, |s, st| {
            st.rounded(s.radius)
                .border(s.border_width)
                .border_style(BorderStyle::Solid)
                .border_color(s.border_color)
                .bg(Background::Fixed(s.bg.clone()))
                .pt(s.padding.top)
                .pr(s.padding.right)
                .pb(s.padding.bottom)
                .pl(s.padding.left)
        })
        .child(body);

    root.style().refine(&user_style);
    if let Some(decorator) = decorator {
        return decorator(root, cx).unwrap_or_else(|_| div().w(px(0.0)).into_element());
    }
    root.into_element()
}
