//! An app with real stores over a core that is not there. The tests and the example pages both use it.
//!
//! What a store asks goes to the [`FakeCore`] as the message the real app sends, so `asked()` shows all of it.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

pub mod elsewhere;

use std::cell::{Cell, RefCell};
use std::future::ready;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_hooks::agents::use_agent_drive_veil::AgentDriveVeilPage;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefWindow;
use kangentic_ui_hooks::git::use_git_work_state::GitWorkWindow;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::knowledge_graph_support::Computer;
use kangentic_ui_hooks::projects::use_cross_project_page::AppPages;
use kangentic_ui_hooks::window::{HooksWindow, WindowFocus};
use kangentic_ui_kit::link::{Answer as RawAnswer, Core, CoreLink, FakeCore, Following, RawUpdate};
use kangentic_ui_stores::backlog::{Backlog, BacklogWindow};
use kangentic_ui_stores::config::{ConfigState, ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::open::ArtifactNotesDraft;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica, SessionReplicaWindow};
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::updater::{Updater, UpdaterWindow};
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores::{Board, Shared, Store, Subscription};
use kangentic_ui_stores_board::Sessions;
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_stores_board::sessions::{SessionWindow, upsert_session};
use kangentic_ui_task_detail::app::{TaskDetailApp, TaskDetailPage, TaskDetailParts};
use kangentic_ui_utils_board::git_branches::{BranchSource, BranchesAnswer};
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_board::terminal::terminal_capture_registry::TerminalCaptures;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_utils_text::projects::project_probe::ProjectPaths;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use kangentic_window_api::messages::{self, Call};
use serde_json::Value;

pub use elsewhere::FakeElsewhere;

/// What the page around the app does: a browser's in the example pages, a queue in a test.
pub trait Host {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>);
    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64;
    fn clear_timer(&self, timer: u64);
}

/// Answers after the code that asked has gone on, as the real core does.
pub struct LaterCore(pub FakeCore);

impl CoreLink for LaterCore {
    fn request(&self, name: &'static str, params: Value) -> RawAnswer {
        let answer = self.0.request(name, params);
        Box::pin(async move {
            let mut has_waited = false;
            std::future::poll_fn(|context| {
                if std::mem::replace(&mut has_waited, true) {
                    return std::task::Poll::Ready(());
                }
                context.waker().wake_by_ref();
                std::task::Poll::Pending
            })
            .await;
            answer.await
        })
    }

    fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        self.0.follow(topic, hear)
    }
}

/// Is told the project and the task.
pub type HearsOpened = Rc<dyn Fn(&str, &str)>;

pub struct FakeWindow {
    core: Core,
    host: Rc<dyn Host>,
    projects: Store<ProjectsState>,
    toasts: RefCell<Option<Toasts>>,
    replica: RefCell<Option<SessionReplica>>,
    next_id: Cell<u64>,
    pub now: Cell<i64>,
    /// Hears which task was opened.
    pub opened: RefCell<Option<HearsOpened>>,
    /// The area and the operation of every failure that was reported.
    pub reported: RefCell<Vec<(String, String)>>,
}

impl FakeWindow {
    fn ask<Message: Request>(&self, message: Message) -> Answer<Message::Answer> {
        Box::pin(ask(&self.core, |rest| self.host.spawn(rest), message))
    }

    fn replica(&self) -> SessionReplica {
        self.replica.borrow().clone().unwrap()
    }
}

fn owned(text: Option<&str>) -> Option<String> {
    text.map(str::to_owned)
}

/// Calls no screen of this crate leads to.
macro_rules! never_asked {
    ($(fn $name:ident($($argument:ty),*) -> $answer:ty;)*) => {
        $(fn $name(&self, $(_: $argument),*) -> Answer<$answer> {
            let message = concat!("nothing here asks for ", stringify!($name)).to_owned();
            Box::pin(ready(Err(CaughtError { message, ..CaughtError::default() })))
        })*
    };
}

impl Window for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.host.spawn(work);
    }

    fn now(&self) -> i64 {
        self.now.get()
    }

    fn current_project(&self) -> Option<OpenProject> {
        let projects = self.projects.get();
        projects
            .current_project
            .as_ref()
            .map(|project| OpenProject {
                id: project.id.clone(),
                path: project.path.clone(),
            })
    }

    fn add_toast(&self, toast: Toast) {
        let toasts = self.toasts.borrow().clone().unwrap();
        toasts.add_toast(NewToast {
            reported: toast.reported == Some(true),
            ..NewToast::timed(toast.variant, toast.title, toast.message)
        });
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.reported
            .borrow_mut()
            .push((area.to_owned(), operation.to_owned()));
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        let fields = ipc_error::ipc_failure_toast_fields_or(error, reason_fallback, None);
        FailureText {
            message: fields.message,
            reported: fields.reported,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }
}

