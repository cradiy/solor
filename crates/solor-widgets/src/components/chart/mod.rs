//! High-performance themed chart components ([`LineChart`], [`AreaChart`], [`BarChart`])
//! with LTTB downsampling, bounded streaming buffers, dashed gridlines/reference lines,
//! interactive tooltips, and pointer-anchored zoom/pan.

pub mod area;
pub mod bar;
pub mod data;
pub mod downsample;
pub mod frame;
pub mod line;
pub mod scale;
pub mod viewport;
mod xy;

pub use area::{AreaChart, AreaStackMode};
pub use bar::{BarChart, BarLayout, BarOrientation};
pub use data::{
    BarCategories, BarSeries, BarValues, ChartDataSource, ChartPoint, ChartReadContext,
    ChartReferenceLine, ChartSeries, ChartStream, CurveMode, ReferenceAxis,
};
pub use downsample::{
    build_polyline_points, lttb_downsample, split_finite_runs, visible_slice_indices,
};
pub use frame::{ChartAxisConfig, ChartGridConfig, ChartHit, ChartHitEntry, ChartLegendPosition};
pub use line::LineChart;
pub use scale::{BandScale, LinearScale, NumericDomain, PointScale, format_tick_value, nice_ticks};
pub use viewport::{ChartViewport, ChartViewportState};
