use dioxus::prelude::*;
use kangentic_shared_types::ProjectPausedTask;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_stores::Shared;

use super::paused_task_list::{PausedTaskList, paused_tasks_label};

/// How many of a project's tasks are paused. Its tip names them.
#[component]
pub fn SidebarPausedCount(paused_tasks: Shared<Vec<ProjectPausedTask>>) -> Element {
    let count = paused_tasks.len();
    if count == 0 {
        return VNode::empty();
    }
    let label = paused_tasks_label(count);
    rsx! {
        Tooltip {
            label: label.clone(),
            list: rsx! { PausedTaskList { paused_tasks } },
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "hidden @[280px]:flex flex-shrink-0 items-center gap-1 text-[11px] tabular-nums text-fg-muted",
                    "aria-label": label.clone(),
                    "data-testid": "sidebar-paused-count",
                    ..tip,
                    ActivityMark { mark: ActivityMarkName::AgentPaused, size: 16.0, class: "flex-shrink-0" }
                    span {
                        class: "flex items-center justify-center min-w-[1ch] font-semibold",
                        height: "16px",
                        "aria-hidden": "true",
                        "{count}"
                    }
                }
            },
        }
    }
}
