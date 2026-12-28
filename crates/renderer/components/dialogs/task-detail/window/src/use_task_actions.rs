//! What the buttons of a task's window do: `useTaskActions.ts`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::tasks;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::task_artifacts::has_artifact_changes;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::git::{WorktreeRefusalReason, pr_number_from_url};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentCommand, ConfigPatch, Number, OrUnknown, PermissionMode, SwimlaneRole, Task,
    TaskArtifactChanges, TaskIssueLinkChanges, TaskMoveInput, TaskRunMode, TaskSwitchBranchInput,
    TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_backlog::asking::{Show, use_life};
use kangentic_ui_backlog::issue_links::issue_link_draft::{
    draft_add_issue_link, has_issue_link_changes,
};
use kangentic_ui_backlog::issue_links::pending_issue_lookups::pending_issue_lookup;
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_hooks::ipc_error::{
    as_sentence, describe_ipc_error, ipc_error_was_reported, ipc_failure_toast_fields_or,
};
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_stores::toasts::{self, NewToast};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, Shared};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_board::board_workflow::translated_workflow_refusal;
use kangentic_ui_utils_board::open::{self, PersistentToastInput, TimedToastInput, Toasts};
use kangentic_ui_utils_board::task_progress::{SessionDisplayKind, has_session_lifecycle};
use kangentic_ui_utils_text::open::IpcErrorTexts;
use kangentic_ui_utils_text::send_to_backlog_confirm::send_to_backlog_asks_first;
use kangentic_ui_utils_text::session_toggle::{
    SessionToggleDirection, session_failure_body, session_toggle_failure_toast,
    toast_if_reconnected_resume,
};
use serde_json::{Map, json};

use crate::app::{TaskDetailApp, use_task_detail_app};
use crate::task_detail_body::PendingAction;
use crate::task_detail_host::{TaskDetailHost, use_task_detail_host};
use crate::use_branch_config::BranchConfigState;
use crate::use_task_session_state::TaskSessionState;

/// How long the window shows that a session pauses or resumes when nothing comes of it.
const TRANSITION_TIMEOUT_MS: u32 = 5000;

const TEXTS: IpcErrorTexts = IpcErrorTexts {
    describe: describe_ipc_error,
    as_sentence,
    was_reported: ipc_error_was_reported,
};

/// What the edit form of a task holds.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskForm {
    pub title: String,
    pub description: String,
    pub pr_url: String,
    pub labels: Vec<String>,
    /// Changes and not the list, because an agent can add one while the form is open.
    pub artifact_changes: TaskArtifactChanges,
    /// The same.
    pub issue_link_changes: TaskIssueLinkChanges,
    pub priority: Number,
    /// `None` is what the column says, in this one and the next three.
    pub agent_override: Option<String>,
    pub model_override: Option<String>,
    pub effort_override: Option<String>,
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
    /// The board profile. `None` is the default one.
    pub profile_id: Option<String>,
    pub run_mode: OrUnknown<TaskRunMode>,
}

impl TaskForm {
    /// The form before anything is typed.
    #[must_use]
    pub fn of(task: &Task) -> Self {
        Self {
            title: task.title.clone(),
            description: task.description.clone(),
            pr_url: task.pr_url.clone().unwrap_or_default(),
            labels: task.labels.clone(),
            artifact_changes: TaskArtifactChanges::default(),
            issue_link_changes: TaskIssueLinkChanges::default(),
            priority: task.priority,
            agent_override: filled(task.agent_override.as_ref()),
            model_override: filled(task.model_override.as_ref()),
            effort_override: filled(task.effort_override.as_ref()),
            permission_mode: task.permission_mode.clone(),
            profile_id: task.profile_id.clone(),
            run_mode: task.run_mode.clone(),
        }
    }
}

fn filled(text: Option<&String>) -> Option<String> {
    text.filter(|text| !text.is_empty()).cloned()
}

