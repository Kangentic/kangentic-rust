//! Stage, unstage and discard whole files, for the Changes panel: `useStagingActions.tsx`.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{GitDiscardFileInput, GitStageFilesInput, GitStageFilesInputPaths};
use kangentic_ui_backlog::asking::use_life;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_hooks::use_git_work_state::GitWorkStates;
use kangentic_ui_stores::Running;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::Life;

use super::AtPageEnd;
use super::use_git_actions::GitCheckout;
use crate::app::{TaskDetailApp, use_task_detail_app};

/// What a discarded file becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscardRestoresTo {
    /// As it is in the last commit.
    Commit,
    /// As it is staged.
    Staged,
    /// Gone: git does not know the file yet.
    Deleted,
}

#[derive(Debug, Clone, PartialEq)]
struct PendingDiscard {
    checkout: GitCheckout,
    path: String,
    object_id: Option<String>,
    restores_to: DiscardRestoresTo,
}

/// What the person can do with the files of a checkout.
#[derive(Clone, PartialEq)]
pub struct StagingActions {
    /// Whether there is a checkout at all. An old commit has none.
    pub available: bool,
    /// One of these runs, started in this panel.
    pub busy: bool,
    pub disabled_reason: Option<String>,
    /// Stages the files with `true`, and takes them back with `false`.
    pub stage: Callback<(GitStageFilesInputPaths, bool)>,
    /// Asks before it puts the file back.
    pub request_discard: Callback<(String, DiscardRestoresTo)>,
    /// Draw this somewhere.
    pub dialogs: Option<Element>,
}

#[derive(Clone)]
struct Stager {
    app: TaskDetailApp,
    states: GitWorkStates,
    life: Life,
    busy: Live<bool>,
    pending: Live<Option<PendingDiscard>>,
    /// A second click on Discard waits for the first question.
    reads_snapshot: Rc<Cell<bool>>,
    onchanged: Callback<()>,
}

impl Stager {
    fn is_busy(&self) -> bool {
        self.busy.get().0
    }

    fn tell(&self, title: String, error: &CaughtError) {
        let fields = ipc_failure_toast_fields(error);
        self.app.window.add_toast(NewToast {
            reported: fields.reported,
            ..NewToast::timed(ToastVariant::Error, title, fields.message)
        });
    }

    fn run(
        &self,
        on: &GitCheckout,
        failure_title: String,
        change: impl FnOnce(&TaskDetailApp) -> Running<Result<(), CaughtError>>,
    ) {
        self.busy.set(|busy| busy.0 = true);
        let change = change(&self.app);
        let (this, folder) = (self.clone(), on.folder().to_owned());
        drop(self.app.start(async move {
            if let Err(error) = change.await {
                this.tell(failure_title, &error);
            }
            this.busy.set(|busy| busy.0 = false);
            // Staging writes only the index, and the folder's watcher may not tell of that.
            this.states.refresh(&folder);
            // The panel that wants to know is gone with this.
            if !this.life.is_over() {
                this.onchanged.call(());
            }
        }));
    }

    fn stage(&self, on: &GitCheckout, paths: GitStageFilesInputPaths, staged: bool) {
        if matches!(&paths, GitStageFilesInputPaths::List(paths) if paths.is_empty()) {
            return;
        }
        let failure_title = if staged {
            t!("Couldn't stage changes")
        } else {
            t!("Couldn't unstage changes")
        };
        self.run(on, failure_title, |app| {
            app.ask(git::StageFiles {
                target: on.target.clone(),
                input: GitStageFilesInput { paths, staged },
                project_id: on.project_id.clone(),
            })
        });
    }

