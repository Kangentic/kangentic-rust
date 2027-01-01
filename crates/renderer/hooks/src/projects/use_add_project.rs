//! Adding a project: the folder is picked, looked at, made a git repo, and opened.

use std::rc::Rc;

use dioxus::prelude::use_context;
use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_shared_types::ipc::PROJECT_FOLDER_NOT_WRITABLE_PREFIX;
use kangentic_shared_types::{ProjectEnsureGitResult, ProjectPathProbe, SelectFolderOptions};
use kangentic_ui_stores::ssh::SshState;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, Store, start};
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
    /// `Projects::open_project`, which says itself when it fails. Answers whether it is open now.
    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool>;
    /// `Projects::open_project_by_path` with this name. Answers with the id of the project there is now.
    fn open_project_by_path(&self, path: &str, name: &str) -> Answer<Option<String>>;
    /// Whether a group is folded. `None` when there is no such group.
    fn is_group_collapsed(&self, group_id: &str) -> Option<bool>;
    /// `Projects::set_project_group`
    fn set_project_group(&self, project_id: &str, group_id: &str) -> LocalBoxFuture<'static, ()>;
    /// `Projects::toggle_group_collapsed`
    fn toggle_group_collapsed(&self, group_id: &str) -> LocalBoxFuture<'static, ()>;
}

/// Puts a project in a group, and unfolds the group so that its row shows. It goes on by itself.
pub fn place_project_in_group(
    window: &Rc<dyn AddProjectWindow>,
    project_id: &str,
    group_id: &str,
) -> Running<()> {
    let (asked, group_id) = (Rc::clone(window), group_id.to_owned());
    let project_id = project_id.to_owned();
    start(|rest| window.spawn(rest), async move {
        // Deleted while the folder was being picked: the project stays in no group.
        let Some(is_collapsed) = asked.is_group_collapsed(&group_id) else {
            return;
        };
        asked.set_project_group(&project_id, &group_id).await;
        if is_collapsed {
            asked.toggle_group_collapsed(&group_id).await;
        }
    })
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
    /// Asks where the project is when there is a host it could be on, and else for a folder of this computer. The
    /// project joins `group_id`, the group whose menu asked.
    pub fn start_add_project(&self, group_id: Option<String>) {
        if self.ssh.get().hosts.is_empty() {
            self.start_local_add_project(group_id);
        } else {
            self.ssh.set(|ssh| ssh.open_add_project_chooser(group_id));
        }
    }

    /// Asks for a folder of this computer.
    pub fn start_local_add_project(&self, group_id: Option<String>) {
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
                && let Some(toast) = this.add(&path, group_id.as_deref()).await
            {
                this.window.add_toast(toast);
            }
        }));
    }

    /// Adds the folder, and gives the toast that says what the person cannot see.
    async fn add(&self, path: &str, group_id: Option<&str>) -> Option<NewToast> {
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
            if window.open_project(project_id).await
                && let Some(group_id) = group_id
            {
                place_project_in_group(window, project_id, group_id).await;
            }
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
        let added = window
            .open_project_by_path(path, &probe.suggested_name)
            .await;
        if let Ok(Some(project_id)) = &added
            && let Some(group_id) = group_id
        {
            place_project_in_group(window, project_id, group_id).await;
        }
        match added {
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
            Ok(None) => None,
            Ok(Some(_)) if !is_ok => Some(NewToast::timed(
                ToastVariant::Warning,
                t!("Git setup failed"),
                t!("Tasks will share one working tree in this folder."),
            )),
            Ok(Some(_)) => is_created.then(|| {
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
