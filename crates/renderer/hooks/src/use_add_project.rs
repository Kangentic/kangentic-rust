//! Adding a project: the folder is picked, looked at, made a git repo, and opened.

use std::rc::Rc;

use dioxus::prelude::use_context;
use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_shared_types::ipc::PROJECT_FOLDER_NOT_WRITABLE_PREFIX;
use kangentic_shared_types::{ProjectEnsureGitResult, ProjectPathProbe, SelectFolderOptions};
use kangentic_ui_stores::Store;
use kangentic_ui_stores::ssh::SshState;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_utils_board::open::FailureFields;

use crate::ipc_error::ipc_failure_toast_fields;
use crate::window::{Answer, HooksWindow};

/// What adding a project needs of the window around it. Each function is one call.
pub trait AddProjectWindow: HooksWindow {
    /// `dialog.selectFolder`. The call opens the dialog, not the first poll.
    fn select_folder(&self, options: &SelectFolderOptions) -> Answer<Option<String>>;
    /// `Projects::probe_path`
    fn probe_path(&self, path: &str) -> Answer<ProjectPathProbe>;
    /// `Projects::ensure_git`
    fn ensure_git(&self, path: &str) -> Answer<ProjectEnsureGitResult>;
    /// `Projects::open_project`, which says itself when it fails.
    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()>;
    /// `Projects::open_project_by_path` with this name. Answers whether there is a project now.
    fn open_project_by_path(&self, path: &str, name: &str) -> Answer<bool>;
}

/// The root makes one and gives it as a context. A clone is the same one.
#[derive(Clone)]
pub struct AddProject {
    pub window: Rc<dyn AddProjectWindow>,
    pub ssh: Store<SshState>,
}

fn failure(title: String, fields: FailureFields) -> NewToast {
    NewToast {
        reported: fields.reported,
        ..NewToast::timed(ToastVariant::Error, title, fields.message)
    }
}

impl AddProject {
    /// Asks where the project is when there is a host it could be on, and else for a folder of this computer.
    pub fn start_add_project(&self) {
        if self.ssh.get().hosts.is_empty() {
            self.start_local_add_project();
        } else {
            self.ssh.set(SshState::open_add_project_chooser);
        }
    }

    /// Asks for a folder of this computer.
    pub fn start_local_add_project(&self) {
        let selected = self.window.select_folder(&SelectFolderOptions {
            title: Some(t!("Choose a project folder")),
            button_label: Some(t!("Choose folder")),
            message: Some(t!("Pick the folder that holds your code.")),
            default_path: None,
        });
        let this = self.clone();
        self.window.spawn(Box::pin(async move {
            if let Ok(Some(path)) = selected.await
                && !path.is_empty()
                && let Some(toast) = this.add(&path).await
            {
                this.window.add_toast(toast);
            }
        }));
    }

    /// Adds the folder, and gives the toast that says what the person cannot see.
    async fn add(&self, path: &str) -> Option<NewToast> {
        let window = &self.window;
        let probe = match window.probe_path(path).await {
            Ok(probe) => probe,
            Err(error) => {
                let title = t!("Couldn't read that folder");
                return Some(failure(title, ipc_failure_toast_fields(&error)));
            }
        };
        let known = probe.already_registered_project_id.as_deref();
        if let Some(project_id) = known.filter(|id| !id.is_empty()) {
            window.open_project(project_id).await;
            return None;
        }
        if !probe.exists || !probe.is_directory {
            return Some(NewToast::timed(
                ToastVariant::Error,
                t!("Couldn't open that folder"),
                t!("It may have been moved or renamed."),
            ));
        }
        // A project without git still opens. Its tasks share the folder then.
        let git = window.ensure_git(path).await;
        let (is_ok, is_created) = git.map_or((false, false), |git| (git.ok, git.created));
        match window
            .open_project_by_path(path, &probe.suggested_name)
            .await
        {
            Err(error) => {
                let is_refused = error.name.is_some()
                    && error.message.contains(PROJECT_FOLDER_NOT_WRITABLE_PREFIX);
                let fields = if is_refused {
                    FailureFields {
                        message: t!("Kangentic can't write to that folder."),
                        reported: false,
                    }
                } else {
                    ipc_failure_toast_fields(&error)
                };
                Some(failure(t!("Couldn't add project"), fields))
            }
            Ok(false) => None,
            Ok(true) if !is_ok => Some(NewToast::timed(
                ToastVariant::Warning,
                t!("Git setup failed"),
                t!("Tasks will share one working tree in this folder."),
            )),
            Ok(true) => is_created.then(|| {
                NewToast::timed(
                    ToastVariant::Info,
                    t!("Started a git repo"),
                    t!("Make a first commit so each task gets its own worktree."),
                )
            }),
        }
    }
}

/// `useAddProject`
#[must_use]
pub fn use_add_project() -> AddProject {
    use_context()
}
