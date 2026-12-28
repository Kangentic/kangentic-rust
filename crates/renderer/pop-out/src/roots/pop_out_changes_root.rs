use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{PopOutTaskParams, Task};

use crate::app::{ChangesPanel, PopOutApp, use_pop_out_app};
use crate::use_pop_out_task_row::use_pop_out_task_row;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, use_picked, use_shown};

fn draw_panel(app: &PopOutApp, panel: ChangesPanel) -> Element {
    let panel = app.screens.changes_panel(panel);
    app.screens.panel_error_boundary(
        "Changes panel",
        t!("Failed to load the Changes panel"),
        panel,
    )
}

#[component]
pub fn PopOutChangesRoot(params: PopOutTaskParams) -> Element {
    let app = use_pop_out_app();
    let stores = app.stores.clone();
    let project_path = use_picked((), move |()| stores.current_project_path());
    let stores = app.stores.clone();
    let default_base_branch = use_picked((), move |()| {
        stores.config().git.default_base_branch.clone()
    });
    let task = use_shown(&BOARD, params.task_id.clone(), |board, task_id| {
        board.tasks.iter().find(|task| task.id == *task_id).cloned()
    });
    let Some(task) = task else {
        return rsx! { UnboardedTaskRoot { params } };
    };
    let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
        return rsx! {
            div { class: "flex items-center justify-center h-full text-sm text-fg-disabled",
                {t!("No changes on this branch")}
            }
        };
    };
    let base_branch = [
        task.base_branch.clone().unwrap_or_default(),
        default_base_branch,
    ]
    .into_iter()
    .find(|branch| !branch.is_empty())
    .unwrap_or_else(|| "main".to_owned());
    draw_panel(
        &app,
        ChangesPanel {
            entity_id: format!("popout-{}", task.id),
            scroll_key: task.id.clone(),
            project_path,
            worktree_path: task.worktree_path.clone(),
            base_branch,
            task,
            file_pop_out_params: params,
            completed_changes: None,
        },
    )
}

/// A task that is not on the board: done, of another project, or not loaded yet.
#[component]
fn UnboardedTaskRoot(params: PopOutTaskParams) -> Element {
    let app = use_pop_out_app();
    let is_board_loaded = use_shown(&BOARD, (), |board, ()| board.hydrated);
    let row = use_pop_out_task_row(&params.project_id, Some(&params.task_id));
    if row.is_loading {
        return app.screens.centered_spinner(None, None);
    }
    if let Some(task) = row.task.filter(|task| {
        let archived_at = task.archived_at.as_deref();
        archived_at.is_some_and(|archived_at| !archived_at.is_empty())
    }) {
        return rsx! { CompletedChangesRoot { params, task } };
    }
    if !is_board_loaded {
        return app.screens.centered_spinner(None, None);
    }
    rsx! {
        div {
            class: "flex items-center justify-center h-full text-sm text-fg-disabled",
            "data-testid": "popout-changes-none",
            {t!("No changes on this branch")}
        }
    }
}

#[component]
fn CompletedChangesRoot(params: PopOutTaskParams, task: Shared<Task>) -> Element {
    let app = use_pop_out_app();
    let read = app
        .screens
        .use_task_changes(&params.project_id, &params.task_id);
    if read.is_loading {
        return app.screens.centered_spinner(None, None);
    }
    let error = read.error;
    let is_failed = error.as_deref().is_some_and(|error| !error.is_empty());
    let Some(changes) = read.changes.filter(|_| !is_failed) else {
        // Kept from the original: a failure with an empty text shows nothing at all.
        let text = error.unwrap_or_else(|| t!("The task's changes could not be read"));
        return rsx! {
            div {
                class: "flex items-center justify-center h-full text-sm text-fg-disabled",
                "data-testid": "popout-completed-changes-error",
                "{text}"
            }
        };
    };
    if let Some(reason) = changes.empty_reason {
        return app.screens.completed_changes_empty(reason);
    }
    let entity_id = app.screens.completed_changes_entity_id(&params.task_id);
    draw_panel(
        &app,
        ChangesPanel {
            entity_id: format!("popout-{entity_id}"),
            scroll_key: entity_id,
            project_path: changes.project_path.clone(),
            worktree_path: None,
            base_branch: changes.base_branch.clone(),
            task,
            file_pop_out_params: params,
            completed_changes: Some(changes),
        },
    )
}