/// What the window shows and holds.
#[derive(Clone)]
pub struct TaskActionsInput {
    pub task: Shared<Task>,
    pub onclose: Callback<()>,
    /// The task has a window of the system to itself, so `onclose` ends this page. What closes the window over the
    /// app at once waits for its answer here. Closing first would lose the toast of a failure.
    pub owns_os_window: bool,
    /// The window opened on its form, so Cancel closes it.
    pub opened_on_form: bool,
    pub form: Signal<TaskForm>,
    pub is_editing: Signal<bool>,
    pub session: TaskSessionState,
    pub is_archived: bool,
    pub is_in_todo: bool,
}

/// What a save does with the window once it went well.
#[derive(Clone, Default)]
pub enum AfterSave {
    /// Shows the task again. A task with no session has nothing to show, and closes.
    #[default]
    Stay,
    Close,
    /// Runs this instead, also when the window is gone by then. So it is no `Callback`, which goes with its component.
    Run(Rc<dyn Fn()>),
}

/// An action whose failure nobody else tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskAction {
    Archive,
    SendToBacklog,
    Move,
}

/// Reports an archive, a move or a send to the backlog that failed, and shows why. The task is still on the board,
/// so the toast opens it.
///
/// A window that is not the board's has no store that would do this. The board tells of its own failed moves.
pub fn report_task_action_failure(
    app: &TaskDetailApp,
    outside: &dyn Outside,
    action: TaskAction,
    task: &Task,
    project_id: Option<&str>,
    error: &CaughtError,
) {
    let (operation, title) = match action {
        TaskAction::Archive => ("archive", t!("Couldn't archive task")),
        TaskAction::SendToBacklog => ("send_to_backlog", t!("Couldn't send to backlog")),
        TaskAction::Move => ("move", t!("Couldn't move task")),
    };
    outside.report_renderer_failure("task_detail", operation, error);
    let reason = describe_ipc_error(error, Some(""));
    let reason = translated_workflow_refusal(&reason, task.display_id)
        .unwrap_or_else(|| as_sentence(&reason));
    let message = format!("\"{}\": {reason}", task.title);
    app.window.add_toast(NewToast {
        reported: ipc_error_was_reported(error),
        on_open: opens_task(app, project_id, &task.id),
        ..NewToast::timed(ToastVariant::Warning, title, message)
    });
}

/// What a click on a toast does when the project of its task is known.
fn opens_task(
    app: &TaskDetailApp,
    project_id: Option<&str>,
    task_id: &str,
) -> Option<toasts::Callback> {
    let (app, project_id, task_id) = (app.clone(), project_id?.to_owned(), task_id.to_owned());
    Some(toasts::Callback::new(move || {
        app.window.open_task(&project_id, &task_id);
    }))
}

/// The toasts of the window, for the functions of `ui-utils-text`. Those show only timed ones here.
struct TimedToasts<'a>(&'a TaskDetailApp);

fn new_toast(toast: TimedToastInput) -> NewToast {
    let variant = match toast.variant {
        open::ToastVariant::Info => ToastVariant::Info,
        open::ToastVariant::Warning => ToastVariant::Warning,
        open::ToastVariant::Error => ToastVariant::Error,
    };
    NewToast {
        reported: toast.reported == Some(true),
        ..NewToast::timed(variant, toast.title, toast.message.unwrap_or_default())
    }
}

