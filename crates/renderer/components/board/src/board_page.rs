//! What the board needs of the rest of the app: the stores of the window, and what other crates own.
//!
//! Whoever draws the board hands one [`BoardPage`] to it with [`use_board_page_provider`]. The state of the board
//! and of the sessions is read from `BOARD` and `SESSIONS`, and the other stores through their handles here.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    OrUnknown, Session, Swimlane, SwimlaneRole, TaskUpdateInput, WorkflowSummary,
};
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::backlog::Backlog;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::pop_out::PopOuts;
use kangentic_ui_stores::projects::{OpenProjectOutcome, Projects};
use kangentic_ui_stores::sessions::{DetailOptions, SessionReplica};
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::toasts::{
    Callback as ToastCallback, NewToast, ToastAction, ToastStay, Toasts,
};
use kangentic_ui_stores::workflows::Workflows;
use kangentic_ui_stores::workflows_page::WorkflowsPage;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_stores_board::window::{ToastVariant, Window};
use kangentic_ui_stores_board::{Board, Running, Sessions, start};
use kangentic_ui_utils_board::open::{
    PersistentToastInput, TimedToastInput, ToastVariant as HelperVariant,
};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::open::{IpcErrorTexts, OpeningToast, OpeningToasts};
use kangentic_ui_utils_text::open_task_from_notification::{
    TaskWindows, open_task_from_notification,
};
use kangentic_ui_utils_text::session_toggle::TaskSessions;
use kangentic_ui_utils_text::task_automations::TaskAutomationWrites;
use kangentic_ui_utils_text::workflow_refusal::{TaskSessionNow, WorkflowStores};

use crate::open::BoardOthers;

/// The parts of a [`BoardPage`].
pub struct BoardParts {
    pub core: Core,
    pub window: Rc<dyn Window>,
    pub board: Board,
    /// The same store as that of `session_replica`.
    pub sessions: Sessions,
    pub session_replica: SessionReplica,
    pub configs: Configs,
    pub projects: Projects,
    pub workflows: Workflows,
    pub workflows_page: WorkflowsPage,
    pub backlog: Backlog,
    pub ssh: SshHosts,
    pub toasts: Toasts,
    pub pop_outs: PopOuts,
    /// The window's one, which also holds back the reloads that would disturb a drag.
    pub session_updates: SessionUpdates,
    /// What crates own that are not ported yet.
    pub others: Rc<dyn BoardOthers>,
}

/// The app, as the board sees it. A clone is the same one.
#[derive(Clone)]
pub struct BoardPage(Rc<BoardParts>);

impl PartialEq for BoardPage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for BoardPage {
    type Target = BoardParts;

    fn deref(&self) -> &BoardParts {
        &self.0
    }
}

/// Gives the page to every component below.
pub fn use_board_page_provider(page: impl FnOnce() -> BoardPage) -> BoardPage {
    use_context_provider(page)
}

#[must_use]
pub fn use_board_page() -> BoardPage {
    use_context::<BoardPage>()
}

/// What a column is for. `None` is an ordinary one.
#[must_use]
pub fn lane_role(lane: &Swimlane) -> Option<SwimlaneRole> {
    lane.role.as_ref().and_then(OrUnknown::known)
}

/// How a failed request reads: the functions of `src/renderer/lib/ipc-error.ts`.
pub const IPC_ERROR_TEXTS: IpcErrorTexts = IpcErrorTexts {
    describe: ipc_error::describe_ipc_error,
    as_sentence: ipc_error::as_sentence,
    was_reported: ipc_error::ipc_error_was_reported,
};

impl BoardPage {
    #[must_use]
    pub fn new(parts: BoardParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Runs work up to its first wait at once, and the rest without anybody waiting for it. It goes on when the
    /// component that started it is gone.
    pub fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.window.spawn(rest), work)
    }

    /// Asks the core at once. Drop what comes back when no answer is needed.
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.core, |rest| self.window.spawn(rest), message)
    }

    /// `useProjectStore.getState().currentProject?.id`
    #[must_use]
    pub fn project_id(&self) -> Option<String> {
        self.projects.get().current_id().map(str::to_owned)
    }

    /// `useSessionStore.getState().setDetailTaskId`
    pub fn open_detail(&self, task_id: &str, initial_edit: bool) {
        let options = DetailOptions {
            initial_edit,
            ..DetailOptions::default()
        };
        self.session_replica
            .set_detail_task_id(Some(task_id), options);
    }

    /// `openTaskFromNotification`
    pub fn open_task(&self, project_id: &str, task_id: &str) {
        let windows: Rc<dyn TaskWindows> = Rc::new(self.clone());
        open_task_from_notification(&windows, self, project_id, task_id);
    }
}

fn variant_of(variant: HelperVariant) -> ToastVariant {
    match variant {
        HelperVariant::Info => ToastVariant::Info,
        HelperVariant::Warning => ToastVariant::Warning,
        HelperVariant::Error => ToastVariant::Error,
    }
}

fn timed(toast: TimedToastInput) -> NewToast {
    NewToast {
        reported: toast.reported.unwrap_or(false),
        ..NewToast::timed(
            variant_of(toast.variant),
            toast.title,
            toast.message.unwrap_or_default(),
        )
    }
}

