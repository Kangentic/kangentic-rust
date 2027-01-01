//! The row of a task's menu that opens its workflow.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::WORKFLOW;
use kangentic_ui_utils_board::board::board_workflow::BoardWorkflow;

use crate::board_page::use_board_page;

#[component]
pub fn OpenWorkflowMenuItem(
    workflow: BoardWorkflow,
    onopen: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let color = use_board_page().others.workflow_color(workflow.color_slot);
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| {
                onopen.call(());
                onclose.call(());
            },
            class: "w-full px-3 py-1.5 text-sm text-fg-secondary text-left hover:bg-surface-hover/40 flex items-center gap-2 cursor-pointer",
            "data-testid": "context-open-workflow",
            Icon { icon: WORKFLOW, size: 14.0, color }
            {t!("Open workflow")}
        }
    }
}