impl Toasts for TimedToasts<'_> {
    fn add_toast(&self, toast: TimedToastInput) {
        self.0.window.add_toast(new_toast(toast));
    }
    fn add_persistent_toast(&self, _: PersistentToastInput) -> String {
        String::new()
    }
    fn dismiss_toast(&self, _: &str) {}
    fn is_toast_shown(&self, _: &str) -> bool {
        false
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct State {
    pending: Option<PendingAction>,
    is_saving: bool,
    /// Why the session did not resume.
    resume_error: Option<String>,
    asks_to_delete: bool,
    asks_to_send_to_backlog: bool,
    asks_to_enable_worktree: bool,
}

/// The Branch row when the window was drawn.
struct Branch {
    base_branch: String,
    custom_branch_name: String,
    use_worktree: Option<bool>,
}

/// A save, with what the form held when it was asked for.
struct Save {
    by: TaskActions,
    form: TaskForm,
    base_branch: String,
    branch_changed: bool,
    worktree_changed: bool,
    enables_worktree: bool,
    then: AfterSave,
}

/// What the window can do with its task, as it was last drawn. A function that answers with [`Running`] has
/// started when it returns, and goes on when its answer is dropped.
#[derive(Clone)]
pub struct TaskActions {
    app: TaskDetailApp,
    host: TaskDetailHost,
    outside: Rc<dyn Outside>,
    life: Life,
    given: Rc<TaskActionsInput>,
    branch: Rc<Branch>,
    state: Live<State>,
    /// The save that waits for the person's yes to a worktree.
    waiting_save: Rc<RefCell<Option<Save>>>,
}

#[must_use]
pub fn use_task_actions(input: TaskActionsInput, branch: &BranchConfigState) -> TaskActions {
    let actions = TaskActions {
        app: use_task_detail_app(),
        host: use_task_detail_host(),
        outside: use_outside(),
        life: use_life(),
        given: Rc::new(input),
        branch: Rc::new(Branch {
            base_branch: branch.base_branch.clone(),
            custom_branch_name: branch.custom_branch_name.clone(),
            use_worktree: branch.use_worktree,
        }),
        state: use_hook(Live::default),
        waiting_save: use_hook(Rc::default),
    };
    let pending = use_live(&actions.state).pending;
    let shown = actions.pending_action();
    use_effect_on((pending, shown), {
        let actions = actions.clone();
        move |(pending, shown)| {
            if pending.is_some() && shown.is_none() {
                actions.end_pending();
            }
        }
    });
    // In case the session never gets there.
    use_effect_on(shown, {
        let actions = actions.clone();
        move |shown| {
            let app = actions.app.clone();
            shown.map(|_| app.after(TRANSITION_TIMEOUT_MS, move || actions.end_pending()))
        }
    });
    actions
}

impl TaskActions {
    /// What the session is on its way to. It is over as soon as the session is there.
    #[must_use]
    pub fn pending_action(&self) -> Option<PendingAction> {
        let session = &self.given.session;
        self.state.get().0.pending.filter(|pending| match pending {
            PendingAction::Pausing => {
                !session.is_suspended
                    && has_session_lifecycle(SessionDisplayKind::from(&session.display_state))
            }
            PendingAction::Resuming => !session.is_session_active,
        })
    }

    #[must_use]
    pub fn toggling(&self) -> bool {
        self.pending_action().is_some()
    }

    #[must_use]
    pub fn saving(&self) -> bool {
        self.state.get().0.is_saving
    }

    /// Why the session did not resume, once it was tried. The reason can be empty.
    #[must_use]
    pub fn resume_error(&self) -> Option<String> {
        self.state.get().0.resume_error.clone()
    }

    #[must_use]
    pub fn asks_to_delete(&self) -> bool {
        self.state.get().0.asks_to_delete
    }

    pub fn set_asks_to_delete(&self, asks: bool) {
        self.change(|state| state.asks_to_delete = asks);
    }

    #[must_use]
    pub fn asks_to_send_to_backlog(&self) -> bool {
        self.state.get().0.asks_to_send_to_backlog
    }

    pub fn set_asks_to_send_to_backlog(&self, asks: bool) {
        self.change(|state| state.asks_to_send_to_backlog = asks);
    }

    /// Whether a save waits for the person's yes to a worktree. [`Self::enable_worktree`] and
    /// [`Self::keep_without_worktree`] answer.
    #[must_use]
    pub fn asks_to_enable_worktree(&self) -> bool {
        self.state.get().0.asks_to_enable_worktree
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        self.state.set(|state| change(&mut state.0));
    }

    fn end_pending(&self) {
        self.change(|state| state.pending = None);
    }

    fn task(&self) -> &Task {
        &self.given.task
    }

    /// The task's own project, which is not the open one in a window of the Agent Monitor. `None` with no project
    /// open.
    fn project_id(&self) -> Option<&str> {
        Some(self.host.project_id.as_str()).filter(|id| !id.is_empty())
    }

    /// Does nothing once the window is gone.
    fn close(&self) {
        if !self.life.is_over() {
            self.given.onclose.call(());
        }
    }

    fn report(&self, action: TaskAction, error: &CaughtError) {
        report_task_action_failure(
            &self.app,
            &*self.outside,
            action,
            self.task(),
            self.project_id(),
            error,
        );
    }

    fn warn(&self, title: String, error: &CaughtError) {
        let fields = ipc_failure_toast_fields_or(error, Some(""), None);
        self.app.window.add_toast(NewToast {
            reported: fields.reported,
            ..NewToast::timed(ToastVariant::Warning, title, fields.message)
        });
    }

    /// Tells of something that happened to the task, which the message names.
    fn tell(&self, title: String) {
        let message = format!("\"{}\"", self.task().title);
        self.app
            .window
            .add_toast(NewToast::timed(ToastVariant::Info, title, message));
    }

    fn run<Work: Future<Output = ()> + 'static>(
        &self,
        work: impl FnOnce(Self) -> Work,
    ) -> Running<()> {
        self.app.start(work(self.clone()))
    }

    /// Pauses the session and closes the window, or resumes the session.
    pub fn toggle(&self) -> Running<()> {
        self.run(|this| async move { this.toggle_now().await })
    }

    async fn toggle_now(&self) {
        let session = &self.given.session;
        if !session.can_toggle || self.toggling() {
            return;
        }
        let (task_id, project_id) = (&self.task().id, self.project_id());
        let direction = if session.is_session_active {
            self.change(|state| state.pending = Some(PendingAction::Pausing));
            SessionToggleDirection::Pause
        } else {
            self.change(|state| state.pending = Some(PendingAction::Resuming));
            SessionToggleDirection::Resume
        };
        let toggled = match direction {
            SessionToggleDirection::Pause => {
                // The agent can take seconds to stop, and there is nothing to see meanwhile. The row says
                // already that the session is paused, so it does when the window goes.
                let suspending = self.app.replica.suspend_session(task_id, project_id);
                self.close();
                suspending.await
            }
            SessionToggleDirection::Resume => {
                let prior = session.session.as_ref().map(|session| session.id.clone());
                let resuming = self.app.replica.resume_session(task_id, None, project_id);
                resuming.await.map(|returned| {
                    self.change(|state| state.resume_error = None);
                    let toasts = TimedToasts(&self.app);
                    toast_if_reconnected_resume(prior.as_deref(), returned.as_deref(), &toasts);
                })
            }
        };
        let Err(error) = toggled else {
            self.host.actions.refresh().await;
            return;
        };
        self.outside
            .report_renderer_failure("task_detail", "toggle_session", &error);
        tracing::error!("Toggle session failed: {}", error.message);
        if direction == SessionToggleDirection::Resume {
            let reason = describe_ipc_error(&error, Some(""));
            self.change(|state| state.resume_error = Some(reason));
        }
        let toast = session_toggle_failure_toast(direction, &error, &TEXTS);
        self.app.window.add_toast(new_toast(toast));
        self.end_pending();
    }

    pub fn reset_session(&self) -> Running<()> {
        self.run(|this| async move {
            let resetting = this
                .app
                .replica
                .reset_session(&this.task().id, this.project_id());
            match resetting.await {
                Ok(()) => {
                    this.change(|state| state.resume_error = None);
                    this.host.actions.refresh().await;
                }
                Err(error) => {
                    tracing::error!("Reset session failed: {}", error.message);
                    this.warn(t!("Couldn't reset session"), &error);
                }
            }
        })
    }

    /// Starts the session again with a command.
    pub fn select_command(&self, command: &AgentCommand) -> Running<()> {
        let name = command.display_name.clone();
        self.run(|this| async move { this.run_command(&name).await })
    }

    async fn run_command(&self, name: &str) {
        let (task_id, project_id) = (&self.task().id, self.project_id());
        if task_id.is_empty() || self.toggling() {
            return;
        }
        self.change(|state| state.pending = Some(PendingAction::Resuming));
        let replica = &self.app.replica;
        replica.set_pending_command_label(task_id, name);
        let ran = match replica.suspend_session(task_id, project_id).await {
            Ok(()) => {
                replica
                    .resume_session(task_id, Some(name), project_id)
                    .await
            }
            Err(error) => Err(error),
        };
        let Err(error) = ran else {
            self.host.actions.refresh().await;
            return;
        };
        tracing::error!("Command invocation failed: {}", error.message);
        replica.clear_pending_command_label(task_id);
        self.app.window.add_toast(NewToast {
            reported: ipc_error_was_reported(&error),
            ..NewToast::timed(
                ToastVariant::Warning,
                t!("Couldn't run {commandName}", commandName = name),
                session_failure_body(&error, &TEXTS),
            )
        });
        self.host.actions.refresh().await;
        self.end_pending();
    }

    /// Moves the task to another column, or back to the board from Done. The window closes unless `keep_open`,
    /// also when the board refuses the move, because the card shows why.
    pub fn move_to(&self, swimlane_id: &str, keep_open: bool) -> Running<()> {
        let swimlane_id = swimlane_id.to_owned();
        self.run(|this| async move { this.move_now(&swimlane_id, keep_open).await })
    }

    async fn move_now(&self, swimlane_id: &str, keep_open: bool) {
        let mut lanes = self.host.swimlanes.iter();
        let column_name = lanes.find(|lane| lane.id == swimlane_id).map_or_else(
            || t!("column", context: "unnamed column fallback"),
            |lane| lane.name.clone(),
        );
        let (task, actions) = (self.task(), &self.host.actions);
        let moved = if self.given.is_archived {
            if !self.given.owns_os_window {
                self.close();
            }
            let restoring = actions.unarchive_task(TaskUnarchiveInput {
                id: task.id.clone(),
                target_swimlane_id: swimlane_id.to_owned(),
                position: None,
            });
            restoring.await
        } else {
            let input = TaskMoveInput {
                task_id: task.id.clone(),
                target_swimlane_id: swimlane_id.to_owned(),
                target_position: None,
            };
            actions.move_task(input, false).await
        };
        let moved = match moved {
            Ok(moved) => moved,
            Err(error) => return self.report(TaskAction::Move, &error),
        };
        if self.given.is_archived {
            if !moved {
                return;
            }
            if self.given.owns_os_window {
                self.close();
            }
        } else {
            if actions.is_move_confirm_pending() {
                return;
            }
            if !keep_open {
                self.close();
            }
            // The board has told the person.
            if !moved {
                return;
            }
        }
        let message = t!(
            "\"{taskTitle}\" is now in {columnName}.",
            taskTitle = task.title.as_str(),
            columnName = column_name
        );
        self.app.window.add_toast(NewToast {
            on_open: opens_task(&self.app, self.project_id(), &task.id),
            ..NewToast::timed(ToastVariant::Success, t!("Task moved"), message)
        });
    }

    /// Leaves the form and forgets what was typed. A window that opened on its form closes. `branch` is the row
    /// that was given to [`use_task_actions`].
    pub fn cancel(&self, branch: &BranchConfigState) {
        if self.given.opened_on_form && self.given.session.session.is_none() {
            self.close();
            return;
        }
        self.given.form.show(TaskForm::of(self.task()));
        branch.reset_to_task();
        self.given.is_editing.show(false);
    }

    /// Saves the form, or asks first when that moves a running session to a worktree.
    pub fn save(&self, then: AfterSave) -> Running<()> {
        let task = self.task();
        let base_branch = js::trim(&self.branch.base_branch).to_owned();
        let had_worktree = task.use_worktree.map(|uses| uses != Number::ZERO);
        let wants_worktree = self.branch.use_worktree;
        let enables_worktree =
            !has_worktree(task) && wants_worktree == Some(true) && had_worktree != Some(true);
        let save = Save {
            // Without the place it may wait in, which would keep itself.
            by: Self {
                waiting_save: Rc::default(),
                ..self.clone()
            },
            form: self.given.form.peek().clone(),
            branch_changed: base_branch != task.base_branch.as_deref().unwrap_or_default(),
            base_branch,
            worktree_changed: wants_worktree != had_worktree,
            enables_worktree,
            then,
        };
        if enables_worktree && self.given.session.has_session_context {
            self.waiting_save.replace(Some(save));
            self.change(|state| state.asks_to_enable_worktree = true);
            return self.run(|_| async {});
        }
        self.app.start(save.run())
    }

    /// The person's yes to [`Self::asks_to_enable_worktree`]: the save that waits goes on.
    pub fn enable_worktree(&self) -> Running<()> {
        self.change(|state| state.asks_to_enable_worktree = false);
        let save = self.waiting_save.take();
        self.run(|_| async {
            if let Some(save) = save {
                save.run().await;
            }
        })
    }

    /// The person's no. The form stays as it is.
    pub fn keep_without_worktree(&self) {
        self.change(|state| state.asks_to_enable_worktree = false);
        self.waiting_save.take();
    }

    /// Sends the task to the backlog, or asks first.
    pub fn send_to_backlog(&self) -> Running<()> {
        let skips_question = self.app.configs.get().config.skip_delete_confirm;
        if send_to_backlog_asks_first(self.task(), skips_question) {
            self.set_asks_to_send_to_backlog(true);
            return self.run(|_| async {});
        }
        self.send_to_backlog_now()
    }

    /// The same without a question.
    pub fn send_to_backlog_now(&self) -> Running<()> {
        self.run(|this| async move {
            this.set_asks_to_send_to_backlog(false);
            if !this.given.owns_os_window {
                this.close();
            }
            let sent = this.host.actions.send_to_backlog(&this.task().id);
            if let Err(error) = sent.await {
                return this.report(TaskAction::SendToBacklog, &error);
            }
            if this.given.owns_os_window {
                this.close();
            }
            this.tell(t!("Sent to backlog"));
        })
    }

    /// Moves the task to Done. Its card goes at once.
    pub fn archive(&self) -> Running<()> {
        self.run(|this| async move {
            let is_done = |role: &OrUnknown<SwimlaneRole>| *role == SwimlaneRole::Done;
            let mut lanes = this.host.swimlanes.iter();
            let Some(done) = lanes.find(|lane| lane.role.as_ref().is_some_and(is_done)) else {
                return;
            };
            if !this.given.owns_os_window {
                this.close();
            }
            let task_id = this.task().id.clone();
            this.host.actions.archive_task(&task_id);
            let moving = this.app.ask(tasks::Move {
                input: TaskMoveInput {
                    task_id,
                    target_swimlane_id: done.id.clone(),
                    target_position: None,
                },
                project_id: this.project_id().map(str::to_owned),
            });
            let moved = moving.await;
            if let Err(error) = &moved {
                this.report(TaskAction::Archive, error);
            }
            // The board under the window finds out here how it ended.
            drop(this.host.actions.refresh());
            if moved.is_err() {
                return;
            }
            if this.given.owns_os_window {
                this.close();
            }
            this.tell(t!("Task archived"));
        })
    }

    /// Ends the session and deletes the task. `dont_ask_again` also turns the question off for good.
    ///
    /// The host tells of a delete that failed. Nothing tells of a session that did not end, and the task stays, as
    /// in the original.
    pub fn delete(&self, dont_ask_again: bool) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.app.start(async move {
            if dont_ask_again {
                let patch = Map::from_iter([("skipDeleteConfirm".to_owned(), json!(true))]);
                drop(this.app.configs.update_config(ConfigPatch(patch)));
            }
            this.set_asks_to_delete(false);
            if !this.given.owns_os_window {
                this.close();
            }
            if let Some(session) = &this.given.session.session {
                this.app.replica.kill_session(&session.id).await?;
            }
            this.host.actions.delete_task(&this.task().id).await?;
            if this.given.owns_os_window {
                this.close();
            }
            this.tell(t!("Task deleted"));
            Ok(())
        })
    }
}

