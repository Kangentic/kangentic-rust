//! The line of a link on the canvas, and the one that is being drawn.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_flow_canvas::geometry::{Side, bezier_path};
use kangentic_flow_canvas::{ConnectionLineView, EdgeView, FlowEdge};
use kangentic_shared_types::Number;
use kangentic_ui_board::workflow::workflow_links_geometry::{
    ARROWHEAD_PATH, ARROWHEAD_STROKES, arrowhead_length,
};

use crate::canvas::workflow_layout::{PORT_OFFSET_Y, Point, smooth_path};

/// How a line stands to the card that is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowLinkRelation {
    Blocker,
    Dependent,
    Muted,
}

/// What the line of a link shows.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowEdgeData {
    pub waypoints: Vec<Point>,
    pub satisfied: bool,
    pub relation: Option<WorkflowLinkRelation>,
    pub fresh: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MarkerColor {
    Active,
    Faint,
    Muted,
    Accent,
}

impl MarkerColor {
    const ALL: [Self; 4] = [Self::Active, Self::Faint, Self::Muted, Self::Accent];

    const fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Faint => "faint",
            Self::Muted => "muted",
            Self::Accent => "accent",
        }
    }

    const fn color(self) -> &'static str {
        match self {
            Self::Active => "var(--color-active)",
            Self::Faint => "var(--color-fg-faint)",
            Self::Muted => "var(--color-fg-muted)",
            Self::Accent => "var(--color-accent-fg)",
        }
    }
}

/// The arrowheads the lines end on.
#[component]
pub fn WorkflowEdgeMarkers() -> Element {
    rsx! {
        svg {
            width: "0",
            height: "0",
            class: "absolute",
            "aria-hidden": "true",
            defs {
                for color in MarkerColor::ALL {
                    marker {
                        key: "{color.name()}",
                        id: "workflow-link-{color.name()}",
                        view_box: "0 0 10 10",
                        ref_x: "0",
                        ref_y: "5",
                        marker_width: "{ARROWHEAD_STROKES}",
                        marker_height: "{ARROWHEAD_STROKES}",
                        orient: "auto",
                        path { d: ARROWHEAD_PATH, fill: color.color() }
                    }
                }
            }
        }
    }
}

struct LinkLook {
    color: MarkerColor,
    width: f64,
    opacity: f64,
    flowing: bool,
    state: &'static str,
}

fn look_of(satisfied: bool, relation: Option<WorkflowLinkRelation>, fresh: bool) -> LinkLook {
    let state = match (fresh, satisfied) {
        (true, _) => "fresh",
        (false, true) => "satisfied",
        (false, false) => "pending",
    };
    let look = |color, width, opacity, flowing| LinkLook {
        color,
        width,
        opacity,
        flowing,
        state,
    };
    let or_active = |other| {
        if satisfied {
            MarkerColor::Active
        } else {
            other
        }
    };
    if fresh {
        return look(MarkerColor::Accent, 2.0, 1.0, false);
    }
    match relation {
        Some(WorkflowLinkRelation::Blocker) => look(or_active(MarkerColor::Muted), 2.0, 1.0, true),
        Some(WorkflowLinkRelation::Dependent) => look(MarkerColor::Accent, 2.0, 1.0, true),
        Some(WorkflowLinkRelation::Muted) => look(or_active(MarkerColor::Faint), 1.5, 0.2, false),
        None => {
            let opacity = if satisfied { 0.45 } else { 0.7 };
            look(or_active(MarkerColor::Faint), 1.5, opacity, false)
        }
    }
}

const fn relation_name(relation: Option<WorkflowLinkRelation>) -> &'static str {
    match relation {
        Some(WorkflowLinkRelation::Blocker) => "blocker",
        Some(WorkflowLinkRelation::Dependent) => "dependent",
        Some(WorkflowLinkRelation::Muted) => "muted",
        None => "none",
    }
}

/// What the canvas draws a line with.
pub fn workflow_edge(view: EdgeView<WorkflowEdgeData>) -> Element {
    rsx! {
        WorkflowEdge { edge: view.edge, start: view.start, end: view.end }
    }
}

#[component]
pub fn WorkflowEdge(edge: Rc<FlowEdge<WorkflowEdgeData>>, start: Point, end: Point) -> Element {
    let data = &edge.data;
    let look = look_of(data.satisfied, data.relation, data.fresh);
    let mut points = vec![start];
    points.extend(&data.waypoints);
    points.push(end);
    let path = smooth_path(&points, arrowhead_length(look.width));
    let class = if look.flowing {
        "react-flow__edge-path workflow-link-flow"
    } else {
        "react-flow__edge-path"
    };
    let [width, opacity] = [look.width, look.opacity].map(Number::new);
    rsx! {
        path {
            id: edge.id.clone(),
            marker_end: "url(#workflow-link-{look.color.name()})",
            "data-link-state": look.state,
            "data-link-relation": relation_name(data.relation),
            style: "stroke: {look.color.color()}; stroke-width: {width}; stroke-linecap: round; opacity: {opacity};",
            d: path.clone(),
            fill: "none",
            class,
        }
        path {
            d: path,
            fill: "none",
            stroke_opacity: "0",
            stroke_width: "20",
            class: "react-flow__edge-interaction",
        }
    }
}

const PORT_RADIUS: f64 = 5.0;

/// What the canvas draws the line of a new link with.
pub fn workflow_connection_line(view: ConnectionLineView) -> Element {
    rsx! {
        WorkflowConnectionLine {
            start: view.start,
            start_side: view.start_side,
            end: view.end,
            end_side: view.end_side,
            card: view.card,
        }
    }
}

/// The line of a link that is being drawn. `card` is the corner of the card it may end at.
#[component]
pub fn WorkflowConnectionLine(
    start: Point,
    start_side: Side,
    end: Point,
    end_side: Side,
    card: Option<Point>,
) -> Element {
    let target = card.map_or(end, |card| Point {
        x: card.x,
        y: card.y + PORT_OFFSET_Y,
    });
    let origin = match start_side {
        Side::Right => start.x - PORT_RADIUS,
        Side::Left => start.x + PORT_RADIUS,
    };
    let [center_x, center_y] = [origin, start.y].map(Number::new);
    rsx! {
        g { "data-testid": "workflow-connection-line",
            path {
                d: bezier_path(start, start_side, target, end_side),
                fill: "none",
                class: "react-flow__connection-path",
                style: "stroke: var(--color-accent-fg); stroke-width: 2; stroke-dasharray: 6 5; stroke-linecap: round;",
            }
            circle {
                cx: "{center_x}",
                cy: "{center_y}",
                r: "{PORT_RADIUS}",
                fill: "var(--color-accent-fg)",
            }
        }
    }
}
