use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces, t};
use kangentic_shared_types::SelectFolderOptions;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields_or;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;

use crate::app::{DialogsApp, use_dialogs_app};

/// A text whose elements are all `<strong>`.
fn with_strong(text: &str) -> Element {
    let drawn = pieces(text).into_iter().map(|piece| match piece {
        Piece::Text(text) => rsx! {
            {text}
        },
        Piece::Element { inside, .. } => {
            let inside = inside.into_iter().filter_map(|piece| match piece {
                Piece::Text(text) => Some(text),
                Piece::Element { .. } => None,
            });
            let inside: String = inside.collect();
            rsx! {
                strong { {inside} }
            }
        }
    });
    rsx! {
        {drawn}
    }
}

/// Asks where the folder of a project is now, and opens the project from there: the original's `handleLocate`.
pub async fn locate_project(app: DialogsApp, project_id: String) {
    // The original does not catch a failure to show the system's dialog either.
    let Ok(Some(path)) = app.window.select_folder(&SelectFolderOptions::default()).await else {
        return;
    };
    if path.is_empty() {
        return;
    }
    let updated = match app.projects.relocate_project(&project_id, &path, None).await {
        Ok(relocated) => relocated.project,
        Err(error) => {
            let failure =
                ipc_failure_toast_fields_or(&error, Some(""), Some(&t!("The folder could not be used.")));
            app.window.add_toast(NewToast {
                reported: failure.reported,
                ..NewToast::timed(
                    ToastVariant::Error,
                    t!("Couldn't relocate project"),
                    failure.message,
                )
            });
            return;
        }
    };
    let is_open = app.projects.get().current_id() == Some(updated.id.as_str());
    if is_open || app.projects.open_project(&updated.id).await == OpenProjectOutcome::Opened {
        app.window.add_toast(NewToast::timed(
            ToastVariant::Success,
            t!("Project relocated"),
            t!(
                "\"{relocatedName}\" now points at {relocatedPath}.",
                relocatedName = updated.name,
                relocatedPath = updated.path
            ),
        ));
    }
}

/// Shows while the project someone tried to open has no folder any more.
#[component]
pub fn ProjectPathMissingDialog() -> Element {
    let app = use_dialogs_app();
    let missing = use_store(app.projects.store(), |projects| {
        projects.missing_path_project.clone()
    });
    let Some(project) = missing else {
        return VNode::empty();
    };
    let gone = with_strong(&t!(
        "The folder for <0>\"{projectName}\"</0> no longer exists:",
        projectName = project.name.as_str()
    ));
    let cancels = app.clone();
    rsx! {
        ConfirmDialog {
            title: t!("Project Folder Not Found"),
            variant: ConfirmVariant::Warning,
            message: rsx! {
                div { class: "space-y-2", "data-testid": "project-path-missing-dialog",
                    p { {gone} }
                    p { class: "text-xs break-all", {project.path.clone()} }
                    p {
                        {t!("If it was moved or renamed, locate the new folder to keep all tasks and board history.")}
                    }
                }
            },
            confirm_label: t!("Locate Folder..."),
            onconfirm: move |_| drop(app.start(locate_project(app.clone(), project.id.clone()))),
            oncancel: move |()| {
                cancels.projects.set(|projects| projects.set_missing_path_project(None));
            },
        }
    }
}