pub(crate) fn has_worktree(task: &Task) -> bool {
    task.worktree_path
        .as_ref()
        .is_some_and(|path| !path.is_empty())
}

impl Save {
    async fn run(self) {
        let by = &self.by;
        if by.saving() {
            return;
        }
        by.change(|state| state.is_saving = true);
        if self.write().await {
            // They are the task's now, and are not sent twice.
            let mut form = by.given.form;
            if let Ok(mut form) = form.try_write() {
                form.artifact_changes = TaskArtifactChanges::default();
                form.issue_link_changes = TaskIssueLinkChanges::default();
            }
            match self.then {
                AfterSave::Run(run) => run(),
                AfterSave::Stay if by.given.session.session.is_some() => {
                    by.given.is_editing.show(false)
                }
                AfterSave::Stay | AfterSave::Close => by.close(),
            }
        }
        by.change(|state| state.is_saving = false);
    }

    /// Whether the task was saved. When not, the person has been told, and the form stays.
    async fn write(&self) -> bool {
        let by = &self.by;
        let mut issue_links = self.form.issue_link_changes.clone();
        // The click on Save left the field of a link, and that may have started to look it up.
        if let Some(looking) = pending_issue_lookup(&by.task().id)
            && let Some(link) = looking.await
        {
            issue_links = draft_add_issue_link(&issue_links, &link, &by.task().issue_links);
        }
        let changes = self.changes(issue_links);
        if (has_worktree(by.task()) && self.branch_changed) || self.enables_worktree {
            self.switch_branch(changes).await
        } else {
            self.update(changes).await
        }
    }

