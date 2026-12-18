//! High-performance themed chart components ([`LineChart`], [`AreaChart`], [`BarChart`],
//! [`PieChart`], [`DonutChart`], [`ScatterChart`], [`Sparkline`])
//! with LTTB downsampling, bounded streaming buffers, dashed gridlines/reference lines,
//! interactive tooltips, and pointer-anchored zoom/pan.

pub mod area;
pub mod bar;
pub mod data;
pub mod downsample;
pub mod frame;
pub mod line;
pub mod pie;
pub mod scale;
pub mod scatter;
pub mod sparkline;
pub mod viewport;
mod xy;

pub use area::{AreaChart, AreaStackMode};
pub use bar::{BarChart, BarLayout, BarOrientation};
pub use data::{
    BarCategories, BarSeries, BarValues, ChartDataSource, ChartPoint, ChartReadContext,
    ChartReferenceLine, ChartSeries, ChartStream, ChartYAxis, CurveMode, ReferenceAxis,
};
pub use downsample::{
    build_polyline_points, lttb_downsample, split_finite_runs, visible_slice_indices,
};
pub use frame::{
    ChartAxisConfig, ChartGridConfig, ChartHit, ChartHitEntry, ChartLayerPainter, ChartLegendItem,
    ChartLegendPosition, ChartLegendRenderer, ChartPaintArea, ChartSeriesVisibility,
    ChartTooltipRenderer,
};
pub use line::LineChart;
pub use pie::{DonutChart, PieChart, PieHit, PieSlice};
pub use scale::{
    AxisScaleKind, BandScale, LinearScale, NumericDomain, NumericScale, PointScale, axis_ticks,
    format_tick_value, log_ticks, nice_ticks,
};
pub use scatter::{
    ScatterChart, ScatterDataSource, ScatterMarkerShape, ScatterPoint, ScatterSeries,
};
pub use sparkline::{Sparkline, SparklineData, SparklineHit, SparklineKind};
pub use viewport::{ChartViewport, ChartViewportState};
