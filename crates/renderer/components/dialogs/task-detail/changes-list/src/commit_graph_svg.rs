//! The lines and dots beside a list of commits: `CommitGraphSvg.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_hooks::commit_graph_layout::{
    CommitGraphEdge, CommitGraphLayout, CommitGraphNode,
};
use kangentic_ui_stores::Shared;

/// A dot is in the middle of the row of its commit, so the rows have this height too.
pub const ROW_HEIGHT_PX: f64 = 44.0;
pub const LANE_WIDTH_PX: f64 = 18.0;
const NODE_RADIUS_PX: f64 = 4.5;
const TIP_RING_RADIUS_PX: f64 = 7.0;

/// The colors of the lanes, over and over.
pub const LANE_COLORS: [&str; 8] = [
    "#60a5fa", "#f472b6", "#34d399", "#fbbf24", "#a78bfa", "#fb923c", "#22d3ee", "#f87171",
];

#[must_use]
pub fn lane_color(lane: usize) -> &'static str {
    LANE_COLORS[lane % LANE_COLORS.len()]
}

fn lane_center_x(lane: usize) -> f64 {
    lane as f64 * LANE_WIDTH_PX + LANE_WIDTH_PX / 2.0
}

fn row_center_y(row: usize) -> f64 {
    row as f64 * ROW_HEIGHT_PX + ROW_HEIGHT_PX / 2.0
}

fn path_of(edge: &CommitGraphEdge) -> String {
    let (from_x, from_y) = (lane_center_x(edge.from_lane), row_center_y(edge.from_row));
    let to_x = lane_center_x(edge.to_lane);
    let to_y = if edge.dangling_parent {
        edge.to_row as f64 * ROW_HEIGHT_PX
    } else {
        row_center_y(edge.to_row)
    };
    if edge.from_lane == edge.to_lane {
        return format!("M {from_x} {from_y} L {to_x} {to_y}");
    }
    let middle = f64::midpoint(from_y, to_y);
    format!("M {from_x} {from_y} C {from_x} {middle}, {to_x} {middle}, {to_x} {to_y}")
}

fn dot(node: &CommitGraphNode, tip_hash: Option<&str>) -> Element {
    let (cx, cy) = (lane_center_x(node.lane), row_center_y(node.row));
    let color = lane_color(node.lane);
    rsx! {
        g { key: "{node.hash}",
            if tip_hash == Some(&*node.hash) {
                circle {
                    cx: "{cx}",
                    cy: "{cy}",
                    r: "{TIP_RING_RADIUS_PX}",
                    fill: "none",
                    stroke: color,
                    stroke_width: "1.5",
                    opacity: "0.6",
                }
            }
            circle { cx: "{cx}", cy: "{cy}", r: "{NODE_RADIUS_PX}", fill: color }
        }
    }
}

/// `tip_hash` is the commit `HEAD` is on, and gets a ring. With `max_lanes` the lanes after those are cut off.
#[component]
pub fn CommitGraphSvg(
    layout: Shared<CommitGraphLayout>,
    tip_hash: Option<String>,
    max_lanes: Option<usize>,
) -> Element {
    let lanes = max_lanes.map_or(layout.lane_count, |most| layout.lane_count.min(most));
    let width = LANE_WIDTH_PX.max(lanes as f64 * LANE_WIDTH_PX);
    let height = layout.nodes.len() as f64 * ROW_HEIGHT_PX;
    rsx! {
        svg {
            width: "{width}",
            height: "{height}",
            view_box: "0 0 {width} {height}",
            class: "block shrink-0",
            role: "img",
            "aria-label": t!("Commit graph"),
            "data-testid": "commit-graph-svg",
            // A line has the color of the lane its parent is in, and the dots lie over the lines.
            for (index , edge) in layout.edges.iter().enumerate() {
                path {
                    key: "edge-{index}",
                    d: path_of(edge),
                    fill: "none",
                    stroke: lane_color(edge.to_lane),
                    stroke_width: "1.5",
                    stroke_linecap: "round",
                    opacity: if edge.dangling_parent { "0.5" } else { "0.85" },
                    stroke_dasharray: edge.dangling_parent.then_some("2 3"),
                }
            }
            for node in &layout.nodes {
                {dot(node, tip_hash.as_deref())}
            }
        }
    }
}
