//! The lane of the Route card: when the agent worked, when it waited, and in which column. `RouteTimeline.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Number, TaskReport, TaskReportActivityKind};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::page::{WebEvent, use_element_ref};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_stores::Shared;
use kangentic_ui_utils_board::format::format_session::format_span;

use super::route_timeline_layout::{
    RouteTimelineLayout, TimelineKind, TimelineSegment, TimelineStripSegment,
    layout_route_timeline, segment_at_percent,
};
use crate::app::use_task_detail_app;

const APPROVAL_FILL: &str = "background-image:repeating-linear-gradient(135deg, var(--color-attention) 0 3px, color-mix(in srgb, var(--color-attention) 40%, transparent) 3px 6px)";

const fn kind_name(kind: TimelineKind) -> &'static str {
    match kind {
        TimelineKind::Activity(kind) => kind.as_str(),
        TimelineKind::None => "none",
    }
}

const fn kind_class(kind: TimelineKind) -> &'static str {
    match kind {
        TimelineKind::Activity(TaskReportActivityKind::Active) => "bg-active",
        TimelineKind::Activity(TaskReportActivityKind::Waiting) => "bg-attention",
        TimelineKind::Activity(TaskReportActivityKind::Approval) => "",
        TimelineKind::None => "bg-edge",
    }
}

const fn fill_style(kind: TimelineKind) -> Option<&'static str> {
    match kind {
        TimelineKind::Activity(TaskReportActivityKind::Approval) => Some(APPROVAL_FILL),
        _ => None,
    }
}

/// `left` and `width`, as JavaScript writes the numbers.
fn place(left_percent: f64, width_percent: f64) -> String {
    let (left, width) = (Number::new(left_percent), Number::new(width_percent));
    format!("left:{left}%;width:{width}%")
}

/// The color of a kind, for a legend.
#[component]
pub fn TimelineSwatch(kind: TimelineKind) -> Element {
    rsx! {
        span {
            "aria-hidden": "true",
            class: "inline-block h-2.5 w-2.5 flex-shrink-0 rounded-[2px] {kind_class(kind)}",
            style: fill_style(kind),
        }
    }
}

/// What the lane says of the segment under the pointer.
#[must_use]
pub fn tip_for(segment: &TimelineSegment, report: &TaskReport, time: &LocalTime) -> String {
    let length = format_span(segment.measured_ms);
    if segment.folded {
        let from = time.format_date_time(segment.start_ms);
        let to = time.format_date_time(segment.end_ms);
        return if segment.kind == TimelineKind::None {
            t!(
                "No agent for {lengthText}, {fromText} to {toText}",
                lengthText = length,
                fromText = from,
                toText = to
            )
        } else {
            t!(
                "Waited {lengthText} on you, {fromText} to {toText}",
                lengthText = length,
                fromText = from,
                toText = to
            )
        };
    }
    let moment = time.format_month_day_time(segment.start_ms);
    let column = segment.swimlane_id.as_ref().and_then(|swimlane_id| {
        let mut columns = report.route.iter().rev();
        let column = columns.find(|column| column.swimlane_id == *swimlane_id)?;
        Some(column.name.as_str()).filter(|name| !name.is_empty())
    });
    if let Some(column) = column {
        return match segment.kind {
            TimelineKind::Activity(TaskReportActivityKind::Active) => {
                t!(
                    "{columnName}, {timeText}: active, {lengthText}",
                    columnName = column,
                    timeText = moment,
                    lengthText = length
                )
            }
            TimelineKind::Activity(TaskReportActivityKind::Waiting) => {
                t!(
                    "{columnName}, {timeText}: waiting on you, {lengthText}",
                    columnName = column,
                    timeText = moment,
                    lengthText = length
                )
            }
            TimelineKind::Activity(TaskReportActivityKind::Approval) => {
                t!(
                    "{columnName}, {timeText}: waiting on an approval, {lengthText}",
                    columnName = column,
                    timeText = moment,
                    lengthText = length
                )
            }
            TimelineKind::None => {
                t!(
                    "{columnName}, {timeText}: no agent, {lengthText}",
                    columnName = column,
                    timeText = moment,
                    lengthText = length
                )
            }
        };
    }
    match segment.kind {
        TimelineKind::Activity(TaskReportActivityKind::Active) => {
            t!(
                "{timeText}: active, {lengthText}",
                timeText = moment,
                lengthText = length
            )
        }
        TimelineKind::Activity(TaskReportActivityKind::Waiting) => {
            t!(
                "{timeText}: waiting on you, {lengthText}",
                timeText = moment,
                lengthText = length
            )
        }
        TimelineKind::Activity(TaskReportActivityKind::Approval) => {
            t!(
                "{timeText}: waiting on an approval, {lengthText}",
                timeText = moment,
                lengthText = length
            )
        }
        TimelineKind::None => {
            t!(
                "{timeText}: no agent, {lengthText}",
                timeText = moment,
                lengthText = length
            )
        }
    }
}

/// `clientX` with its fraction, which Dioxus and `web-sys` cut off. Without it the pointer is still in the band before
/// on the first pixel of one that starts between two.
fn client_x(event: &PointerEvent) -> f64 {
    let exact = event.web().and_then(|event| {
        js_sys::Reflect::get(&event, &"clientX".into())
            .ok()?
            .as_f64()
    });
    exact.unwrap_or_else(|| event.client_coordinates().x)
}