impl Spawn for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.host.spawn(work);
    }
}

impl HooksWindow for FakeWindow {
    fn current_project_id(&self) -> Option<String> {
        self.current_project().map(|project| project.id)
    }

    fn add_toast(&self, toast: NewToast) {
        let toasts = self.toasts.borrow().clone().unwrap();
        toasts.add_toast(toast);
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        if let Some(opened) = &*self.opened.borrow() {
            opened(project_id, task_id);
        }
    }

    /// The same on every computer.
    fn local_time(&self) -> LocalTime {
        LocalTime {
            now: self.now.get() as f64,
            zone: jiff::tz::TimeZone::UTC,
            locale: kangentic_i18n::language(),
        }
    }
}

/// Nobody leaves this window.
impl WindowFocus for FakeWindow {
    fn on_blur(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }

    fn on_focus(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }
}

impl GitWorkWindow for FakeWindow {
    fn work_state(&self, input: &GitWorkStateInput) -> Answer<Option<GitWorkState>> {
        Box::pin(self.ask(messages::git::WorkState {
            input: input.clone(),
        }))
    }

    fn subscribe_diff(&self, folder: &str) {
        drop(self.ask(messages::git::SubscribeDiff {
            worktree_path: folder.to_owned(),
        }));
    }

    fn unsubscribe_diff(&self, folder: &str) {
        drop(self.ask(messages::git::UnsubscribeDiff {
            worktree_path: folder.to_owned(),
        }));
    }

    fn on_diff_changed(&self, _: Box<dyn Fn(&str)>) -> Subscription {
        Subscription::new(|| {})
    }
}

impl BaseRefWindow for FakeWindow {
    fn resolve_ref(
        &self,
        reference: &str,
        project_id: Option<&str>,
        fetch_tag: bool,
    ) -> Answer<GitResolveRefResult> {
        self.ask(messages::git::ResolveRef {
            r#ref: reference.to_owned(),
            project_id: owned(project_id),
            options: fetch_tag.then_some(GitResolveRefOptions {
                fetch_tag: Some(true),
            }),
        })
    }
}

impl BranchSource for FakeWindow {
    fn current_project_id(&self) -> Option<String> {
        HooksWindow::current_project_id(self)
    }

    fn list_branches(&self, project_id: Option<&str>) -> LocalBoxFuture<'static, BranchesAnswer> {
        self.ask(messages::git::ListBranches {
            project_id: owned(project_id),
        })
    }
}

impl ProjectPaths for FakeWindow {
    fn probe_path(
        &self,
        path: &str,
    ) -> LocalBoxFuture<'static, Result<ProjectPathProbe, CaughtError>> {
        self.ask(messages::projects::ProbePath {
            path: path.to_owned(),
        })
    }
}

impl Clock for FakeWindow {
    fn now(&self) -> i64 {
        self.now.get()
    }
}

impl IdWindow for FakeWindow {
    fn new_id(&self) -> String {
        self.next_id.set(self.next_id.get() + 1);
        format!("id-{}", self.next_id.get())
    }
}

impl ConfigWindow for FakeWindow {
    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.ask(messages::config::Set {
            config: patch.clone(),
        })
    }

    fn agents(&self, force_refresh: Option<bool>) -> Answer<Vec<AgentDetectionInfo>> {
        self.ask(messages::agents::List {
            force_refresh,
            project_path: None,
        })
    }

    never_asked! {
        fn config() -> AppConfig;
        fn global_config() -> AppConfig;
        fn project_overrides(&str) -> Option<ConfigPatch>;
        fn set_project_overrides(&str, &ConfigPatch) -> ConfigSetResult;
        fn save_design_guide(&DesignGuideEdit) -> ConfigSetResult;
        fn app_version() -> String;
        fn detect_git(Option<bool>) -> GitDetectResult;
    }

    fn set_config_now(&self, _: &ConfigPatch) {}
    fn leave_settings_field(&self) {}
    fn remember_theme(&self, _: &OrUnknown<ThemeMode>) {}
    fn paint_theme(&self, _: &OrUnknown<ThemeMode>) {}
    fn turn_motion(&self, _: bool) {}
}

