//! Commit, push, pull and create a pull request, for whoever shows a checkout: `useGitActions.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::retrieval::answer_agent::automation_agent_ready;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::git::{
    GitActionsAvailable, GitNextStep, available_git_actions, git_next_step, task_pr_head,
};
use kangentic_shared_domain::sessions::is_live_session_status;
use kangentic_shared_types::{
    ActivityReason, GitActionResult, GitActionStep, GitActionTarget, GitCommitInput,
    GitCreatePullRequestInput, GitWorkState, OrUnknown, PRCreateBlockKind, PRState, Task,
};
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_hooks::ipc_error::{as_sentence, ipc_failure_toast_fields};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_git_work_state::{
    GitWorkStateRequest, GitWorkStates, use_git_work_state,
};
use kangentic_ui_stores::toasts::{self, NewToast};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, Shared};

use super::AtPageEnd;
use super::commit_dialog::CommitDialog;
use super::create_pull_request_dialog::CreatePullRequestDialog;
use crate::app::{TaskDetailApp, use_task_detail_app};

/// A folder with work in it.
#[derive(Debug, Clone, PartialEq)]
pub struct GitCheckout {
    pub target: GitActionTarget,
    pub project_id: Option<String>,
    pub project_path: String,
    /// `None` for work in the project's own folder.
    pub worktree_path: Option<String>,
    pub base_branch: String,
    /// `None` in a terminal of its own.
    pub task: Option<Shared<Task>>,
    pub session_id: Option<String>,
}

