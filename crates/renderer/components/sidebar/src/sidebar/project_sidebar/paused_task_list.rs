use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{OrUnknown, ProjectPausedTask, SuspendedBy};
use kangentic_ui_stores::Shared;

/// How many tasks the tip names.
const PAUSED_TIP_MAX_LINES: usize = 8;

#[must_use]
pub fn paused_tasks_label(count: usize) -> String {
    t!(
        "{count, plural, one {# paused task} other {# paused tasks}}",
        count = count
    )
}

/// The paused tasks that a tip names.
#[component]
pub fn PausedTaskList(paused_tasks: Shared<Vec<ProjectPausedTask>>) -> Element {
    let more_count = paused_tasks.len().saturating_sub(PAUSED_TIP_MAX_LINES);
    rsx! {
        div {
            class: "grid grid-cols-[auto_minmax(0,250px)_auto_auto] items-center gap-x-2.5 gap-y-1 whitespace-nowrap px-2 py-1.5",
            "data-testid": "sidebar-paused-tip",
            for paused_task in paused_tasks.iter().take(PAUSED_TIP_MAX_LINES) {
                Fragment { key: "{paused_task.task_id}",
                    span { class: "text-tooltip-muted tabular-nums",
                        "#"
                        "{paused_task.display_id}"
                    }
                    span { class: "truncate", "data-testid": "sidebar-paused-tip-title", {paused_task.title.clone()} }
                    span { class: "text-tooltip-muted", {paused_task.column_name.clone()} }
                    span {
                        if paused_task.suspended_by == Some(OrUnknown::Known(SuspendedBy::Auto)) {
                            {t!("Paused while idle", context: "Agent status")}
                        } else {
                            {t!("Paused", context: "Agent status")}
                        }
                    }
                }
            }
            if more_count > 0 {
                span {
                    class: "col-span-4 text-tooltip-muted",
                    "data-testid": "sidebar-paused-tip-more",
                    {t!("{moreCount, plural, one {and # more} other {and # more}}", moreCount = more_count)}
                }
            }
        }
    }
}