impl UpdaterWindow for FakeWindow {
    never_asked! {
        fn update_status() -> UpdateStatus;
        fn release_history() -> ReleaseHistoryResult;
        fn check_for_update() -> ();
        fn install_update() -> UpdateInstallAnswer;
        fn cancel_install() -> ();
    }
}

impl BacklogWindow for FakeWindow {
    fn demote_task(
        &self,
        input: &BacklogDemoteInput,
        project_id: Option<&str>,
    ) -> Answer<BacklogTask> {
        self.ask(messages::backlog::Demote {
            input: input.clone(),
            project_id: owned(project_id),
        })
    }

    fn list_backlog(&self) -> Answer<Vec<BacklogTask>> {
        self.ask(messages::backlog::List {})
    }

    never_asked! {
        fn create_backlog_task(&BacklogTaskCreateInput) -> BacklogTask;
        fn update_backlog_task(&BacklogTaskUpdateInput) -> BacklogTask;
        fn delete_backlog_task(&str) -> ();
        fn reorder_backlog(&[String], Option<&str>) -> ();
        fn delete_backlog_tasks(&[String]) -> ();
        fn promote_backlog_tasks(&BacklogPromoteInput) -> Vec<Task>;
        fn rename_label(&str, &str) -> Number;
        fn delete_label(&str) -> Number;
    }
}

impl SessionWindow for FakeWindow {
    fn save_detail_view_state(
        &self,
        task_id: &str,
        state: &TaskDetailViewState,
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.ask(messages::tasks::SetDetailViewState {
            task_id: task_id.to_owned(),
            state: Some(state.clone()),
            project_id: owned(project_id),
        })
    }

    fn inject_settings(
        &self,
        input: SessionInjectSettingsInput,
    ) -> Answer<SessionInjectSettingsResult> {
        self.ask(messages::sessions::InjectSettings { input })
    }

    never_asked! {
        fn spawn_transient(SpawnTransientSessionInput) -> SpawnTransientSessionResult;
        fn kill_transient(&str, bool) -> ();
        fn set_transient_branch(&str, &str) -> ();
        fn start_shell(&str, &ShellPaneOwner) -> Session;
        fn worktree_head(&str) -> GitWorktreeHeadResult;
        fn crashed_surfaces() -> IndexMap<String, BrowserCrashKind>;
        fn offscreen_surfaces() -> Vec<BrowserOffscreenSurface>;
    }

    fn upsert_session(&self, session: &Shared<Session>) {
        self.replica().set(|state| upsert_session(state, session));
    }

    fn claim_arrival_focus(&self, _: &str) {}

    fn is_task_popped_out(&self, _: &str, _: &str) -> bool {
        false
    }

    fn read_notes_draft(&self, _: &Value) -> ArtifactNotesDraft {
        ArtifactNotesDraft {
            notes: Vec::new(),
            pending: None,
        }
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        self.host.set_timer(delay_ms, ring)
    }

    fn clear_timer(&self, timer: u64) {
        self.host.clear_timer(timer);
    }
}

impl SessionReplicaWindow for FakeWindow {
    fn reset_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(messages::sessions::Reset {
            task_id: task_id.to_owned(),
            project_id: owned(project_id),
        })
    }

    fn suspend_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(messages::sessions::Suspend {
            task_id: task_id.to_owned(),
            project_id: owned(project_id),
        })
    }

    fn resume_session(
        &self,
        task_id: &str,
        resume_prompt: Option<&str>,
        project_id: Option<&str>,
    ) -> Answer<Option<Session>> {
        self.ask(messages::sessions::Resume {
            task_id: task_id.to_owned(),
            resume_prompt: owned(resume_prompt),
            project_id: owned(project_id),
        })
    }

    fn resume_session_on_open(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(messages::sessions::ResumeOnOpen {
            task_id: task_id.to_owned(),
            project_id: owned(project_id),
        })
    }

    fn live_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<Option<Session>> {
        self.ask(messages::sessions::Reconcile {
            task_id: task_id.to_owned(),
            project_id: owned(project_id),
        })
    }

    never_asked! {
        fn list_sessions() -> Vec<Session>;
        fn session_usage(Option<&str>) -> IndexMap<String, SessionUsage>;
        fn session_activity() -> IndexMap<String, ActivityState>;
        fn session_activity_reasons() -> IndexMap<String, ActivityReason>;
        fn session_events(Option<&str>) -> IndexMap<String, Vec<SessionEvent>>;
        fn session_first_output() -> IndexMap<String, bool>;
        fn spawn_progress() -> IndexMap<String, String>;
        fn session_message_trails() -> IndexMap<String, Vec<AssistantMessageTrailEntry>>;
        fn session_queue() -> QueueSnapshot;
        fn spawn_session(&Value, Option<&str>) -> Session;
    }

    fn kill_session(&self, session_id: &str) -> Answer<()> {
        self.ask(messages::sessions::Kill {
            session_id: session_id.to_owned(),
        })
    }

    fn report_sync_failure(&self, _: &'static str, _: &CaughtError) {}
    fn claim_terminal_focus(&self, _: Option<&str>) {}
}