impl GitCheckout {
    #[must_use]
    pub fn folder(&self) -> &str {
        self.worktree_path.as_deref().unwrap_or(&self.project_path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    Commit,
    CreatePullRequest,
}

/// The dialog keeps the checkout it was opened for, also when the window shows another one.
#[derive(Clone, PartialEq)]
struct OpenDialog {
    kind: DialogKind,
    checkout: GitCheckout,
    state: GitWorkState,
}

/// What can be done now, why something cannot, and the functions that do it.
#[derive(Clone, PartialEq)]
pub struct GitActions {
    pub state: Option<GitWorkState>,
    pub available: GitActionsAvailable,
    pub next_step: Option<GitNextStep>,
    /// The action that runs in this checkout, no matter where it was started.
    pub busy: Option<GitActionStep>,
    /// Why nothing can be done now.
    pub disabled_reason: Option<String>,
    pub commit_disabled_reason: Option<String>,
    pub push_disabled_reason: Option<String>,
    pub pull_disabled_reason: Option<String>,
    pub push_tip: Option<String>,
    pub pull_tip: Option<String>,
    pub create_pull_request_disabled_reason: Option<String>,
    pub open_commit: Callback<()>,
    pub push: Callback<()>,
    pub pull_pull_request: Callback<()>,
    pub open_create_pull_request: Callback<()>,
    /// Draw this somewhere. The dialog that is open puts itself at the end of the page.
    pub dialogs: Option<Element>,
}

fn has_pull_request(task: Option<&Task>) -> bool {
    task.is_some_and(|task| {
        let has_url = task.pr_url.as_ref().is_some_and(|url| !url.is_empty());
        has_url && task.pr_state != Some(OrUnknown::Known(PRState::Closed))
    })
}

fn failure_title(step: GitActionStep) -> String {
    match step {
        GitActionStep::Commit => t!("Couldn't commit"),
        GitActionStep::Push => t!("Couldn't push"),
        GitActionStep::Pull => t!("Couldn't pull"),
        GitActionStep::CreatePullRequest => t!("Couldn't create pull request"),
    }
}

type Answer = Result<GitActionResult, CaughtError>;

/// Runs one action at a time in a checkout, and says how it ended.
#[derive(Clone)]
struct Runner {
    app: TaskDetailApp,
    states: GitWorkStates,
}

impl Runner {
    fn set_busy(&self, folder: &str, step: Option<GitActionStep>) {
        self.app.git_busy().set(|busy| match step {
            Some(step) => drop(busy.0.insert(folder.to_owned(), step)),
            None => drop(busy.0.shift_remove(folder)),
        });
    }

    fn is_busy(&self, folder: &str) -> bool {
        self.app.git_busy().get().0.contains_key(folder)
    }

    /// Says whether the action went well.
    fn run(
        &self,
        step: GitActionStep,
        on: &GitCheckout,
        action: impl FnOnce(&TaskDetailApp) -> Running<Answer>,
    ) -> Running<bool> {
        let (this, folder, has_task) = (self.clone(), on.folder().to_owned(), on.task.is_some());
        self.set_busy(&folder, Some(step));
        let action = action(&self.app);
        self.app.start(async move {
            let went_well = this.tell(step, has_task, action.await);
            this.set_busy(&folder, None);
            this.states.refresh(&folder);
            went_well
        })
    }

    fn tell(&self, step: GitActionStep, has_task: bool, answer: Answer) -> bool {
        let toast = match answer {
            // A task shows its new pull request itself.
            Ok(GitActionResult::Done { pull_request }) => {
                let Some(pull_request) = pull_request.filter(|_| !has_task) else {
                    return true;
                };
                let message = t!(
                    "#{number} is open on its host.",
                    number = pull_request.number.get()
                );
                let app = self.app.clone();
                NewToast {
                    on_open: Some(toasts::Callback::new(move || {
                        drop(app.ask(OpenExternal {
                            url: pull_request.url.clone(),
                        }));
                    })),
                    ..NewToast::timed(ToastVariant::Success, t!("Pull request created"), message)
                }
            }
            Ok(GitActionResult::SentToAgent) => return true,
            Ok(GitActionResult::Held) => NewToast::timed(
                ToastVariant::Info,
                t!("Held for the next agent"),
                t!("The next agent on this task gets the failure in its first message."),
            ),
            Ok(GitActionResult::Failed { step, message }) => NewToast::timed(
                ToastVariant::Error,
                failure_title(step),
                as_sentence(&message),
            ),
            Err(error) => {
                let fields = ipc_failure_toast_fields(&error);
                NewToast {
                    reported: fields.reported,
                    ..NewToast::timed(ToastVariant::Error, failure_title(step), fields.message)
                }
            }
        };
        let went_well = toast.variant != ToastVariant::Error;
        self.app.window.add_toast(toast);
        went_well
    }

    fn commit(&self, on: &GitCheckout, message: String, push_after: bool) -> Running<bool> {
        self.run(GitActionStep::Commit, on, |app| {
            app.ask(git::Commit {
                target: on.target.clone(),
                input: GitCommitInput {
                    message,
                    push_after,
                },
                project_id: on.project_id.clone(),
            })
        })
    }

    fn create_pull_request(
        &self,
        on: &GitCheckout,
        input: GitCreatePullRequestInput,
    ) -> Running<bool> {
        self.run(GitActionStep::CreatePullRequest, on, |app| {
            app.ask(git::CreatePullRequest {
                target: on.target.clone(),
                input,
                project_id: on.project_id.clone(),
            })
        })
    }

    /// Does nothing while another action runs in the checkout.
    fn push(&self, on: &GitCheckout) {
        if !self.is_busy(on.folder()) {
            drop(self.run(GitActionStep::Push, on, |app| {
                app.ask(git::Push {
                    target: on.target.clone(),
                    project_id: on.project_id.clone(),
                })
            }));
        }
    }

    /// The same.
    fn pull_pull_request(&self, on: &GitCheckout) {
        if !self.is_busy(on.folder()) {
            drop(self.run(GitActionStep::Pull, on, |app| {
                app.ask(git::PullPullRequest {
                    target: on.target.clone(),
                    project_id: on.project_id.clone(),
                })
            }));
        }
    }
}

/// How the agent of a checkout is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AgentNow {
    is_mid_turn: bool,
    is_live: bool,
}

fn use_agent_now(app: &TaskDetailApp, session_id: Option<String>) -> AgentNow {
    use_store(app.replica.store(), move |state| {
        let Some(id) = &session_id else {
            return AgentNow {
                is_mid_turn: false,
                is_live: false,
            };
        };
        let activity = state.session_activity.get(id).copied();
        let is_mid_turn = match state
            .session_activity_reason
            .get(id)
            .map(|reason| &**reason)
        {
            Some(ActivityReason::BackgroundShell { .. }) => false,
            Some(ActivityReason::Permission { .. }) => true,
            _ => is_active(activity),
        };
        let mut sessions = state.sessions.iter();
        AgentNow {
            is_mid_turn,
            is_live: sessions
                .any(|session| session.id == *id && is_live_session_status(session.status)),
        }
    })
}

fn request_of(checkout: &GitCheckout, on_host: bool) -> GitWorkStateRequest {
    let task = checkout.task.as_deref();
    GitWorkStateRequest {
        worktree_path: checkout.worktree_path.clone(),
        project_path: checkout.project_path.clone(),
        base_branch: checkout.base_branch.clone(),
        cut_from_branch: task.and_then(|task| task.resolved_base_branch.clone()),
        pushed_branch: task.and_then(|task| task.pushed_branch.clone()),
        pr_merged: task
            .is_some_and(|task| task.pr_state == Some(OrUnknown::Known(PRState::Merged))),
        pr_head: task.and_then(task_pr_head),
        session_id: checkout.session_id.clone(),
        on_host,
    }
}

/// Why Create pull request is off although the host creates them.
fn create_blocked_reason(state: &GitWorkState) -> Option<String> {
    let block = state.create_pull_request_blocked.as_ref()?;
    let provider = block.provider.as_str();
    Some(match block.kind {
        PRCreateBlockKind::SignInMissing => {
            t!(
                "Connect {blockProvider} in Backlog > Import Tasks",
                blockProvider = provider
            )
        }
        PRCreateBlockKind::SignInReadOnly => format!(
            "{}\n{}",
            t!(
                "{blockProvider} sign-in is read-only",
                blockProvider = provider
            ),
            t!("Reconnect it in Backlog > Import Tasks")
        ),
    })
}

/// `enabled` is whether the place that shows this is on screen.
#[must_use]
pub fn use_git_actions(checkout: Option<GitCheckout>, enabled: bool) -> GitActions {
    let app = use_task_detail_app();
    let runner = Runner {
        app: app.clone(),
        states: use_context::<GitWorkStates>(),
    };
    let mut opened = use_signal(|| None::<OpenDialog>);
    let task = checkout.as_ref().and_then(|checkout| checkout.task.clone());
    let folder = checkout.as_ref().map_or("", GitCheckout::folder).to_owned();

    let project_id = checkout
        .as_ref()
        .and_then(|checkout| checkout.project_id.clone());
    let on_host = use_store(&app.projects, move |state| {
        let mut projects = state.projects.iter();
        projects.any(|project| {
            Some(&project.id) == project_id.as_ref() && matches!(project.remote, Some(Some(_)))
        })
    });
    let request = checkout
        .as_ref()
        .map(|checkout| request_of(checkout, on_host));
    let state = use_git_work_state(app.replica.store(), request, enabled);
    let (can_draft, default_branch) = use_store(app.configs.store(), |state| {
        let default_branch = &state.config.git.default_base_branch;
        (
            automation_agent_ready(
                &state.agent_list,
                state.global_config.automation.as_ref(),
                true,
            ),
            if default_branch.is_empty() {
                "main".to_owned()
            } else {
                default_branch.clone()
            },
        )
    });
    let session_id = checkout
        .as_ref()
        .and_then(|checkout| checkout.session_id.clone());
    let agent = use_agent_now(&app, session_id);
    let busy = use_store(app.git_busy(), {
        let folder = folder.clone();
        move |busy| busy.0.get(&folder).copied()
    });

    let disabled_reason = if checkout.is_none() {
        None
    } else if busy.is_some() {
        Some(t!("A git action is running"))
    } else {
        agent
            .is_mid_turn
            .then(|| t!("Available when the agent finishes its turn"))
    };
    let shown = state.as_ref();
    let or_else = |other: Option<String>| disabled_reason.clone().or(other);
    let has_conflicts = shown.is_some_and(|state| state.conflicted_file_count.get() > 0.0);
    let commit_disabled_reason = or_else(has_conflicts.then(|| t!("Resolve the conflicts first")));
    let blocked_by = shown
        .and_then(|state| state.push_blocked_by.as_deref())
        .filter(|by| !by.is_empty());
    let push_disabled_reason = or_else(blocked_by.map(|by| {
        t!(
            "{blockedBy} does not allow edits by maintainers",
            blockedBy = by
        )
    }));
    let push_repository = shown.and_then(|state| state.push_repository.as_deref());
    let push_repository = push_repository.filter(|repository| !repository.is_empty());
    let push_branch = shown
        .and_then(|state| state.push_target.as_deref())
        .unwrap_or_default();
    let push_tip = push_repository.map(|repository| {
        t!(
            "To {pushRepository}, {pushBranch}",
            pushRepository = repository,
            pushBranch = push_branch
        )
    });
    let pull_tip = push_repository.map(|repository| {
        t!(
            "From {pushRepository}, {pushBranch}",
            pushRepository = repository,
            pushBranch = push_branch
        )
    });
    let pull_disabled_reason = or_else(if agent.is_live {
        Some(t!("Available when the agent stops"))
    } else {
        let has_changes = shown.is_some_and(|state| state.uncommitted_file_count.get() > 0.0);
        has_changes.then(|| t!("Commit or discard the changes first"))
    });
    let create_pull_request_disabled_reason = or_else(shown.and_then(create_blocked_reason));
    let has_pull_request = has_pull_request(task.as_deref());

    let open_dialog = use_callback({
        let known = checkout.clone().zip(state.clone());
        move |kind| {
            if let Some((checkout, state)) = known.clone() {
                opened.set(Some(OpenDialog {
                    kind,
                    checkout,
                    state,
                }));
            }
        }
    });
    let push = use_callback({
        let (runner, checkout) = (runner.clone(), checkout.clone());
        move |()| {
            if let Some(checkout) = &checkout {
                runner.push(checkout);
            }
        }
    });
    let pull_pull_request = use_callback({
        let runner = runner.clone();
        move |()| {
            if let Some(checkout) = &checkout {
                runner.pull_pull_request(checkout);
            }
        }
    });

    let oncommit = use_callback({
        let runner = runner.clone();
        move |(message, push_after)| match &*opened.peek() {
            Some(open) => runner.commit(&open.checkout, message, push_after),
            None => runner.app.start(async { false }),
        }
    });
    let oncreate = use_callback(move |input| match &*opened.peek() {
        Some(open) => runner.create_pull_request(&open.checkout, input),
        None => runner.app.start(async { false }),
    });
    let onclose = use_callback(move |()| opened.set(None));
    let dialogs = opened().map(|open| {
        // The state goes unknown while a window is parked, and a dialog that left with it would take the
        // person's text along.
        let newest = state.clone().filter(|_| open.checkout.folder() == folder);
        let state = newest.unwrap_or(open.state);
        let checkout = open.checkout;
        rsx! {
            AtPageEnd {
                if open.kind == DialogKind::Commit {
                    CommitDialog {
                        target: checkout.target,
                        project_id: checkout.project_id,
                        state,
                        can_draft,
                        oncommit,
                        onclose,
                    }
                } else {
                    CreatePullRequestDialog {
                        checkout,
                        state,
                        default_branch,
                        can_draft,
                        oncreate,
                        onclose,
                    }
                }
            }
        }
    });
    GitActions {
        available: available_git_actions(state.as_ref(), has_pull_request),
        next_step: git_next_step(state.as_ref(), has_pull_request),
        busy,
        disabled_reason,
        commit_disabled_reason,
        push_disabled_reason,
        pull_disabled_reason,
        push_tip,
        pull_tip,
        create_pull_request_disabled_reason,
        open_commit: use_callback(move |()| open_dialog.call(DialogKind::Commit)),
        push,
        pull_pull_request,
        open_create_pull_request: use_callback(move |()| {
            open_dialog.call(DialogKind::CreatePullRequest)
        }),
        dialogs,
        state,
    }
}
