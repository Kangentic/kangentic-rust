//! The strip on a card of a workflow: whose it is, and how far along its route.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{
    Number, OrUnknown, SwimlaneRole, WorkflowBoardEnds, WorkflowRouteStep, WorkflowTaskPlace,
};
use kangentic_ui_board::card::card_strip::CardStrip;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::swimlane_icons::{ColumnGlyph, ColumnIcon};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FOLDER, WORKFLOW};

use crate::canvas::workflow_graph::workflow_color;
use crate::progress::workflow_track::{TrackEnd, TrackStop, TrackStopState, track_stops};

const UNCOLORED: &str = "var(--color-fg-faint)";

const fn end_name(end: Option<TrackEnd>) -> Option<&'static str> {
    match end {
        Some(TrackEnd::Todo) => Some("todo"),
        Some(TrackEnd::Done) => Some("done"),
        None => None,
    }
}

#[component]
fn StepMarker(stop: TrackStop, color: String) -> Element {
    let label = t!("{stopName}: now", stopName = stop.name.as_str());
    let role = stop.end.map(|end| match end {
        TrackEnd::Todo => SwimlaneRole::Todo,
        TrackEnd::Done => SwimlaneRole::Done,
    });
    let column = ColumnIcon {
        icon: stop.icon.clone(),
        role: role.map(OrUnknown::from),
    };
    let end = end_name(stop.end);
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    role: "img",
                    aria_label: "{label}",
                    "data-testid": "workflow-step-marker",
                    "data-step-state": "current",
                    "data-step-end": end,
                    class: "inline-flex items-center justify-center w-[18px] h-[18px] rounded-[5px] shrink-0",
                    background: "color-mix(in srgb, {color} 18%, transparent)",
                    ..tip,
                    ColumnGlyph { column: column.clone(), size: 12.0, color: color.clone() }
                }
            },
        }
    }
}

/// How the step a card is on shows: with the icon of its column, or as a wider bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CurrentStepStyle {
    #[default]
    Marker,
    Bar,
}

#[component]
pub fn WorkflowStepTrack(
    steps: Rc<Vec<WorkflowRouteStep>>,
    ends: Option<Rc<WorkflowBoardEnds>>,
    place: WorkflowTaskPlace,
    #[props(default)] current_step: CurrentStepStyle,
) -> Element {
    let stops = track_stops(&steps, ends.as_deref(), place);
    if stops.is_empty() {
        return VNode::empty();
    }
    let bars = stops.into_iter().map(|stop| {
        let color = stop.color.clone().unwrap_or_else(|| UNCOLORED.to_owned());
        let key = stop.swimlane_id.clone();
        if stop.state == TrackStopState::Current && current_step == CurrentStepStyle::Marker {
            return rsx! {
                StepMarker { key: "{key}", stop, color }
            };
        }
        let name = stop.name.as_str();
        let (label, class, background, box_shadow, opacity) = match stop.state {
            TrackStopState::Current => (
                t!("{stopName}: now", stopName = name),
                "block w-[15px] h-[6px] rounded-[3px]",
                color.clone(),
                Some(format!(
                    "0 0 0 2px color-mix(in srgb, {color} 18%, transparent)"
                )),
                None,
            ),
            TrackStopState::Done => (
                t!("{stopName}: done", stopName = name),
                "block w-[11px] h-[4px] rounded-[2px]",
                UNCOLORED.to_owned(),
                None,
                Some("0.55"),
            ),
            TrackStopState::Ahead => (
                t!("{stopName}: next", stopName = name),
                "block w-[11px] h-[4px] rounded-[2px]",
                format!("color-mix(in srgb, {color} 45%, transparent)"),
                None,
                None,
            ),
        };
        let (state, end) = (stop.state.as_str(), end_name(stop.end));
        rsx! {
            Tooltip {
                key: "{key}",
                label: label.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    i {
                        role: "img",
                        aria_label: "{label}",
                        "data-step-state": state,
                        "data-step-end": end,
                        class,
                        background: "{background}",
                        box_shadow: box_shadow.clone(),
                        opacity,
                        ..tip,
                    }
                },
            }
        }
    });
    rsx! {
        span { class: "inline-flex items-center gap-0.5 shrink-0", "data-testid": "workflow-step-track",
            {bars}
        }
    }
}

/// The mark of a workflow in its color.
#[component]
pub fn WorkflowGlyph(color_slot: Number) -> Element {
    rsx! {
        Icon {
            icon: WORKFLOW,
            size: 12.0,
            stroke_width: 2.0,
            class: "shrink-0",
            style: "color: {workflow_color(color_slot)};",
        }
    }
}

#[component]
pub fn WorkflowStripLabel(
    icon: Element,
    label: String,
    class: &'static str,
    test_id: Option<&'static str>,
) -> Element {
    let text = label.clone();
    rsx! {
        span {
            class: "inline-flex items-center text-xs min-w-0 {class}",
            "data-testid": test_id,
            span { class: "inline-flex shrink-0", {icon} }
            Tooltip {
                label,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { class: "truncate", ..tip, "{text}" }
                },
            }
        }
    }
}

#[component]
pub fn ProjectStripLabel(name: String, test_id: &'static str) -> Element {
    rsx! {
        WorkflowStripLabel {
            icon: rsx! {
                Icon { icon: FOLDER, size: 12.0, class: "text-fg-muted" }
            },
            label: name,
            class: "gap-1.5 text-fg-tertiary",
            test_id,
        }
    }
}

#[component]
pub fn WorkflowCardStrip(
    leading: Option<Element>,
    steps: Rc<Vec<WorkflowRouteStep>>,
    ends: Option<Rc<WorkflowBoardEnds>>,
    place: WorkflowTaskPlace,
    #[props(default)] current_step: CurrentStepStyle,
) -> Element {
    let leading = leading.unwrap_or_else(|| {
        rsx! {
            span { "aria-hidden": "true" }
        }
    });
    rsx! {
        CardStrip { "data-testid": "workflow-card-strip",
            {leading}
            WorkflowStepTrack {
                steps,
                ends,
                place,
                current_step,
            }
        }
    }
}