    /// Reads what the file is now. The main process refuses to discard it when an agent wrote it since.
    fn request_discard(&self, on: &GitCheckout, path: String, restores_to: DiscardRestoresTo) {
        self.reads_snapshot.set(true);
        let asked = self.app.ask(git::FileSnapshot {
            target: on.target.clone(),
            path: path.clone(),
            project_id: on.project_id.clone(),
        });
        let (this, checkout) = (self.clone(), on.clone());
        drop(self.app.start(async move {
            let snapshot = asked.await;
            this.reads_snapshot.set(false);
            match snapshot {
                Ok(snapshot) => drop(this.pending.set(|pending| {
                    pending.0 = Some(PendingDiscard {
                        checkout,
                        path,
                        object_id: snapshot.object_id,
                        restores_to,
                    });
                })),
                Err(error) => this.tell(t!("Couldn't discard changes"), &error),
            }
        }));
    }

    fn close(&self) {
        self.pending.set(|pending| pending.0 = None);
    }

    fn discard(&self) {
        let Some(discard) = self.pending.get().0.clone() else {
            return;
        };
        self.close();
        let on = &discard.checkout;
        self.run(on, t!("Couldn't discard changes"), |app| {
            app.ask(git::DiscardFile {
                target: on.target.clone(),
                input: GitDiscardFileInput {
                    path: discard.path.clone(),
                    expected_object_id: discard.object_id.clone(),
                },
                project_id: on.project_id.clone(),
            })
        });
    }
}

/// `git_busy` is whether a commit or a push runs in the checkout, which goes first. `onchanged` hears of the
/// end of each change, also of one that failed.
#[must_use]
pub fn use_staging_actions(
    checkout: Option<GitCheckout>,
    git_busy: bool,
    onchanged: Callback<()>,
) -> StagingActions {
    let stager = Stager {
        app: use_task_detail_app(),
        states: use_context::<GitWorkStates>(),
        life: use_life(),
        busy: use_hook(Live::default),
        pending: use_hook(Live::default),
        reads_snapshot: use_hook(Rc::default),
        onchanged,
    };
    let busy = use_live(&stager.busy);
    let pending = use_live(&stager.pending);
    let available = checkout.is_some();
    let stage = use_callback({
        let (stager, checkout) = (stager.clone(), checkout.clone());
        move |(paths, staged)| {
            if let Some(checkout) = checkout.as_ref().filter(|_| !stager.is_busy() && !git_busy) {
                stager.stage(checkout, paths, staged);
            }
        }
    });
    let request_discard = use_callback({
        let stager = stager.clone();
        move |(path, restores_to)| {
            let is_free = !stager.is_busy() && !git_busy && !stager.reads_snapshot.get();
            if let Some(checkout) = checkout.as_ref().filter(|_| is_free) {
                stager.request_discard(checkout, path, restores_to);
            }
        }
    });
    let discard = use_callback({
        let stager = stager.clone();
        move |()| stager.discard()
    });
    let cancel = use_callback(move |()| stager.close());
    StagingActions {
        available,
        busy,
        disabled_reason: (available && git_busy).then(|| t!("A git action is running")),
        stage,
        request_discard,
        dialogs: pending.map(|pending| question(&pending, discard, cancel)),
    }
}

fn question(pending: &PendingDiscard, discard: Callback<()>, cancel: Callback<()>) -> Element {
    let path = pending.path.as_str();
    let name = path.rsplit('/').next().unwrap_or(path);
    let message = match pending.restores_to {
        DiscardRestoresTo::Staged => t!(
            "{pendingName} goes back to its staged version. This can't be undone.",
            pendingName = name
        ),
        DiscardRestoresTo::Deleted => t!(
            "{pendingName} is a new file, so it is deleted. This can't be undone.",
            pendingName = name
        ),
        DiscardRestoresTo::Commit => t!(
            "{pendingName} goes back to the last commit. This can't be undone.",
            pendingName = name
        ),
    };
    rsx! {
        AtPageEnd {
            ConfirmDialog {
                title: t!("Discard changes to {pendingName}?", pendingName = name),
                message,
                confirm_label: t!("Discard"),
                variant: ConfirmVariant::Danger,
                test_id: "changes-discard-confirm",
                onconfirm: move |_| discard.call(()),
                oncancel: move |()| cancel.call(()),
            }
        }
    }
}