    /// Whether the overrides can be set here. A running session has its own places for them.
    fn has_overrides(&self) -> bool {
        !self.by.given.session.is_session_active && !self.by.given.is_archived
    }

    /// What the form changes of the task, without its branch.
    fn changes(&self, issue_links: TaskIssueLinkChanges) -> TaskUpdateInput {
        let form = &self.form;
        let artifacts = Some(form.artifact_changes.clone());
        let mut changes = TaskUpdateInput {
            title: Some(form.title.clone()),
            description: Some(form.description.clone()),
            labels: Some(form.labels.clone()),
            priority: Some(form.priority),
            artifact_changes: artifacts.filter(|changes| has_artifact_changes(Some(changes))),
            issue_link_changes: Some(issue_links).filter(has_issue_link_changes),
            ..no_change(&self.by.task().id)
        };
        let pr_url = js::trim(&form.pr_url);
        if pr_url != self.by.task().pr_url.as_deref().unwrap_or_default() {
            let pr_url = Some(pr_url).filter(|url| !url.is_empty());
            changes.pr_url = Some(pr_url.map(str::to_owned));
            changes.pr_number = Some(pr_url.and_then(pr_number_from_url));
            // What was read of another pull request says nothing of this one.
            changes.pr_state = Some(None);
            changes.pr_merge_readiness = Some(None);
            changes.pr_head_sha = Some(None);
            changes.pr_head_branch = Some(None);
            changes.pr_head_repository = Some(None);
            changes.pr_maintainer_can_push = Some(None);
            changes.pr_head_local_sha = Some(None);
        }
        if self.has_overrides() {
            // The profile goes along with them, because a write without it clears it.
            changes.agent_override = Some(filled(form.agent_override.as_ref()));
            changes.model_override = Some(filled(form.model_override.as_ref()));
            changes.effort_override = Some(filled(form.effort_override.as_ref()));
            changes.permission_mode = Some(form.permission_mode.clone());
            changes.profile_id = Some(form.profile_id.clone());
            changes.run_mode = Some(form.run_mode.clone());
        }
        changes
    }

