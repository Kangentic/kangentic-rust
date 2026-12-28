//! Moves a project's folder: the choice of where to, the question, and how far the copy is.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::{dialog, projects};
use kangentic_i18n::{Piece, pieces, t};
use kangentic_shared_domain::sessions::{
    is_design_agent_session, is_shell_pane_session, is_workflow_agent_session,
};
use kangentic_shared_types::{
    Project, ProjectMoveProgress, ProjectMoveProgressPhase, ProjectRelocateMode,
    ProjectRelocateOptions, ProjectRelocateWarning, Session, SessionStatus, Task,
};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::{Shared, start};

use crate::frame::{Frame, use_frame};

/// Hears of a project that has moved. It is called also when the component that asked is gone.
pub type OnRelocated = Rc<dyn Fn(&Project)>;

#[derive(Debug, Clone, PartialEq)]
struct PendingMove {
    project: Shared<Project>,
    new_path: String,
}

/// The last part of a path of either kind.
fn project_folder_name(project_path: &str) -> &str {
    let mut parts = project_path.split(['\\', '/']);
    parts.rfind(|part| !part.is_empty()).unwrap_or(project_path)
}

fn join_with_parent_separator(parent_path: &str, child_name: &str) -> String {
    let separator = if parent_path.contains('\\') {
        '\\'
    } else {
        '/'
    };
    let parent_path = parent_path.trim_end_matches(['\\', '/']);
    format!("{parent_path}{separator}{child_name}")
}

/// One project's move at a time. A clone is the same one.
#[derive(Clone)]
pub struct ProjectMover {
    frame: Frame,
    pending: Live<Option<PendingMove>>,
    progress: Live<Option<ProjectMoveProgress>>,
    is_moving: Live<bool>,
}

impl ProjectMover {
    #[must_use]
    pub fn new(frame: Frame) -> Self {
        Self {
            frame,
            pending: Live::default(),
            progress: Live::default(),
            is_moving: Live::default(),
        }
    }

    /// Lets the person choose the folder to move it into, and then asks whether to do it.
    pub fn request_move(&self, project: Shared<Project>) {
        let selected = self.frame.ask(dialog::SelectFolder { options: None });
        let (pending, host) = (self.pending.clone(), Rc::clone(&self.frame.host));
        let work = async move {
            let selected = selected.await.unwrap_or_else(|error| {
                host.leave_unhandled(&error);
                None
            });
            if let Some(parent) = selected.filter(|parent| !parent.is_empty()) {
                let new_path =
                    join_with_parent_separator(&parent, project_folder_name(&project.path));
                pending.set(|pending| pending.0 = Some(PendingMove { project, new_path }));
            }
        };
        drop(start(|rest| self.frame.host.spawn(rest), work));
    }

    pub fn cancel(&self) {
        self.pending.set(|pending| pending.0 = None);
    }

    pub fn confirm(&self, on_relocated: Option<OnRelocated>) {
        let Some(PendingMove { project, new_path }) = self.pending.get().0.clone() else {
            return;
        };
        self.cancel();
        self.is_moving.set(|moving| moving.0 = true);
        self.progress.set(|progress| progress.0 = None);
        let (shows, id) = (self.progress.clone(), project.id.clone());
        let hears = self.frame.hear(move |push: projects::OnMoveProgress| {
            if push.progress.project_id == id {
                shows.set(|progress| progress.0 = Some(push.progress));
            }
        });
        let options = ProjectRelocateOptions {
            mode: Some(ProjectRelocateMode::Move),
        };
        let moved = self
            .frame
            .host
            .relocate_project(&project.id, &new_path, options);
        let this = self.clone();
        let work = async move {
            match moved.await {
                Ok(result) => {
                    this.tell_moved(&project, &result.project, &result.warnings);
                    if let Some(on_relocated) = on_relocated {
                        on_relocated(&result.project);
                    }
                }
                Err(error) => {
                    let failure = ipc_failure_toast_fields(&error);
                    let title = t!("Couldn't move project");
                    this.frame.host.add_toast(NewToast {
                        reported: failure.reported,
                        ..NewToast::timed(ToastVariant::Error, title, failure.message)
                    });
                }
            }
            drop(hears);
            this.is_moving.set(|moving| moving.0 = false);
            this.progress.set(|progress| progress.0 = None);
        };
        drop(start(|rest| self.frame.host.spawn(rest), work));
    }

    fn tell_moved(&self, before: &Project, after: &Project, warnings: &[ProjectRelocateWarning]) {
        let message = t!(
            "\"{projectName}\" is now at {projectPath}.",
            projectName = after.name.as_str(),
            projectPath = after.path.as_str()
        );
        let toast = NewToast::timed(ToastVariant::Success, t!("Project moved"), message);
        self.frame.host.add_toast(toast);
        if warnings.contains(&ProjectRelocateWarning::SourceDeleteFailed) {
            let message = t!(
                "The original copy remains at {originalPath}.",
                originalPath = before.path.as_str()
            );
            let title = t!("Old folder not removed");
            let toast = NewToast::timed(ToastVariant::Warning, title, message);
            self.frame.host.add_toast(toast);
        }
    }
}

/// What a session that the move stops is called.
fn session_label(session: &Session, tasks: &[Shared<Task>]) -> String {
    if is_workflow_agent_session(session) {
        return t!("Workflow agent");
    }
    if is_shell_pane_session(session) {
        return t!("Shell");
    }
    if is_design_agent_session(session) {
        return t!("Designer");
    }
    if session.transient == Some(true) {
        return t!("Command terminal");
    }
    let task = tasks.iter().find(|task| task.id == session.task_id);
    task.map_or_else(
        || session.task_id.chars().take(8).collect(),
        |task| task.title.clone(),
    )
}

