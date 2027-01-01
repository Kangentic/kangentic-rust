use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};

/// How big the marks are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActivityCountsSize {
    #[default]
    Row,
    Group,
}

/// How many of a project's agents wait for the person, and how many work.
#[component]
pub fn SidebarActivityCounts(
    thinking_count: usize,
    idle_count: usize,
    #[props(default)] size: ActivityCountsSize,
    #[props(default)] class: String,
) -> Element {
    let label = match (idle_count, thinking_count) {
        (0, 0) => return VNode::empty(),
        (0, _) => t!("{thinkingCount} thinking", thinkingCount = thinking_count),
        (_, 0) => t!("{idleCount} idle", idleCount = idle_count),
        _ => t!(
            "{idleCount} idle, {thinkingCount} thinking",
            idleCount = idle_count,
            thinkingCount = thinking_count
        ),
    };
    let icon_size = match size {
        ActivityCountsSize::Row => 16.0,
        ActivityCountsSize::Group => 12.0,
    };
    rsx! {
        span {
            class: "flex-shrink-0 flex items-center gap-2 text-[11px] tabular-nums {class}",
            "aria-label": label,
            "data-testid": "sidebar-activity-counts",
            if idle_count > 0 {
                span { class: "flex items-center gap-1", "aria-hidden": "true",
                    ActivityMark {
                        mark: ActivityMarkName::AgentIdle,
                        size: icon_size,
                        class: "text-attention flex-shrink-0",
                    }
                    span {
                        class: "flex items-center justify-center min-w-[1ch] font-semibold text-attention",
                        height: "{icon_size}px",
                        "{idle_count}"
                    }
                }
            }
            if thinking_count > 0 {
                span { class: "flex items-center gap-1", "aria-hidden": "true",
                    ActivityMark {
                        mark: ActivityMarkName::AgentWorking,
                        size: icon_size,
                        class: "text-active flex-shrink-0",
                    }
                    span {
                        class: "flex items-center justify-center min-w-[1ch] font-semibold text-active",
                        height: "{icon_size}px",
                        "{thinking_count}"
                    }
                }
            }
        }
    }
}
