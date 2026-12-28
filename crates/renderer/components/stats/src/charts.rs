//! The four charts of the dashboard and their tooltip: `src/renderer/components/stats/charts/`.
//!
//! The original draws them with Recharts. This is the part of it that they use, written by hand, and it gives the
//! same elements. No chart library for Rust draws those.
//!
//! [`ticks`], [`shapes`], [`layout`], [`motion`] and [`pointing`] are plain functions. [`stage`] draws what the
//! four have in common.

pub mod chart_tooltip;
pub mod kng_bar_chart;
pub mod kng_donut;
pub mod kng_line_area_chart;
pub mod kng_sparkline;
pub mod layout;
pub mod motion;
pub mod pointing;
pub mod shapes;
pub mod stage;
pub mod ticks;

pub use kangentic_ui_utils_text::number;
