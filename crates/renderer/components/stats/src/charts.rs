//! The four charts of the dashboard and their tooltip: `src/renderer/components/stats/charts/`.
//!
//! The original draws them with Recharts. [`kangentic_charts`] stands in for it, and gets the data,
//! the colors and the tooltip from here.

pub mod chart_tooltip;
pub mod kng_bar_chart;
pub mod kng_donut;
pub mod kng_line_area_chart;
pub mod kng_sparkline;

pub use kangentic_charts::{layout, motion, number, pointing, shapes, stage, ticks};

use crate::use_stats_data::{DonutSlice, ModelStackRow, ModelStackSeries, TimePoint};

/// The lines of the grid and of the axis under a chart.
const EDGE: &str = "var(--kng-edge-subtle)";
/// The labels of the axes, and the line through the point that is pointed at.
const FAINT: &str = "var(--kng-fg-faint)";

impl layout::Valued for TimePoint {
    fn x(&self) -> f64 {
        self.x
    }

    fn y(&self) -> f64 {
        self.y
    }
}

impl layout::Stack<ModelStackSeries> for ModelStackRow {
    fn x(&self) -> f64 {
        self.x
    }

    fn value_of(&self, series: &ModelStackSeries) -> f64 {
        self.value(&series.key)
    }
}

impl layout::Slice for DonutSlice {
    fn id(&self) -> &str {
        &self.id
    }

    fn value(&self) -> f64 {
        self.value
    }
}