    /// Whether anything but the branch is another than the task's.
    fn changes_more_than_branch(&self, changes: &TaskUpdateInput) -> bool {
        let (form, task) = (&self.form, self.by.task());
        changes.pr_url.is_some()
            || changes.artifact_changes.is_some()
            || changes.issue_link_changes.is_some()
            || form.title != task.title
            || form.description != task.description
            || form.labels != task.labels
            || form.priority != task.priority
            || form.agent_override != task.agent_override
            || form.model_override != task.model_override
            || form.effort_override != task.effort_override
            || form.permission_mode != task.permission_mode
            || form.profile_id != task.profile_id
            || form.run_mode != task.run_mode
    }

    async fn switch_branch(&self, changes: TaskUpdateInput) -> bool {
        let by = &self.by;
        let switching = by.app.ask(tasks::SwitchBranch {
            input: TaskSwitchBranchInput {
                task_id: by.task().id.clone(),
                new_base_branch: self.base_branch.clone(),
                enable_worktree: self.enables_worktree.then_some(true),
            },
            project_id: by.project_id().map(str::to_owned),
        });
        let saved = match switching.await {
            Ok(_) if self.changes_more_than_branch(&changes) => {
                by.host.actions.update_task(changes).await.map(drop)
            }
            answer => answer.map(drop),
        };
        let Err(error) = saved else {
            by.host.actions.refresh().await;
            return true;
        };
        tracing::error!("switchBranch failed: {}", error.message);
        match WorktreeRefusalReason::from_english(&describe_ipc_error(&error, Some(""))) {
            Some(refusal) => by.app.window.add_toast(NewToast {
                reported: ipc_error_was_reported(&error),
                ..NewToast::timed(
                    ToastVariant::Warning,
                    t!("Couldn't enable worktree"),
                    refusal.message().show(),
                )
            }),
            None => by.warn(t!("Couldn't switch branch"), &error),
        }
        false
    }