/// A text whose tagged pieces are drawn by `tagged`.
fn with_tags(text: &str, tagged: fn(&[Piece]) -> Element) -> Element {
    let shown = pieces(text).into_iter().map(|piece| match piece {
        Piece::Text(text) => rsx! { {text} },
        Piece::Element { inside, .. } => tagged(&inside),
    });
    rsx! { {shown} }
}

fn plain(inside: &[Piece]) -> String {
    let text = inside.iter().map(|piece| match piece {
        Piece::Text(text) => text.clone(),
        Piece::Element { inside, .. } => plain(inside),
    });
    text.collect()
}

#[component]
fn MoveQuestion(
    project: Shared<Project>,
    new_path: String,
    session_labels: Vec<(String, String)>,
) -> Element {
    let question = t!(
        "Move <0>\"{pendingProjectName}\"</0> to a new folder?",
        pendingProjectName = project.name.as_str()
    );
    let question = with_tags(&question, |inside| {
        rsx! {
            strong { {plain(inside)} }
        }
    });
    let sessions_stop = t!(
        "These active agent sessions will be stopped and resumed automatically at the new location:"
    );
    let all_moves = t!(
        "Kangentic will move the folder on disk. All tasks, history, and worktrees move with it."
    );
    rsx! {
        div { class: "space-y-2", "data-testid": "project-move-dialog",
            p { {question} }
            p { class: "text-xs break-all",
                span { class: "text-fg-faint",
                    {t!("From:")}
                    " "
                }
                {project.path.clone()}
            }
            p { class: "text-xs break-all",
                span { class: "text-fg-faint",
                    {t!("To:")}
                    " "
                }
                {new_path}
            }
            p { {all_moves} }
            if session_labels.is_empty() {
                p { class: "text-xs text-fg-muted", {t!("No active agent sessions.")} }
            } else {
                div { class: "space-y-1",
                    p { {sessions_stop} }
                    ul {
                        class: "list-disc list-inside text-xs text-fg-muted",
                        "data-testid": "project-move-active-sessions",
                        for (id , label) in session_labels {
                            li { key: "{id}", class: "break-all", {label} }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn MoveProgress(progress: Option<ProjectMoveProgress>) -> Element {
    let copying = progress.filter(|progress| progress.phase == ProjectMoveProgressPhase::Copying);
    let text = if let Some(progress) = copying {
        let text = t!(
            "Copying <0>{copiedEntries}</0> of <1>{totalEntries}</1>...",
            copiedEntries = progress.copied_entries.to_string(),
            totalEntries = progress.total_entries.to_string()
        );
        with_tags(&text, |inside| {
            rsx! {
                span { class: "tabular-nums", {plain(inside)} }
            }
        })
    } else {
        let text = t!("Moving project folder...");
        rsx! { {text} }
    };
    rsx! {
        div {
            class: "fixed bottom-4 left-1/2 -translate-x-1/2 z-50 flex items-center gap-3 px-4 py-2.5 bg-surface border border-edge rounded-lg shadow-lg",
            "data-testid": "project-move-progress",
            Icon { icon: LOADER_CIRCLE, size: 16.0, class: "animate-spin text-fg-muted" }
            span { class: "text-sm text-fg", {text} }
        }
    }
}

/// What `useProjectRelocation` gives.
#[derive(Clone)]
pub struct ProjectRelocation {
    pub request_move: Callback<Shared<Project>>,
    /// The question and the progress. The caller draws it.
    pub relocation_dialog: Element,
    /// What the dialog acts on.
    pub mover: ProjectMover,
}

#[must_use]
pub fn use_project_relocation(on_relocated: Option<OnRelocated>) -> ProjectRelocation {
    let frame = use_frame();
    let sessions = use_store(&frame.sessions, |state| state.sessions.clone());
    let tasks = use_store(&frame.board, |state| state.tasks.clone());
    let mover = use_hook(|| ProjectMover::new(frame));
    let (pending, progress, is_moving) = (
        use_live(&mover.pending),
        use_live(&mover.progress),
        use_live(&mover.is_moving),
    );
    let requests = mover.clone();
    let request_move = use_callback(move |project| requests.request_move(project));
    let (confirms, cancels) = (mover.clone(), mover.clone());
    let onconfirm = use_callback(move |_: bool| confirms.confirm(on_relocated.clone()));
    let oncancel = use_callback(move |()| cancels.cancel());
    let question = pending.map(|PendingMove { project, new_path }| {
        let is_stopped = |session: &&Shared<Session>| {
            session.project_id == project.id
                && matches!(
                    session.status,
                    SessionStatus::Running | SessionStatus::Queued
                )
        };
        let label =
            |session: &Shared<Session>| (session.id.clone(), session_label(session, &tasks));
        let session_labels: Vec<_> = sessions.iter().filter(is_stopped).map(label).collect();
        rsx! {
            ConfirmDialog {
                title: t!("Move Project Folder"),
                variant: ConfirmVariant::Warning,
                message: rsx! {
                    MoveQuestion { project, new_path, session_labels }
                },
                confirm_label: t!("Move Folder"),
                onconfirm,
                oncancel,
            }
        }
    });
    let relocation_dialog = rsx! {
        {question}
        if is_moving {
            MoveProgress { progress }
        }
    };
    ProjectRelocation {
        request_move,
        relocation_dialog,
        mover,
    }
}
