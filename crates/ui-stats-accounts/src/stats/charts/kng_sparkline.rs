use dioxus::prelude::*;

use super::kng_line_area_chart::{DotLook, LineLook, line_parts};
use super::layout::{LineLayout, Size};
use super::stage::{Spots, Stage, use_chart, use_room};
use crate::stats::use_stats_data::TimePoint;

/// A small line with no axes and no tooltip, for a tile. It draws nothing with fewer than two points.
#[component]
pub fn KngSparkline(
    points: Vec<TimePoint>,
    /// The name of the CSS property with its color.
    color_var: String,
    #[props(default = "h-7 w-full")] class: &'static str,
    /// False while the window changes its size.
    #[props(default = true)]
    animate: bool,
) -> Element {
    let room = use_room();
    if points.len() < 2 {
        return rsx! {};
    }
    let chart = room.draw(|size| {
        rsx! {
            SparkStage { size, points, color_var, animate }
        }
    });
    rsx! {
        div { class, aria_hidden: "true", {chart} }
    }
}

#[component]
fn SparkStage(size: Size, points: Vec<TimePoint>, color_var: String, animate: bool) -> Element {
    let chart = use_chart();
    let layout = LineLayout::bare(size, &points);
    let look = LineLook {
        color_var,
        width: "1.5",
        opacity: "0.12",
        // What Recharts draws when nobody asks for another.
        dot: DotLook {
            radius: "4",
            stroke: "#fff",
        },
        is_clipped: false,
    };
    let layers = line_parts(&chart, &layout, &points, look, animate);
    Stage {
        size,
        plot: layout.field.plot,
        spots: Spots::Buckets(layout.field),
        tips: None,
        onclick: None,
        layers,
    }
    .draw(&chart)
}