impl BoardWindow for FakeWindow {
    fn list_tasks(&self) -> Answer<Vec<Task>> {
        self.ask(messages::tasks::List { swimlane_id: None })
    }

    fn update_task(&self, input: &TaskUpdateInput, project_id: Option<&str>) -> Answer<Task> {
        self.ask(messages::tasks::Update {
            input: input.clone(),
            project_id: owned(project_id),
        })
    }

    fn delete_task(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(messages::tasks::Delete {
            id: task_id.to_owned(),
            project_id: owned(project_id),
        })
    }

    fn move_task(&self, input: &TaskMoveInput, project_id: Option<&str>) -> Answer<()> {
        self.ask(messages::tasks::Move {
            input: input.clone(),
            project_id: owned(project_id),
        })
    }

    fn unarchive_task(&self, input: &TaskUnarchiveInput, project_id: Option<&str>) -> Answer<Task> {
        self.ask(messages::tasks::Unarchive {
            input: input.clone(),
            project_id: owned(project_id),
        })
    }

    fn check_pending_changes(
        &self,
        input: &GitPendingChangesInput,
    ) -> Answer<GitPendingChangesResult> {
        self.ask(messages::git::CheckPendingChanges {
            input: input.clone(),
        })
    }

    never_asked! {
        fn list_archived_tasks() -> Vec<Task>;
        fn list_archived_preview(u32) -> BoardArchivedPreview;
        fn create_task(&TaskCreateInput, Option<&str>) -> Task;
        fn set_runtime_override(&TaskSetRuntimeOverrideInput, Option<&str>) -> TaskSetRuntimeOverrideResult;
        fn bulk_delete_tasks(&[String], Option<&str>) -> TaskBulkDeleteResult;
        fn bulk_unarchive_tasks(&[String], &str, Option<&str>) -> ();
        fn list_swimlanes() -> Vec<Swimlane>;
        fn create_swimlane(&SwimlaneCreateInput, Option<&str>) -> Swimlane;
        fn update_swimlane(&SwimlaneUpdateInput, Option<&str>) -> Swimlane;
        fn delete_swimlane(&str, Option<&str>) -> ();
        fn reorder_swimlanes(&[String], Option<&str>) -> ();
        fn list_automations(Option<&str>) -> Vec<ColumnAutomation>;
        fn replace_automations_for_column(&str, &[AutomationWriteInput], Option<&str>) -> ();
        fn run_automation_again(&str, &str, Option<&str>) -> AutomationRunAgainResult;
        fn board_profiles(Option<&str>) -> Vec<BoardProfile>;
        fn set_board_profiles(&[BoardProfile], Option<&str>) -> ();
        fn shortcuts() -> Vec<BoardConfigGetShortcutsResultItem>;
        fn last_config_warnings(&str) -> Vec<String>;
        fn apply_board_config(&str) -> Vec<String>;
    }

    fn on_bulk_delete_progress(&self, _: Box<dyn Fn(TaskBulkDeleteProgress)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(false))
    }

    fn is_first_run_over(&self) -> bool {
        true
    }

    fn saved_open_board(&self, _: &str) -> Option<String> {
        None
    }

    fn save_open_board(&self, _: &str, _: &str) {}

    fn ensure_icons(&self, _: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        None
    }

    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>) {
        self.replica().set_spawn_progress(task_id, label);
    }

    fn set_pending_command_label(&self, task_id: &str, label: &str) {
        self.replica().set_pending_command_label(task_id, label);
    }

    fn clear_pending_command_label(&self, task_id: &str) {
        self.replica().clear_pending_command_label(task_id);
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(ready(()))
    }

    fn refused_board_move(&self, _: &Task, _: &str, _: &[Shared<Swimlane>]) -> Option<String> {
        None
    }

    fn refuse_restore_if_locked(&self, _: &Task, _: Option<&Swimlane>) -> bool {
        false
    }

    fn is_workflow_lock_message(&self, _: &str, _: &Task) -> bool {
        false
    }

    fn track_feature_used(&self, _: &'static str) {}
    fn invalidate_project(&self, _: &str) {}
    fn end_first_run(&self) {}
    fn show_workflow_refusal(&self, _: &Task, _: &str) {}
}

