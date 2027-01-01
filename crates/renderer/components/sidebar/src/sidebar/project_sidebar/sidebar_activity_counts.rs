use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::ProjectPausedTask;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_stores::Shared;

use super::paused_task_list::{PausedTaskList, paused_tasks_label};

/// As big as a card draws the same two marks.
const ICON_SIZE: f64 = 16.0;

/// How many agents wait for the person, and how many work.
#[component]
pub fn SidebarActivityCounts(
    thinking_count: usize,
    idle_count: usize,
    /// Paused tasks the row has no room to count. This pair's tip names them instead.
    hidden_paused_tasks: Option<Shared<Vec<ProjectPausedTask>>>,
) -> Element {
    if thinking_count == 0 && idle_count == 0 {
        return VNode::empty();
    }
    let hidden = hidden_paused_tasks.filter(|hidden| !hidden.is_empty());
    let Some(paused_tasks) = hidden else {
        return rsx! { Counts { thinking_count, idle_count } };
    };
    rsx! {
        Tooltip {
            label: paused_tasks_label(paused_tasks.len()),
            list: rsx! { PausedTaskList { paused_tasks } },
            draw: move |tip: Vec<Attribute>| rsx! { Counts { thinking_count, idle_count, tip } },
        }
    }
}

#[component]
fn Counts(
    thinking_count: usize,
    idle_count: usize,
    #[props(default)] tip: Vec<Attribute>,
) -> Element {
    let label = match (idle_count, thinking_count) {
        (0, _) => t!("{thinkingCount} thinking", thinkingCount = thinking_count),
        (_, 0) => t!("{idleCount} idle", idleCount = idle_count),
        _ => t!(
            "{idleCount} idle, {thinkingCount} thinking",
            idleCount = idle_count,
            thinkingCount = thinking_count
        ),
    };
    rsx! {
        span {
            class: "flex-shrink-0 flex items-center gap-2 text-[11px] tabular-nums",
            "aria-label": label,
            "data-testid": "sidebar-activity-counts",
            ..tip,
            if idle_count > 0 {
                span { class: "flex items-center gap-1", "aria-hidden": "true",
                    ActivityMark {
                        mark: ActivityMarkName::AgentIdle,
                        size: ICON_SIZE,
                        class: "text-attention flex-shrink-0",
                    }
                    span {
                        class: "flex items-center justify-center min-w-[1ch] font-semibold text-attention",
                        height: "{ICON_SIZE}px",
                        "{idle_count}"
                    }
                }
            }
            if thinking_count > 0 {
                span { class: "flex items-center gap-1", "aria-hidden": "true",
                    ActivityMark {
                        mark: ActivityMarkName::AgentWorking,
                        size: ICON_SIZE,
                        class: "text-active flex-shrink-0",
                    }
                    span {
                        class: "flex items-center justify-center min-w-[1ch] font-semibold text-active",
                        height: "{ICON_SIZE}px",
                        "{thinking_count}"
                    }
                }
            }
        }
    }
}
