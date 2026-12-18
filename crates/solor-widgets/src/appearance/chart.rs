//! Typed visual appearance specs and styles for chart widgets
//! (`LineChart`, `AreaChart`, `BarChart`, `PieChart`, `DonutChart`, `ScatterChart`, `Sparkline`).
use std::rc::Rc;

use solor::{
    Edges, Fill, Pixels, Rgba, StrokeDash, px, rgb,
    style::{BorderStyle, BoxShadow},
};

use super::{FocusRingStyle, ThemeMode, ThemePalette, color_mix, color_with_alpha};

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

/// Immutable configuration passed to [`super::WidgetTheme::chart_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartSpec<'a> {
    /// Optional named variant (`"default"`, `"card"`, `"plain"`).
    pub variant: Option<&'a str>,
}

/// Complete resolved visual style for chart widgets
/// ([`crate::LineChart`], [`crate::AreaChart`], [`crate::BarChart`], [`crate::PieChart`],
/// [`crate::DonutChart`], [`crate::ScatterChart`], [`crate::Sparkline`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ChartStyle {
    /// Outer container background fill.
    pub bg: Fill,
    /// Outer container border color.
    pub border_color: Rgba,
    /// Outer container border width.
    pub border_width: Pixels,
    /// Outer container corner radius.
    pub radius: Pixels,
    /// Inner padding around legend, axes, and plot viewport.
    pub padding: Edges,
    /// Focus-visible outline around the interactive plot viewport.
    pub focus_ring: FocusRingStyle,
    /// Background fill inside the plot viewport.
    pub plot_bg: Fill,
    /// Gridline stroke color.
    pub grid_color: Rgba,
    /// Optional repeating dash pattern for interior gridlines.
    pub grid_dash: Option<StrokeDash>,
    /// Axis baseline stroke color.
    pub axis_color: Rgba,
    /// Axis tick and label text color.
    pub tick_color: Rgba,
    /// Font size for axis tick labels.
    pub tick_font_size: Pixels,
    /// Vertical/horizontal inspection crosshair color.
    pub crosshair_color: Rgba,
    /// Optional repeating dash pattern for the inspection crosshair.
    pub crosshair_dash: Option<StrokeDash>,
    /// Category highlight band fill behind hovered bars.
    pub bar_hover_fill: Rgba,
    /// Outer ring border color drawn around highlighted data point markers.
    pub dot_stroke_color: Rgba,
    /// Legend active item text color.
    pub legend_text: Rgba,
    /// Legend hidden/muted item text color.
    pub legend_muted: Rgba,
    /// Font size for legend labels.
    pub legend_font_size: Pixels,
    /// Floating tooltip card background fill.
    pub tooltip_bg: Fill,
    /// Floating tooltip card border color.
    pub tooltip_border: Rgba,
    /// Primary tooltip text color.
    pub tooltip_text: Rgba,
    /// Secondary tooltip header/muted text color.
    pub tooltip_muted: Rgba,
    /// Floating tooltip corner radius.
    pub tooltip_radius: Pixels,
    /// Drop shadows beneath the floating tooltip card.
    pub tooltip_shadows: Rc<[BoxShadow]>,
    /// Default reference line stroke color when a reference line does not override it.
    pub reference_line_color: Rgba,
    /// Default pill background for reference line labels.
    pub reference_label_bg: Fill,
    /// Default text color for reference line labels.
    pub reference_label_text: Rgba,
    /// Categorical multi-series color cycle used when series do not set an explicit color.
    pub series_colors: [Rgba; 8],
}

impl ChartStyle {
    /// Derives a clean, theme-aware chart style from `palette`, `mode`, and `spec`.
    pub fn from_palette(palette: ThemePalette, mode: ThemeMode, spec: ChartSpec<'_>) -> Self {
        let is_plain = spec.variant == Some("plain");
        let is_card = spec.variant == Some("card");
        let (bg, border_color, border_width, radius, padding) = if is_plain {
            (
                Fill::Solid(TRANSPARENT),
                TRANSPARENT,
                px(0.0),
                px(0.0),
                Edges::all(px(4.0)),
            )
        } else if is_card {
            (
                Fill::Solid(palette.surface_raised),
                palette.border,
                px(1.0),
                px(14.0),
                Edges::all(px(16.0)),
            )
        } else {
            (
                Fill::Solid(palette.surface),
                palette.border,
                px(1.0),
                px(12.0),
                Edges::all(px(14.0)),
            )
        };

        let tooltip_tint = if mode.is_dark() {
            Rgba::new(0, 0, 0, 136)
        } else {
            Rgba::new(15, 23, 42, 34)
        };
        let tooltip_shadows = Rc::from([
            BoxShadow {
                x: px(0.0).into(),
                y: px(6.0).into(),
                blur: px(16.0).into(),
                spread: px(0.0).into(),
                color: tooltip_tint,
                inset: false,
            },
            BoxShadow {
                x: px(0.0).into(),
                y: px(2.0).into(),
                blur: px(5.0).into(),
                spread: px(0.0).into(),
                color: color_with_alpha(tooltip_tint, 0.5),
                inset: false,
            },
        ]);

        let series_colors = if mode.is_dark() {
            [
                palette.primary,
                palette.success,
                palette.warning,
                palette.accent,
                rgb(0x38bdf8),
                rgb(0xf472b6),
                rgb(0x2dd4bf),
                rgb(0xfb923c),
            ]
        } else {
            [
                palette.primary,
                palette.success,
                palette.warning,
                palette.accent,
                rgb(0x0284c7),
                rgb(0xdb2777),
                rgb(0x0d9488),
                rgb(0xea580c),
            ]
        };

        let grid_color =
            color_with_alpha(palette.divider, if mode.is_dark() { 0.55 } else { 0.85 });
        let crosshair_color = color_with_alpha(
            palette.foreground_secondary,
            if mode.is_dark() { 0.65 } else { 0.5 },
        );
        let ref_color = color_with_alpha(palette.error, 0.85);

        Self {
            bg,
            border_color,
            border_width,
            radius,
            padding,
            focus_ring: FocusRingStyle {
                style: BorderStyle::Solid,
                width: px(2.0),
                offset: px(2.0),
                color: palette.focus_ring,
            },
            plot_bg: Fill::Solid(TRANSPARENT),
            grid_color,
            grid_dash: Some(StrokeDash::new(px(4.0), px(4.0))),
            axis_color: palette.border,
            tick_color: palette.foreground_muted,
            tick_font_size: px(11.0),
            crosshair_color,
            crosshair_dash: Some(StrokeDash::new(px(3.0), px(3.0))),
            bar_hover_fill: color_with_alpha(
                palette.foreground,
                if mode.is_dark() { 0.06 } else { 0.045 },
            ),
            dot_stroke_color: palette.surface,
            legend_text: palette.foreground,
            legend_muted: palette.foreground_disabled,
            legend_font_size: px(12.0),
            tooltip_bg: Fill::Solid(color_mix(
                palette.surface_raised,
                palette.surface,
                if mode.is_dark() { 0.1 } else { 0.0 },
            )),
            tooltip_border: palette.border,
            tooltip_text: palette.foreground,
            tooltip_muted: palette.foreground_secondary,
            tooltip_radius: px(8.0),
            tooltip_shadows,
            reference_line_color: ref_color,
            reference_label_bg: Fill::Solid(color_with_alpha(ref_color, 0.14)),
            reference_label_text: ref_color,
            series_colors,
        }
    }

    /// Returns the cyclic default categorical color for `index`.
    pub fn series_color(&self, index: usize) -> Rgba {
        self.series_colors[index % self.series_colors.len()]
    }
}
