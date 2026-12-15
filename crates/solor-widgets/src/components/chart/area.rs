//! Interactive [`AreaChart`] supporting translucent gradient fills, stacked bands,
//! LTTB downsampling, streaming data, reference lines, and horizontal zoom/pan.
use anyhow::Result;
use solor::{
    AnyElement, Context, Div, IntoElement, Length, ReadContext, Render, SharedString,
    StyleRefinement, Styled, px,
};

pub use super::xy::AreaStackMode;
use super::{
    data::{ChartReferenceLine, ChartSeries, CurveMode},
    frame::{
        ChartAxisConfig, ChartDecorator, ChartGridConfig, ChartHit, ChartHoverCallback,
        ChartLegendPosition, ChartStyleHook,
    },
    viewport::ChartViewportState,
    xy::{XyChartConfig, XyPlotKind, render_xy_chart},
};
use crate::appearance::{ChartStyle, WidgetThemeRuntime};

/// Interactive XY area chart supporting overlapping gradient fills and cumulative stacking.
pub struct AreaChart {
    cfg: XyChartConfig,
    stack_mode: AreaStackMode,
    fill_opacity: f32,
}

impl AreaChart {
    /// Creates an [`AreaChart`] plotting the supplied `series`.
    pub fn new(series: impl IntoIterator<Item = ChartSeries>) -> Self {
        let stack_mode = AreaStackMode::None;
        let fill_opacity = 0.28;
        Self {
            cfg: XyChartConfig {
                kind: XyPlotKind::Area {
                    stack_mode,
                    default_fill_opacity: fill_opacity,
                },
                series: series.into_iter().collect(),
                curve: CurveMode::Linear,
                max_render_points: 512,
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
                accessible_label: SharedString::from_static("Area chart"),
                on_hover: None,
                variant: None,
                theme: None,
                user_style: StyleRefinement::default(),
                style_hook: None,
                decorator: None,
            },
            stack_mode,
            fill_opacity,
        }
    }

    /// Appends one additional [`ChartSeries`].
    pub fn series(mut self, series: ChartSeries) -> Self {
        self.cfg.series.push(series);
        self
    }

    /// Sets overlapping (`None`) or cumulative (`Stacked`) multi-series area layout.
    pub fn stack_mode(mut self, mode: AreaStackMode) -> Self {
        self.stack_mode = mode;
        self.cfg.kind = XyPlotKind::Area {
            stack_mode: mode,
            default_fill_opacity: self.fill_opacity,
        };
        self
    }

    /// Sets the default top fill opacity (`0.0..=1.0`) for series that do not override it.
    pub fn fill_opacity(mut self, opacity: f32) -> Self {
        self.fill_opacity = opacity.clamp(0.0, 1.0);
        self.cfg.kind = XyPlotKind::Area {
            stack_mode: self.stack_mode,
            default_fill_opacity: self.fill_opacity,
        };
        self
    }

    /// Sets the interpolation curve mode (`Linear`, `Smooth`, `StepAfter`, `StepBefore`).
    pub fn curve(mut self, curve: CurveMode) -> Self {
        self.cfg.curve = curve;
        self
    }

    /// Sets the maximum point budget per series passed to LTTB downsampling (default `512`).
    pub fn max_render_points(mut self, count: usize) -> Self {
        self.cfg.max_render_points = count.max(16);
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

    /// Enables or disables the floating hover/scrub tooltip card.
    pub fn tooltip(mut self, enabled: bool) -> Self {
        self.cfg.tooltip = enabled;
        self
    }

    /// Adds a threshold or marker [`ChartReferenceLine`] across the plot area.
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

    /// Sets the placeholder text displayed when no finite samples exist.
    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cfg.empty_label = label.into();
        self
    }

    /// Sets the accessibility label reported on the chart region.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cfg.accessible_label = label.into();
        self
    }

    /// Registers a callback invoked when pointer hover or keyboard inspection changes.
    pub fn on_hover(
        mut self,
        f: impl Fn(Option<&ChartHit>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.cfg.on_hover = Some(std::rc::Rc::new(f) as ChartHoverCallback);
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
        self.cfg.style_hook = Some(std::rc::Rc::new(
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
        self.cfg.style_hook = Some(std::rc::Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.cfg.decorator = Some(Box::new(f) as ChartDecorator);
        self
    }
}

impl Styled for AreaChart {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.cfg.user_style
    }
}

impl Render for AreaChart {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        render_xy_chart(self.cfg, cx)
    }
}