/// A page where no time passes.
pub struct StillPage;

impl Timers for StillPage {
    fn now(&self) -> f64 {
        0.0
    }

    fn set_timeout(&self, _: f64, _: Box<dyn FnOnce()>) -> TimerId {
        0
    }

    fn clear_timeout(&self, _: TimerId) {}
}

impl TaskDetailPage for StillPage {
    fn write_clipboard(&self, _: &str) {}

    fn copy_text(&self, _: &str) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        Box::pin(ready(Ok(())))
    }

    fn refit_terminals(&self) {}

    fn next_frame(&self, _: Box<dyn FnOnce()>) -> Subscription {
        Subscription::new(|| {})
    }
}

pub struct FakeApp {
    pub core: FakeCore,
    pub window: Rc<FakeWindow>,
    pub elsewhere: Rc<FakeElsewhere>,
    pub configs: Configs,
    pub toasts: Toasts,
    pub app: TaskDetailApp,
    /// The Browser panes agents work in. The root gives it as a context.
    pub veil: AgentDriveVeilPage,
}

impl FakeApp {
    pub fn new(host: Rc<dyn Host>) -> Self {
        let core = FakeCore::default();
        let link = Core::new(LaterCore(core.clone()));
        Self {
            core,
            ..Self::around(host, link, Rc::new(StillPage))
        }
    }

    /// With a core and a page of the caller's own.
    pub fn around<Page: Timers + TaskDetailPage + 'static>(
        host: Rc<dyn Host>,
        link: Core,
        page: Rc<Page>,
    ) -> Self {
        let core = FakeCore::default();
        let window = Rc::new(FakeWindow {
            core: link,
            host,
            projects: Store::default(),
            toasts: RefCell::default(),
            replica: RefCell::default(),
            next_id: Cell::default(),
            // 2026-11-02T09:00:00.000Z
            now: Cell::new(1_793_610_000_000),
            opened: RefCell::default(),
            reported: RefCell::default(),
        });
        let configs = Configs::new(Store::new(ConfigState::default()), window.clone());
        let toasts = Toasts::new(Store::default(), window.clone(), configs.clone());
        window.toasts.replace(Some(toasts.clone()));
        let updater = Updater::new(Store::default(), window.clone());
        let neighbors = SessionNeighbors {
            configs: configs.clone(),
            updater: updater.clone(),
            reasons: Rc::default(),
        };
        let replica = SessionReplica::new(Store::default(), window.clone(), neighbors);
        window.replica.replace(Some(replica.clone()));
        let board = Board::new(Store::default(), replica.store().clone(), window.clone());
        let elsewhere = Rc::new(FakeElsewhere::default());
        let veil = AgentDriveVeilPage {
            timers: page.clone(),
            sessions: replica.store().clone(),
            drives: Store::default(),
        };
        let app = TaskDetailApp::new(TaskDetailParts {
            core: window.core.clone(),
            window: window.clone(),
            backlog: Backlog::new(Store::default(), window.clone(), board.clone()),
            board,
            sessions: Sessions::new(replica.store().clone(), window.clone()),
            replica,
            configs: configs.clone(),
            projects: window.projects.clone(),
            pages: AppPages {
                usage: Store::default(),
                monitor: Store::default(),
                knowledge_graph: Store::default(),
                workflows: Store::default(),
                announcements: Store::default(),
                updater: updater.store().clone(),
                pop_outs: Store::default(),
                close: Rc::new(|_| {}),
            },
            captures: Rc::new(TerminalCaptures::default()),
            finds: TerminalFindRegistry::default(),
            timers: page.clone(),
            computer: Computer {
                platform: "win32".to_owned(),
                arch: "x64".to_owned(),
            },
            page,
            elsewhere: elsewhere.clone(),
        });
        Self {
            core,
            window,
            elsewhere,
            configs,
            toasts,
            app,
            veil,
        }
    }
}

/// Runs a test's work when the test says so.
#[derive(Default)]
pub struct Queue {
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
}

impl Host for Queue {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }

    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    fn clear_timer(&self, _: u64) {}
}