impl kangentic_ui_utils_board::open::Toasts for BoardPage {
    fn add_toast(&self, toast: TimedToastInput) {
        self.toasts.add_toast(timed(toast));
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        let callback = |run: Rc<dyn Fn()>| ToastCallback::new(move || run());
        let action = toast.action.map(|action| ToastAction {
            label: action.label,
            icon: action.icon,
            on_click: callback(action.on_click),
        });
        self.toasts.add_toast(NewToast {
            stay: ToastStay::Persistent {
                action,
                on_dismiss: toast.on_dismiss.map(callback),
            },
            ..NewToast::timed(variant_of(toast.variant), toast.title, toast.message)
        })
    }

    fn dismiss_toast(&self, id: &str) {
        self.toasts.set(|state| state.dismiss_toast(id));
    }

    fn is_toast_shown(&self, id: &str) -> bool {
        self.toasts.get().is_shown(id)
    }
}

impl OpeningToasts for BoardPage {
    fn add_opening_toast(&self, toast: OpeningToast) {
        let on_open = toast.on_open;
        let mut shown = timed(toast.toast);
        shown.on_open = Some(ToastCallback::new(move || on_open()));
        if toast.is_persistent {
            shown.stay = ToastStay::Persistent {
                action: None,
                on_dismiss: None,
            };
        }
        self.toasts.add_toast(shown);
    }
}

impl Spawn for BoardPage {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }
}

impl TaskWindows for BoardPage {
    fn is_pop_out_window(&self) -> bool {
        self.others.is_pop_out_window()
    }

    fn reveal_task(&self, project_id: &str, task_id: &str) {
        self.others.reveal_task(project_id, task_id);
    }

    fn request_hide_command_bar(&self) {
        self.sessions.set(|state| state.request_hide_command_bar());
    }

    fn current_project_id(&self) -> Option<String> {
        self.project_id()
    }

    fn set_detail_task_id(&self, task_id: &str) {
        self.open_detail(task_id, false);
    }

    fn set_pending_open_task_id(&self, task_id: Option<&str>) {
        let task_id = task_id.map(str::to_owned);
        self.sessions
            .set(|state| state.pending_open_task_id = task_id);
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool> {
        let opened = self.projects.open_project(project_id);
        Box::pin(async move { opened.await == OpenProjectOutcome::Opened })
    }
}

impl WorkflowStores for BoardPage {
    fn current_project_id(&self) -> Option<String> {
        self.project_id()
    }

    fn summaries(&self) -> Rc<Vec<WorkflowSummary>> {
        Rc::new(self.workflows.get().summaries.to_vec())
    }

    fn home_summaries(&self) -> Rc<IndexMap<String, Vec<WorkflowSummary>>> {
        let state = self.workflows.get();
        let homes = state.home_summaries.iter();
        Rc::new(
            homes
                .map(|(id, summaries)| (id.clone(), summaries.to_vec()))
                .collect(),
        )
    }

    fn session_of_task(&self, task_id: &str) -> Option<TaskSessionNow> {
        let state = self.sessions.get();
        let session = state.session_by_task_id.get(task_id)?;
        Some(TaskSessionNow {
            status: session.status,
            activity: state.session_activity.get(&session.id).copied(),
        })
    }

    fn is_starting(&self, task_id: &str) -> bool {
        self.sessions.get().spawn_progress.contains_key(task_id)
    }

    fn open_workflow(&self, home_project_id: &str, workflow_id: &str, task_id: Option<&str>) {
        let origin = self.others.current_workflow_origin();
        self.workflows_page
            .open_workflow(home_project_id, workflow_id, task_id, origin);
    }

    fn show_links(&self, task_id: &str, home_project_id: &str, workflow_id: &str) {
        drop(
            self.workflows
                .show_links(task_id, home_project_id, workflow_id),
        );
    }
}

impl TaskSessions for BoardPage {
    fn session_id_of_task(&self, task_id: &str) -> Option<String> {
        let state = self.sessions.get();
        state
            .session_by_task_id
            .get(task_id)
            .map(|session| session.id.clone())
    }

    fn suspend_session(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        Box::pin(self.session_replica.suspend_session(task_id, project_id))
    }

    fn resume_session(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<Option<Session>, CaughtError>> {
        let resumed = self
            .session_replica
            .resume_session(task_id, None, project_id);
        Box::pin(async move { Ok(resumed.await?.map(|session| (*session).clone())) })
    }
}

/// Changes one thing: whether the column automations run for a task.
fn automations_edit(task_id: &str, disabled: bool) -> TaskUpdateInput {
    TaskUpdateInput {
        id: task_id.to_owned(),
        automations_disabled: Some(disabled),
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
        artifact_changes: None,
        issue_link_changes: None,
    }
}

impl TaskAutomationWrites for BoardPage {
    fn update_on_board(
        &self,
        task_id: &str,
        disabled: bool,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let updated = self.board.update_task(automations_edit(task_id, disabled));
        Box::pin(async move { updated.await.map(drop) })
    }

    fn update_in_project(
        &self,
        task_id: &str,
        disabled: bool,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let updated = self.ask(kangentic_artifact_viewer::bridge::messages::tasks::Update {
            input: automations_edit(task_id, disabled),
            project_id: Some(project_id.to_owned()),
        });
        Box::pin(async move { updated.await.map(drop) })
    }

    fn resync_board(&self, project_id: &str) {
        self.others.resync_board_after_monitor_write(project_id);
    }
}
