use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{PopOutTaskParams, Task};
use kangentic_ui_common::dialogs::base_dialog::BaseDialog;
use kangentic_ui_common::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::GIT_COMPARE;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::pop_out::app::ChangesPanel;

use crate::app::use_dialogs_app;

fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// What a task has changed, from its card on the board.
#[component]
pub fn TaskChangesDialog(task: Shared<Task>, onclose: EventHandler<()>) -> Element {
    let app = use_dialogs_app();
    let project = use_store(app.projects.store(), |projects| {
        let project = projects.current_project.as_ref()?;
        Some((project.id.clone(), project.path.clone()))
    });
    let default_base_branch = use_store(app.configs.store(), |configs| {
        configs.config.git.default_base_branch.clone()
    });
    let empty_message = t!("No changes on this branch");
    let base_branch = filled(task.base_branch.as_deref())
        .or(filled(Some(&default_base_branch)))
        .unwrap_or("main");
    let panel = project
        .filter(|(_, path)| !path.is_empty())
        .map(|(project_id, project_path)| ChangesPanel {
            entity_id: format!("dialog-{}", task.id),
            scroll_key: task.id.clone(),
            project_path,
            worktree_path: task.worktree_path.clone(),
            base_branch: base_branch.to_owned(),
            file_pop_out_params: PopOutTaskParams {
                task_id: task.id.clone(),
                project_id,
            },
            task: task.clone(),
            completed_changes: None,
        });
    let title = t!(
        "Changes - #{displayId} {taskTitle}",
        displayId = task.display_id.to_string(),
        taskTitle = task.title.as_str()
    );
    rsx! {
        BaseDialog {
            onclose,
            escape_only_when_on_top: true,
            title: rsx! {
                span { class: "truncate", {title} }
            },
            icon: rsx! {
                Icon { icon: GIT_COMPARE, size: 16.0 }
            },
            raw_body: true,
            class: "w-[92vw] h-[85vh] max-w-[1400px] flex flex-col",
            z_index: "z-50",
            test_id: "task-changes-dialog",
            div { class: "flex-1 min-h-0",
                if let Some(panel) = panel {
                    PanelErrorBoundary {
                        panel: "Changes panel",
                        message: t!("Failed to load the Changes panel"),
                        {app.elsewhere.changes_panel(panel, empty_message)}
                    }
                } else {
                    div { class: "flex items-center justify-center h-full text-sm text-fg-disabled",
                        {empty_message}
                    }
                }
            }
        }
    }
}
