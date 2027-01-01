//! What a workflow is doing, as a chip beside its name.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::WorkflowState;
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CIRCLE_CHECK_BIG, CIRCLE_PAUSE, PENCIL_SPARKLES};

const GREY: &str = "inline-flex items-center gap-1 h-5 px-1.5 rounded text-[11px] font-medium whitespace-nowrap shrink-0 text-fg-muted bg-fg-muted/10 ring-1 ring-inset ring-fg-muted/25";

#[component]
pub fn WorkflowStateChip(state: WorkflowState) -> Element {
    match state {
        WorkflowState::Running => rsx! {
            span {
                class: "inline-flex items-center gap-1 h-5 px-1.5 rounded text-[11px] font-medium whitespace-nowrap shrink-0 text-active bg-active/10 ring-1 ring-inset ring-active/25",
                "data-testid": "workflow-state-chip",
                "data-state": "running",
                ActivityMark { mark: ActivityMarkName::AgentWorking, size: 12.0 }
                {t!("Running", context: "workflow state")}
            }
        },
        WorkflowState::Paused => rsx! {
            span {
                class: GREY,
                "data-testid": "workflow-state-chip",
                "data-state": "paused",
                Icon { icon: CIRCLE_PAUSE, size: 12.0 }
                {t!("Paused", context: "workflow state")}
            }
        },
        WorkflowState::Done => rsx! {
            span {
                class: "inline-flex items-center gap-1 h-5 px-1.5 rounded text-[11px] font-medium whitespace-nowrap shrink-0 text-fg-muted bg-surface-hover/60",
                "data-testid": "workflow-state-chip",
                "data-state": "done",
                Icon { icon: CIRCLE_CHECK_BIG, size: 12.0 }
                {t!("Finished", context: "workflow state")}
            }
        },
        WorkflowState::Draft => rsx! {
            span {
                class: GREY,
                "data-testid": "workflow-state-chip",
                "data-state": "draft",
                Icon { icon: PENCIL_SPARKLES, size: 12.0 }
                {t!("Draft", context: "workflow state")}
            }
        },
    }
}
