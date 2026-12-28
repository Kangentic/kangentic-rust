//! What a finished task changed: `CompletedChangesTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{PopOutDescriptor, PopOutTaskParams, Task};
use kangentic_ui_common::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::APP_WINDOW;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::pop_out::app::TaskChanges;
use kangentic_ui_stores_board::sessions::COMPLETED_CHANGES_ENTITY_PREFIX;

use super::completed_changes_empty::CompletedChangesEmpty;
use crate::app::use_task_detail_app;
use crate::elsewhere::TaskChangesPanel;

/// What the panel keeps its state under. A finished task's differs from that of the task on the board.
#[must_use]
pub fn completed_changes_entity_id(task_id: &str) -> String {
    format!("{COMPLETED_CHANGES_ENTITY_PREFIX}{task_id}")
}

#[component]
pub fn CompletedChangesTab(
    task: Shared<Task>,
    project_id: String,
    is_focused: bool,
    changes: TaskChanges,
    onretry: EventHandler<()>,
) -> Element {
    let app = use_task_detail_app();
    let params = PopOutTaskParams {
        task_id: task.id.clone(),
        project_id,
    };
    let window = PopOutDescriptor::Changes(params.clone());
    let is_popped_out = use_store(&app.pages.pop_outs, move |state| state.is_open(&window));
    if changes.is_loading {
        return app.elsewhere.changes_panel_skeleton();
    }
    let error = changes.error.filter(|error| !error.is_empty());
    let changes = match (error, changes.changes) {
        (None, Some(changes)) => changes,
        (error, _) => {
            let error = error.unwrap_or_else(|| t!("The task's changes could not be read"));
            return rsx! {
                div {
                    class: "flex flex-1 flex-col items-center justify-center gap-2 p-4",
                    "data-testid": "completed-changes-error",
                    span { class: "text-sm text-fg-muted", {error} }
                    button {
                        r#type: "button",
                        onclick: move |_| onretry.call(()),
                        class: "rounded bg-surface-raised px-3 py-1 text-xs text-fg-secondary transition-colors hover:bg-surface-raised/80",
                        "data-testid": "completed-changes-retry",
                        {t!("Retry")}
                    }
                }
            };
        }
    };
    if let Some(reason) = changes.empty_reason {
        return rsx! {
            CompletedChangesEmpty { reason }
        };
    }
    if is_popped_out {
        return rsx! {
            div {
                class: "flex flex-1 flex-col items-center justify-center gap-2 p-4 text-center",
                "data-testid": "completed-changes-popped-out",
                Icon { icon: APP_WINDOW, size: 24.0, class: "text-fg-disabled" }
                span { class: "text-sm text-fg-muted", {t!("Changes are open in their own window")} }
            }
        };
    }
    let entity_id = completed_changes_entity_id(&task.id);
    let panel = app.elsewhere.changes_panel(TaskChangesPanel {
        scroll_key: entity_id.clone(),
        entity_id,
        is_focused,
        project_path: changes.project_path.clone(),
        worktree_path: None,
        base_branch: changes.base_branch.clone(),
        task,
        pop_out_params: Some(params),
        completed_changes: Some(changes),
        split: None,
    });
    rsx! {
        PanelErrorBoundary { panel: "Changes panel", message: t!("Failed to load the Changes panel"), {panel} }
    }
}