/// Draws nothing for a report without activity, or one whose times say nothing.
#[component]
pub fn RouteTimeline(report: Shared<TaskReport>, aria_label: String) -> Element {
    let app = use_task_detail_app();
    let time = app.window.local_time();
    let layout = use_memo_with(report.clone(), |report| {
        let activity = report.activity.as_ref()?;
        let (started_at, ended_at) = (report.started_at.as_deref(), report.ended_at.as_deref());
        layout_route_timeline(
            &activity.bands,
            &report.route,
            started_at,
            ended_at,
            &time.zone,
        )
        .map(Rc::new)
    });
    let mut hovered = use_signal(|| None::<TimelineSegment>);
    let lane = use_element_ref();
    let Some(layout) = layout else {
        return VNode::empty();
    };
    let is_same_day = time.is_same_local_day(layout.start_ms, layout.end_ms);
    let end_label = |milliseconds: f64| {
        if is_same_day {
            time.format_short_time(milliseconds)
        } else {
            time.format_month_day_time(milliseconds)
        }
    };
    let (starts, ends) = (end_label(layout.start_ms), end_label(layout.end_ms));
    let under = hovered().map(|segment| {
        let key = format!("{}-{}", segment.start_ms, kind_name(segment.kind));
        let label = tip_for(&segment, &report, &time);
        (
            key,
            label,
            place(segment.left_percent, segment.width_percent),
        )
    });
    let measured = lane.clone();
    let moved = {
        let layout = Rc::clone(&layout);
        move |event: PointerEvent| {
            let Some(bounds) = measured.get().map(|lane| lane.get_bounding_client_rect()) else {
                return;
            };
            if bounds.width() <= 0.0 {
                return;
            }
            let percent = (client_x(&event) - bounds.left()) / bounds.width() * 100.0;
            let segment = segment_at_percent(&layout.segments, percent);
            if segment != hovered.peek().as_ref() {
                hovered.set(segment.cloned());
            }
        }
    };
    // Two visits of a column can start at the same moment.
    let stay_key = |stay: &TimelineStripSegment| format!("{}-{}", stay.swimlane_id, stay.start_ms);
    let stay_keys: Vec<_> = layout.strip.iter().map(stay_key).collect();
    let stay_keys = unique_keys(stay_keys.iter().map(String::as_str));
    rsx! {
        div { class: "mb-3 flex flex-col gap-1", "data-testid": "route-timeline",
            div {
                onmounted: move |event| lane.keep(&event),
                role: "group",
                "aria-label": aria_label,
                class: "relative h-[14px] w-full overflow-hidden rounded-[3px]",
                onpointermove: moved,
                onpointerleave: move |_| hovered.set(None),
                "data-testid": "route-timeline-lane",
                TimelineBands { layout: Rc::clone(&layout) }
                // A list of one, because only in a list does another key make another element.
                for (key, label, style) in under {
                    Tooltip {
                        key: "{key}",
                        label,
                        draw: move |tip: Vec<Attribute>| rsx! {
                            div {
                                class: "absolute top-0 h-full min-w-[4px] rounded-[2px] ring-1 ring-inset ring-fg",
                                style: style.clone(),
                                "data-testid": "route-timeline-hover",
                                ..tip,
                            }
                        },
                    }
                }
            }
            div {
                class: "relative h-1 w-full overflow-hidden rounded-[2px] bg-edge/40",
                "aria-hidden": "true",
                "data-testid": "route-timeline-strip",
                for (stay, key) in layout.strip.iter().zip(stay_keys) {
                    div {
                        key: "{key}",
                        class: "absolute top-0 h-full",
                        style: "{place(stay.left_percent, stay.width_percent)};background-color:{stay.color}",
                    }
                }
            }
            div { class: "flex justify-between text-[11px] tabular-nums text-fg-faint",
                span { {starts} }
                span { {ends} }
            }
        }
    }
}

/// The bands apart from the hover, so that moving the pointer does not draw them again.
#[component]
fn TimelineBands(layout: Rc<RouteTimelineLayout>) -> Element {
    rsx! {
        for segment in &layout.segments {
            div {
                key: "{segment.start_ms}-{kind_name(segment.kind)}",
                class: "absolute top-0 h-full {kind_class(segment.kind)}",
                style: "{band_style(segment)}",
                "data-kind": kind_name(segment.kind),
                "data-testid": "route-timeline-band",
                if segment.folded {
                    div {
                        class: "absolute inset-0 flex items-center justify-center gap-[3px] overflow-hidden bg-surface-hover/70",
                        "data-testid": "route-timeline-fold",
                        span { "aria-hidden": "true", class: "h-full w-px -skew-x-[20deg] bg-fg-muted" }
                        span { class: "whitespace-nowrap px-0.5 text-[11px] leading-[14px] text-fg-secondary",
                            {format_span(segment.measured_ms)}
                        }
                        span { "aria-hidden": "true", class: "h-full w-px -skew-x-[20deg] bg-fg-muted" }
                    }
                }
            }
        }
    }
}

fn band_style(segment: &TimelineSegment) -> String {
    let place = place(segment.left_percent, segment.width_percent);
    fill_style(segment.kind).map_or_else(|| place.clone(), |fill| format!("{place};{fill}"))
}
