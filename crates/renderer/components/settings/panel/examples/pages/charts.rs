//! The charts with the data and the sizes of `examples/original/charts.tsx`. `tests/drawn/` draws the same ones.

use dioxus::prelude::*;
use kangentic_ui_settings_panel::stats::charts::kng_bar_chart::KngBarChart;
use kangentic_ui_settings_panel::stats::charts::kng_donut::KngDonut;
use kangentic_ui_settings_panel::stats::charts::kng_line_area_chart::KngLineAreaChart;
use kangentic_ui_settings_panel::stats::charts::kng_sparkline::KngSparkline;
use kangentic_ui_settings_panel::stats::charts::number::text;
use kangentic_ui_settings_panel::stats::charts::stage::Format;
use kangentic_ui_settings_panel::stats::use_stats_data::{
    DonutSlice, ModelStackRow, ModelStackSeries, TimePoint,
};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Input {
    pub name: String,
    pub width: f64,
    pub height: f64,
    #[serde(flatten)]
    pub drawing: Drawing,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "chart", rename_all = "lowercase")]
pub enum Drawing {
    Bar {
        series: Vec<ModelStackSeries>,
        rows: Vec<ModelStackRow>,
        y: Kind,
    },
    Area {
        points: Vec<TimePoint>,
        y: Kind,
        x: Kind,
        #[serde(rename = "yDomain")]
        y_domain: Option<(f64, f64)>,
    },
    Donut {
        slices: Vec<DonutSlice>,
        highlighted: Option<String>,
        y: Kind,
    },
    Spark {
        points: Vec<TimePoint>,
    },
}

/// `Format` in `charts.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Plain,
    Cost,
    Percent,
    Hour,
    Day,
}

impl Kind {
    fn format(self) -> Format {
        const DAY: f64 = 86_400_000.0;
        Format::new(move |value| match self {
            Self::Plain => text(value),
            Self::Cost => format!("${value:.2}"),
            Self::Percent => format!("{}%", text((value * 1000.0).round() / 10.0)),
            Self::Hour => {
                let minutes = (value.rem_euclid(DAY) / 60_000.0).floor();
                format!("{:02}:{:02}", (minutes / 60.0).floor(), minutes % 60.0)
            }
            // The cases start on the first of June in 2026.
            Self::Day => format!("Jun {}", (value / DAY).floor() - 20_605.0 + 1.0),
        })
    }
}

/// The chart of one case. `onclicked` gets the bucket a click opens.
#[component]
pub fn CaseChart(input: Input, animate: bool, onclicked: EventHandler<f64>) -> Element {
    let aria_label = input.name;
    match input.drawing {
        Drawing::Bar { series, rows, y } => rsx! {
            KngBarChart {
                series,
                rows,
                y_formatter: y.format(),
                aria_label,
                on_bucket_click: onclicked,
                animate,
            }
        },
        Drawing::Area {
            points,
            y,
            x,
            y_domain,
        } => rsx! {
            KngLineAreaChart {
                points,
                color_var: "--kng-accent",
                y_formatter: y.format(),
                x_formatter: x.format(),
                series_label: "Tokens",
                aria_label,
                on_bucket_click: onclicked,
                animate,
                y_domain,
            }
        },
        Drawing::Donut {
            slices,
            highlighted,
            y,
        } => rsx! {
            KngDonut {
                slices,
                center_value: "100",
                center_label: "Total",
                value_formatter: y.format(),
                aria_label,
                highlighted_slice_id: highlighted,
                animate,
            }
        },
        Drawing::Spark { points } => rsx! {
            KngSparkline { points, color_var: "--kng-chart-1", animate }
        },
    }
}
