//! How far a workflow is, as a bar and a count.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_stores_board::screen::use_effect_on;

use crate::progress::workflow_progress::{
    ProgressCounts, ProgressKind, ProgressShapeKind, progress_shape,
};

const fn bar_class(kind: ProgressKind) -> &'static str {
    match kind {
        ProgressKind::Done => "bg-active",
        ProgressKind::Working => "bg-accent kng-pill-breathe",
        ProgressKind::NeedsYou => "bg-attention",
        ProgressKind::Idle => "bg-edge-input",
    }
}

/// `stretch` fills the column of a wide list.
#[component]
pub fn WorkflowProgressPill(counts: ProgressCounts, #[props(default)] stretch: bool) -> Element {
    let track = use_element_ref();
    let shape = progress_shape(&counts);
    let ProgressCounts {
        total,
        done,
        working,
        needs_you,
    } = counts;
    let label = if needs_you > 0 {
        t!(
            "{doneCount} of {taskCount, plural, one {# task} other {# tasks}} done, {workingCount} working, {needsYouCount} waiting on you",
            doneCount = done,
            taskCount = total,
            workingCount = working,
            needsYouCount = needs_you
        )
    } else {
        t!(
            "{doneCount} of {taskCount, plural, one {# task} other {# tasks}} done, {workingCount} working",
            doneCount = done,
            taskCount = total,
            workingCount = working
        )
    };
    let kinds: Vec<ProgressKind> = shape.segments.iter().map(|segment| segment.kind).collect();
    let moving = track.clone();
    use_effect_on((kinds, shape.kind), move |_| {
        let Some(track) = moving.get() else {
            return;
        };
        for bar in page::all_in(&track, "*") {
            page::start_animations_together(&bar);
        }
    });
    let is_per_task = shape.kind == ProgressShapeKind::PerTask;
    let pill_stretch = if stretch { "@[1550px]:w-full" } else { "" };
    let track_stretch = if stretch {
        "@[1550px]:w-auto @[1550px]:flex-1"
    } else {
        ""
    };
    let track_width = if is_per_task { "" } else { "w-[118px]" };
    let dot_stretch = if stretch && is_per_task {
        "@[1550px]:flex-1"
    } else {
        ""
    };
    let count_stretch = if stretch {
        "@[1550px]:min-w-[3rem] @[1550px]:text-right"
    } else {
        ""
    };
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| {
                let track = track.clone();
                rsx! {
                    span {
                        class: "inline-flex h-6 shrink-0 items-center gap-2 rounded-full border border-edge px-2.5 {pill_stretch}",
                        role: "img",
                        "aria-label": label.clone(),
                        "data-testid": "workflow-progress-pill",
                        "data-shape": shape.kind.as_str(),
                        ..tip,
                        span {
                            onmounted: move |event| track.keep(&event),
                            class: "flex h-1.5 items-center gap-0.5 {track_width} {track_stretch}",
                            "data-testid": "workflow-progress-bars",
                            for (index , segment) in shape.segments.iter().enumerate() {
                                if segment.dot {
                                    i {
                                        key: "{index}",
                                        class: "block h-full rounded-sm w-2 shrink-0 {dot_stretch} {bar_class(segment.kind)}",
                                        "data-bar": segment.kind.as_str(),
                                        "data-dot": "true",
                                    }
                                } else {
                                    i {
                                        key: "{index}",
                                        class: "block h-full rounded-sm min-w-1 {bar_class(segment.kind)}",
                                        style: "flex-grow: {segment.weight}; flex-basis: 0px;",
                                        "data-bar": segment.kind.as_str(),
                                    }
                                }
                            }
                        }
                        span {
                            class: "text-xs tabular-nums text-fg-tertiary {count_stretch}",
                            "data-testid": "workflow-progress-count",
                            "{done}"
                            "/"
                            "{total}"
                        }
                    }
                }
            },
        }
    }
}