    async fn update(&self, mut changes: TaskUpdateInput) -> bool {
        let by = &self.by;
        if self.has_overrides() {
            let branch = &by.branch;
            if self.branch_changed {
                changes.base_branch = Some(filled(Some(&self.base_branch)));
            }
            if self.worktree_changed {
                let uses = branch
                    .use_worktree
                    .map(|uses| Number::from(i32::from(uses)));
                changes.use_worktree = Some(uses);
            }
            if by.given.is_in_todo {
                let name = Some(js::trim(&branch.custom_branch_name));
                changes.branch_name = Some(name.filter(|name| !name.is_empty()).map(str::to_owned));
            }
        }
        let Err(error) = by.host.actions.update_task(changes).await else {
            return true;
        };
        tracing::error!("updateTask failed: {}", error.message);
        by.warn(t!("Couldn't save task"), &error);
        false
    }
}

fn no_change(task_id: &str) -> TaskUpdateInput {
    TaskUpdateInput {
        id: task_id.to_owned(),
        agent_override: None,
        model_override: None,
        effort_override: None,
        permission_mode: None,
        title: None,
        description: None,
        swimlane_id: None,
        position: None,
        agent: None,
        session_id: None,
        worktree_path: None,
        branch_name: None,
        pr_number: None,
        pr_url: None,
        pr_state: None,
        pr_merge_readiness: None,
        pr_head_sha: None,
        pr_head_branch: None,
        pr_head_repository: None,
        pr_maintainer_can_push: None,
        pr_head_local_sha: None,
        head_sha: None,
        pushed_branch: None,
        base_branch: None,
        resolved_base_branch: None,
        use_worktree: None,
        labels: None,
        priority: None,
        profile_id: None,
        run_mode: None,
        automations_disabled: None,
        artifact_changes: None,
        issue_link_changes: None,
    }
}