impl Queue {
    /// Lets all work that can go on, go on.
    pub fn run(&self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        for _ in 0..30 {
            let work = self.work.take();
            let unfinished = work.into_iter().filter_map(|mut work| {
                work.as_mut()
                    .poll(&mut context)
                    .is_pending()
                    .then_some(work)
            });
            let unfinished: Vec<_> = unfinished.collect();
            self.work.borrow_mut().splice(0..0, unfinished);
        }
    }
}

/// The channel and the method of the calls that recordings hold.
fn methods() -> Vec<(&'static str, &'static str)> {
    fn of<Message: Call>() -> (&'static str, &'static str) {
        (Message::NAME, Message::METHOD)
    }
    vec![
        of::<messages::tasks::SetDetailViewState>(),
        of::<messages::transcripts::ListSessions>(),
        of::<messages::pop_out::Open>(),
        of::<messages::attachments::List>(),
        of::<messages::attachments::Add>(),
        of::<messages::attachments::Remove>(),
        of::<messages::attachments::GetDataUrl>(),
        of::<messages::attachments::Open>(),
        of::<messages::sessions::GetTaskReport>(),
        of::<messages::sessions::GetTaskLastMessage>(),
        of::<messages::sessions::Reconcile>(),
        of::<messages::git::TaskChanges>(),
        of::<messages::git::WorkState>(),
        of::<messages::git::SubscribeDiff>(),
        of::<messages::git::UnsubscribeDiff>(),
        of::<messages::git::ResolveRef>(),
        of::<messages::git::BranchSummary>(),
        of::<messages::git::DraftText>(),
        of::<messages::git::Commit>(),
        of::<messages::git::Push>(),
        of::<messages::git::PullPullRequest>(),
        of::<messages::git::CreatePullRequest>(),
        of::<messages::git::StageFiles>(),
        of::<messages::git::FileSnapshot>(),
        of::<messages::git::DiscardFile>(),
        of::<messages::agent::ListCommands>(),
        of::<messages::handoffs::List>(),
        of::<messages::config::Set>(),
        of::<messages::shell::OpenExternal>(),
        of::<messages::shell::OpenPath>(),
        of::<messages::tasks::Update>(),
        of::<messages::tasks::Delete>(),
        of::<messages::tasks::Move>(),
        of::<messages::tasks::Unarchive>(),
        of::<messages::tasks::SwitchBranch>(),
        of::<messages::tasks::ResolvePr>(),
        of::<messages::tasks::UpdateFromBase>(),
        of::<messages::sessions::Reset>(),
        of::<messages::sessions::Suspend>(),
        of::<messages::sessions::Resume>(),
        of::<messages::sessions::Kill>(),
        of::<messages::backlog::Demote>(),
        of::<messages::git::ListBranches>(),
        of::<messages::projects::ProbePath>(),
        of::<messages::backlog_linear::AuthStatus>(),
        of::<messages::backlog_linear::SignIn>(),
        of::<messages::backlog_linear::ReopenSignIn>(),
        of::<messages::backlog_linear::CancelSignIn>(),
        of::<messages::window::Minimize>(),
        of::<messages::window::Maximize>(),
        of::<messages::backlog_linear::SetApiKey>(),
        of::<messages::backlog_linear::ListTeams>(),
        of::<messages::agent::Summarize>(),
        of::<messages::tasks::ResolveIssueLink>(),
    ]
}

/// What the core was asked, as `play` of the recorder writes it down.
pub fn asked(core: &FakeCore) -> Vec<Value> {
    let asked = core.asked().into_iter();
    asked
        .map(|(name, params)| call_line(name, &params).into())
        .collect()
}

/// `["call", method, ...arguments]`
pub fn call_line(name: &str, params: &Value) -> Vec<Value> {
    let methods = methods();
    let method = methods.iter().find(|(channel, _)| *channel == name);
    let mut line = vec![
        "call".into(),
        method.map_or(name, |(_, method)| method).into(),
    ];
    for (key, value) in params.as_object().into_iter().flatten() {
        if key == "descriptor" {
            line.extend([value["kind"].clone(), sorted(value["params"].clone())]);
        } else {
            line.push(sorted(value.clone()));
        }
    }
    // An argument that was left out has no value in the message.
    while line.last().is_some_and(Value::is_null) {
        line.pop();
    }
    line
}

/// The value with its keys in the order of the alphabet, as the recorder writes one.
pub fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let members: std::collections::BTreeMap<String, Value> = members.into_iter().collect();
            let members = members
                .into_iter()
                .map(|(key, member)| (key, sorted(member)));
            members.collect()
        }
        other => other,
    }
}
