//! What the strips of a card are made of, which the crate of the workflows will have: `WorkflowStrip.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{
    MonitorRowTrack, SwimlaneRole, WorkflowColumnEnd, WorkflowRouteStepState, WorkflowTaskPlace,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::swimlane_icons::{ColumnGlyph, ColumnIcon};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::FOLDER;

const UNCOLORED: &str = "var(--color-fg-faint)";

/// One stop of a track: its column, which end of the board it is and whether the task was there.
#[derive(Clone, PartialEq)]
struct Stop {
    column: WorkflowColumnEnd,
    end: Option<SwimlaneRole>,
    state: WorkflowRouteStepState,
}

/// `trackStops`
fn track_stops(track: &MonitorRowTrack) -> Vec<Stop> {
    use WorkflowRouteStepState::{Ahead, Current, Done, Skipped};
    let end = |column: &WorkflowColumnEnd, role, state| Stop {
        column: column.clone(),
        end: Some(role),
        state,
    };
    let is_at_start = matches!(
        track.place,
        WorkflowTaskPlace::Planned | WorkflowTaskPlace::Todo
    );
    let is_at_end = track.place == WorkflowTaskPlace::Done;
    let ends = track.ends.as_ref();
    let todo = ends.and_then(|ends| ends.todo.as_ref());
    let done = ends.and_then(|ends| ends.done.as_ref());
    let todo = todo.map(|column| {
        end(
            column,
            SwimlaneRole::Todo,
            if is_at_start { Current } else { Done },
        )
    });
    let done = done.map(|column| {
        end(
            column,
            SwimlaneRole::Done,
            if is_at_end { Current } else { Ahead },
        )
    });
    let steps = track.steps.iter().filter(|step| step.state != Skipped);
    let steps = steps.map(|step| Stop {
        column: WorkflowColumnEnd {
            swimlane_id: step.swimlane_id.clone(),
            name: step.name.clone(),
            color: step.color.clone(),
            icon: step.icon.clone(),
        },
        end: None,
        state: step.state,
    });
    todo.into_iter().chain(steps).chain(done).collect()
}

#[component]
fn StopMark(stop: Stop) -> Element {
    let color = stop.column.color.unwrap_or_else(|| UNCOLORED.to_owned());
    let name = stop.column.name.as_str();
    let end = stop.end.as_ref().map(|end| match end {
        SwimlaneRole::Todo => "todo",
        SwimlaneRole::Done => "done",
    });
    if stop.state == WorkflowRouteStepState::Current {
        let label = t!("{stopName}: now", stopName = name);
        let column = ColumnIcon {
            icon: stop.column.icon,
            role: stop.end.map(Into::into),
        };
        return rsx! {
            Tooltip {
                label: label.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        role: "img",
                        "aria-label": "{label}",
                        "data-testid": "workflow-step-marker",
                        "data-step-state": "current",
                        "data-step-end": end,
                        class: "inline-flex items-center justify-center w-[18px] h-[18px] rounded-[5px] shrink-0",
                        style: "background:color-mix(in srgb, {color} 18%, transparent)",
                        ..tip,
                        ColumnGlyph { column: column.clone(), size: 12.0, color: color.clone() }
                    }
                },
            }
        };
    }
    let (label, state, style) = if stop.state == WorkflowRouteStepState::Done {
        let style = format!("background:{UNCOLORED};opacity:0.55");
        (t!("{stopName}: done", stopName = name), "done", style)
    } else {
        let style = format!("background:color-mix(in srgb, {color} 45%, transparent)");
        (t!("{stopName}: next", stopName = name), "ahead", style)
    };
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                i {
                    role: "img",
                    "aria-label": "{label}",
                    "data-step-state": state,
                    "data-step-end": end,
                    class: "block w-[11px] h-[4px] rounded-[2px]",
                    style: "{style}",
                    ..tip,
                }
            },
        }
    }
}

/// `WorkflowStepTrack`
#[component]
pub fn StepTrack(track: MonitorRowTrack) -> Element {
    let stops = track_stops(&track);
    if stops.is_empty() {
        return VNode::empty();
    }
    rsx! {
        span { class: "inline-flex items-center gap-0.5 shrink-0", "data-testid": "workflow-step-track",
            for stop in stops {
                StopMark { key: "{stop.column.swimlane_id}", stop }
            }
        }
    }
}

/// `WorkflowStripLabel`
#[component]
pub fn StripLabel(
    icon: Element,
    label: String,
    class: &'static str,
    test_id: &'static str,
) -> Element {
    rsx! {
        span { class: "inline-flex items-center text-xs min-w-0 {class}", "data-testid": test_id,
            span { class: "inline-flex shrink-0", {icon} }
            Tooltip {
                label: label.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { class: "truncate", ..tip, "{label}" }
                },
            }
        }
    }
}

/// `ProjectStripLabel`
#[component]
pub fn ProjectLabel(name: String, test_id: &'static str) -> Element {
    let icon = rsx! {
        Icon { icon: FOLDER, size: 12.0, class: "text-fg-muted" }
    };
    rsx! {
        StripLabel { icon, label: name, class: "gap-1.5 text-fg-tertiary", test_id }
    }
}
