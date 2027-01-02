//! An app with real stores and no main process behind them. The tests and the example pages both use it, each with
//! an [`Outside`] of its own.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::{Failure, Request};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_command_bar::command_terminal_page::{
    CommandTerminalMemory, CommandTerminalPage, CommandTerminalParts,
};
use kangentic_ui_command_bar::command_terminal_shortcuts::runnable_shortcuts;
use kangentic_ui_command_bar::elsewhere::CommandTerminalOthers;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::projects::use_cross_project_page::AppPages;
use kangentic_ui_kit::link::{Answer as RawAnswer, Core, CoreLink, Following, RawUpdate};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores::config::{ConfigState, ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::projects::{ProjectWindow, Projects, ProjectsState};
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica, SessionReplicaWindow};
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::updater::{Updater, UpdaterWindow};
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::{BrowserOpenOptions, SessionWindow, upsert_session};
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Sessions, Shared, Store};
use kangentic_ui_utils_board::board::activity_reason_start::ReasonStarts;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::page::Timers;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_window_manager::terminal::browser::PageElement;
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    ConversationInput, ConversationView, ManagedWindow, TaskWorkflowPanelInput, WindowManagers,
    WindowViews, WindowsApp, WindowsHost, WindowsParts,
};
use kangentic_window_api::messages::Call;
use kangentic_window_api::messages::browser::{
    GetCommandTerminalState, NavigatePopOut, SetCommandTerminalState,
};
use kangentic_window_api::messages::config::GetGlobal;
use kangentic_window_api::messages::git::{SubscribeDiff, UnsubscribeDiff};
use kangentic_window_api::messages::own::ReadyTransient;
use kangentic_window_api::messages::pop_out::{Focus, Open};
use kangentic_window_api::messages::sessions::{
    ListCommandTerminalHistory, RemoveCommandTerminalHistory, RenameCommandTerminalHistory,
    RenameTransient, SearchCommandTerminalHistory, WaitForCommandTerminalRestore,
};
use kangentic_window_api::messages::shell::{Exec, OpenExternal, OpenPath};
use kangentic_window_api::messages::window::CaptureRegion;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

pub mod others;
pub mod world;

/// What is around the stores: the main process, and the page.
pub trait Outside {
    /// Asks the main process. `method` is its name in `window.electronAPI`.
    fn call(&self, method: &'static str, arguments: Vec<Value>) -> RawAnswer;
    fn spawn(&self, work: LocalBoxFuture<'static, ()>);
    /// Milliseconds since 1970, UTC.
    fn now(&self) -> i64;
    fn report(&self, area: &'static str, operation: &'static str);
    /// Writes down what a stand-in for another crate was asked to do.
    fn note(&self, line: Value);
    /// The user asked for this session's terminal: `claimArrivalFocus`.
    fn claim_focus(&self, _: &str) {}
}

/// What an app stands on.
pub struct Ground {
    pub outside: Rc<dyn Outside>,
    pub pushes: Rc<dyn Pushes>,
    pub timers: Rc<dyn Timers>,
    pub resizes: WindowTerminalResizes,
    pub layouts: Rc<TerminalLayouts<PageElement>>,
    pub layers: WindowManagers,
    pub views: Rc<dyn WindowViews>,
    pub memory: CommandTerminalMemory,
    pub others: Rc<dyn CommandTerminalOthers>,
    pub find_bars: TerminalFindRegistry,
}

/// The method of each message the Command Terminal sends itself.
macro_rules! methods {
    ($($message:ty),* $(,)?) => { &[$((<$message>::NAME, <$message>::METHOD)),*] };
}
const METHODS: &[(&str, &str)] = methods![
    CaptureRegion,
    Exec,
    Focus,
    GetCommandTerminalState,
    GetGlobal,
    ListCommandTerminalHistory,
    NavigatePopOut,
    Open,
    OpenExternal,
    OpenPath,
    RemoveCommandTerminalHistory,
    RenameCommandTerminalHistory,
    RenameTransient,
    SearchCommandTerminalHistory,
    SetCommandTerminalState,
    SubscribeDiff,
    UnsubscribeDiff,
    WaitForCommandTerminalRestore,
];

struct Link(Rc<dyn Outside>);

impl CoreLink for Link {
    fn request(&self, name: &'static str, params: Value) -> RawAnswer {
        if name == <ReadyTransient as Request>::NAME {
            // 0.74.0 does not say it, so no walk writes it down.
            return Box::pin(async { Ok(Value::Null) });
        }
        let known = METHODS.iter().find(|(channel, _)| *channel == name);
        let Some((_, method)) = known else {
            panic!("{name} is not in METHODS");
        };
        let Value::Object(params) = params else {
            return self.0.call(method, Vec::new());
        };
        self.0
            .call(method, params.into_iter().map(|(_, value)| value).collect())
    }

    fn follow(&self, topic: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        panic!("nothing here follows {topic}")
    }
}

pub struct FakeWindow {
    outside: Rc<dyn Outside>,
    timers: Rc<dyn Timers>,
    page: RefCell<Option<CommandTerminalPage>>,
}

fn caught(failure: Failure) -> CaughtError {
    CaughtError {
        name: Some(failure.name),
        message: failure.message,
        ..CaughtError::default()
    }
}

impl FakeWindow {
    fn call<T: DeserializeOwned + 'static>(
        &self,
        method: &'static str,
        arguments: Vec<Value>,
    ) -> Answer<T> {
        let answer = self.outside.call(method, arguments);
        answer
            .map(|answer| {
                answer
                    .map(|value| serde_json::from_value(value).unwrap())
                    .map_err(caught)
            })
            .boxed_local()
    }

    fn page(&self) -> CommandTerminalPage {
        self.page.borrow().clone().unwrap()
    }
}

/// Methods that ask the main process with what they are given.
macro_rules! asks {
    ($(fn $name:ident($($argument:ident: $type:ty),*) -> $answer:ty = $method:literal;)*) => {
        $(fn $name(&self, $($argument: $type),*) -> Answer<$answer> {
            self.call($method, vec![$(json!($argument)),*])
        })*
    };
}

impl Window for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.outside.spawn(work);
    }

    fn now(&self) -> i64 {
        self.outside.now()
    }

    fn current_project(&self) -> Option<OpenProject> {
        let projects = self.page().projects.get();
        projects
            .current_project
            .as_ref()
            .map(|project| OpenProject {
                id: project.id.clone(),
                path: project.path.clone(),
            })
    }

    fn add_toast(&self, toast: Toast) {
        self.page().toasts.add_toast(NewToast {
            reported: toast.reported == Some(true),
            ..NewToast::timed(toast.variant, toast.title, toast.message)
        });
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.outside.report(area, operation);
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

impl SessionWindow for FakeWindow {
    asks! {
        fn spawn_transient(input: SpawnTransientSessionInput) -> SpawnTransientSessionResult = "sessions.spawnTransient";
        fn set_transient_branch(session_id: &str, branch: &str) -> () = "sessions.setTransientBranch";
        fn inject_settings(input: SessionInjectSettingsInput) -> SessionInjectSettingsResult = "sessions.injectSettings";
        fn start_shell(project_id: &str, owner: &ShellPaneOwner) -> Session = "sessions.startShell";
        fn save_detail_view_state(task_id: &str, state: &TaskDetailViewState, project_id: Option<&str>) -> () = "tasks.setDetailViewState";
        fn crashed_surfaces() -> IndexMap<String, BrowserCrashKind> = "browser.getCrashedSurfaces";
        fn offscreen_surfaces() -> Vec<BrowserOffscreenSurface> = "browser.getOffscreenSurfaces";
    }

    fn kill_transient(&self, session_id: &str, respawn: bool) -> Answer<()> {
        let options = respawn.then(|| json!({ "respawn": true }));
        let arguments = [json!(session_id)].into_iter().chain(options);
        self.call("sessions.killTransient", arguments.collect())
    }

    fn worktree_head(&self, path: &str) -> Answer<GitWorktreeHeadResult> {
        self.call("git.worktreeHead", vec![json!({ "path": path })])
    }

    fn upsert_session(&self, session: &Shared<Session>) {
        self.page().sessions.set(|state| {
            upsert_session(state, session);
        });
    }

    fn claim_arrival_focus(&self, session_id: &str) {
        self.outside.claim_focus(session_id);
    }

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
        self.timers.set_timeout(delay_ms.into(), ring).into()
    }

    fn clear_timer(&self, timer: u64) {
        self.timers.clear_timeout(timer.try_into().unwrap());
    }
}

impl SessionReplicaWindow for FakeWindow {
    asks! {
        fn list_sessions() -> Vec<Session> = "sessions.list";
        fn session_usage(project_id: Option<&str>) -> IndexMap<String, SessionUsage> = "sessions.getUsage";
        fn session_activity() -> IndexMap<String, ActivityState> = "sessions.getActivity";
        fn session_activity_reasons() -> IndexMap<String, ActivityReason> = "sessions.getActivityReasons";
        fn session_events(project_id: Option<&str>) -> IndexMap<String, Vec<SessionEvent>> = "sessions.getEventsCache";
        fn session_first_output() -> IndexMap<String, bool> = "sessions.getFirstOutput";
        fn spawn_progress() -> IndexMap<String, String> = "tasks.getSpawnProgress";
        fn session_message_trails() -> IndexMap<String, Vec<AssistantMessageTrailEntry>> = "sessions.getMessageTrails";
        fn session_queue() -> QueueSnapshot = "sessions.getQueueSnapshot";
        fn spawn_session(input: &Value, project_id: Option<&str>) -> Session = "sessions.spawn";
        fn kill_session(session_id: &str) -> () = "sessions.kill";
        fn reset_session(task_id: &str, project_id: Option<&str>) -> () = "sessions.reset";
        fn suspend_session(task_id: &str, project_id: Option<&str>) -> () = "sessions.suspend";
        fn resume_session(task_id: &str, prompt: Option<&str>, project_id: Option<&str>) -> Option<Session> = "sessions.resume";
        fn resume_session_on_open(task_id: &str, project_id: Option<&str>) -> () = "sessions.resumeOnOpen";
        fn live_session(task_id: &str, project_id: Option<&str>) -> Option<Session> = "sessions.reconcile";
    }

    fn report_sync_failure(&self, _: &'static str, _: &CaughtError) {
        self.outside.report("session_sync", "fetch");
    }

    fn claim_terminal_focus(&self, _: Option<&str>) {}
}

impl IdWindow for FakeWindow {
    fn new_id(&self) -> String {
        format!("toast-{}", self.page().toasts.get().toasts.len())
    }
}

impl ConfigWindow for FakeWindow {
    asks! {
        fn config() -> AppConfig = "config.get";
        fn global_config() -> AppConfig = "config.getGlobal";
        fn set_config(patch: &ConfigPatch) -> ConfigSetResult = "config.set";
        fn project_overrides(path: &str) -> Option<ConfigPatch> = "config.getProjectOverridesByPath";
        fn set_project_overrides(path: &str, overrides: &ConfigPatch) -> ConfigSetResult = "config.setProjectOverrides";
        fn save_design_guide(edit: &DesignGuideEdit) -> ConfigSetResult = "config.saveDesignGuide";
        fn app_version() -> String = "app.getVersion";
        fn detect_git(force_refresh: Option<bool>) -> GitDetectResult = "git.detect";
        fn agents(force_refresh: Option<bool>) -> Vec<AgentDetectionInfo> = "agents.list";
    }

    fn set_config_now(&self, patch: &ConfigPatch) {
        drop(self.outside.call("config.setSync", vec![json!(patch)]));
    }

    fn leave_settings_field(&self) {}
    fn remember_theme(&self, _: &OrUnknown<ThemeMode>) {}
    fn paint_theme(&self, _: &OrUnknown<ThemeMode>) {}
    fn turn_motion(&self, _: bool) {}
}

impl ProjectWindow for FakeWindow {
    asks! {
        fn list_projects() -> Vec<Project> = "projects.list";
        fn create_project(input: &ProjectCreateInput) -> Project = "projects.create";
        fn delete_project(id: &str) -> ProjectDeleteResult = "projects.delete";
        fn open_project(id: &str) -> () = "projects.open";
        fn open_project_row() -> Option<Project> = "projects.getCurrent";
        fn open_project_by_path(path: &str, overrides: Option<&ProjectOpenByPathOverrides>) -> Project = "projects.openByPath";
        fn probe_project_path(path: &str) -> ProjectPathProbe = "projects.probePath";
        fn ensure_git(path: &str) -> ProjectEnsureGitResult = "projects.ensureGit";
        fn reorder_projects(ids: &[String]) -> () = "projects.reorder";
        fn rename_project(id: &str, name: &str) -> Project = "projects.rename";
        fn relocate_project(id: &str, path: &str, options: Option<ProjectRelocateOptions>) -> ProjectRelocateResult = "projects.relocate";
        fn set_project_group(id: &str, group_id: Option<&str>) -> () = "projects.setGroup";
        fn set_project_agent(id: &str, agent: &str) -> Option<Project> = "projects.setDefaultAgent";
        fn set_project_model(id: &str, model: Option<&str>) -> Option<Project> = "projects.setDefaultModel";
        fn set_project_effort(id: &str, effort: Option<&str>) -> Option<Project> = "projects.setDefaultEffort";
        fn paused_tasks() -> PausedTasksByProject = "projects.pausedTasks";
        fn list_boards() -> BoardsByProject = "projectBoards.list";
        fn create_board(project_id: &str, input: &ProjectBoardCreateInput) -> CreatedProjectBoard = "projectBoards.create";
        fn rename_board(project_id: &str, board_id: &str, name: &str) -> RenamedProjectBoard = "projectBoards.rename";
        fn reorder_boards(project_id: &str, ids: &[String]) -> ReorderedProjectBoards = "projectBoards.reorder";
        fn delete_board(project_id: &str, board_id: &str) -> ProjectBoardDeleteResult = "projectBoards.delete";
        fn list_groups() -> Vec<ProjectGroup> = "projectGroups.list";
        fn create_group(input: &ProjectGroupCreateInput) -> ProjectGroup = "projectGroups.create";
        fn update_group(id: &str, name: &str) -> ProjectGroup = "projectGroups.update";
        fn delete_group(id: &str) -> () = "projectGroups.delete";
        fn reorder_groups(ids: &[String]) -> () = "projectGroups.reorder";
        fn set_group_collapsed(id: &str, collapsed: bool) -> () = "projectGroups.setCollapsed";
    }
}

impl UpdaterWindow for FakeWindow {
    asks! {
        fn update_status() -> UpdateStatus = "updater.getStatus";
        fn release_history() -> ReleaseHistoryResult = "updater.getReleaseHistory";
        fn check_for_update() -> () = "updater.checkForUpdate";
        fn install_update() -> UpdateInstallAnswer = "updater.installUpdate";
        fn cancel_install() -> () = "updater.cancelInstall";
    }
}

/// The windows of the Command Terminal have no task, so most of this is for nobody.
impl WindowsHost for FakeWindow {
    fn now(&self) -> i64 {
        self.outside.now()
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.outside.spawn(work);
    }

    fn add_toast(&self, toast: NewToast) {
        self.page().toasts.add_toast(toast);
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.outside.report(area, operation);
    }

    fn open_project(&self, _: &str) {}

    fn load_archived_tasks(&self) -> LocalBoxFuture<'static, ()> {
        std::future::ready(()).boxed_local()
    }

    fn show_board_of_task(&self, _: &str) {}
    fn set_detail_task_id(&self, _: Option<&str>) {}
    fn clear_conversation(&self) {}
    fn resume_on_open(&self, _: &str, _: &str) {}

    fn set_browser_open(&self, owner_key: &str, open: bool, options: &BrowserOpenOptions) {
        self.page()
            .sessions
            .set_browser_open(owner_key, open, options);
    }

    fn close_browser_for_task(&self, _: &str, _: &str) {}
    fn save_workspace_for_project(&self, _: &str, _: SerializedWorkspace) {}
    fn flush_workspace_for_project(&self, _: &str, _: SerializedWorkspace) {}
}

/// For an app that shows no window.
pub struct NoViews;

impl WindowViews for NoViews {
    fn use_conversation(&self, _: ConversationInput) -> ConversationView {
        panic!("there is no conversation here")
    }

    fn command_terminal(&self, _: Shared<ManagedWindow>, _: bool) -> Element {
        VNode::empty()
    }

    fn task_workflow_panel(&self, _: TaskWorkflowPanelInput) -> Element {
        VNode::empty()
    }

    fn runnable_shortcuts(
        &self,
        shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        runnable_shortcuts(shortcuts)
    }
}

/// The value with sorted keys.
pub fn plain(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(plain).collect(),
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members.into_iter().collect();
            members.sort_by(|(left, _), (right, _)| left.cmp(right));
            let members = members
                .into_iter()
                .map(|(key, member)| (key, plain(member)));
            members.collect::<Map<_, _>>().into()
        }
        other => other,
    }
}

/// Makes the app.
pub fn fake_page(ground: Ground) -> CommandTerminalPage {
    let failures = Rc::new(RendererFailures::new(String::new));
    let reports = Rc::clone(&ground.outside);
    failures.set_sink(Some(Rc::new(move |report| {
        reports.report(report.tags.area, report.tags.op)
    })));
    let window = Rc::new(FakeWindow {
        outside: Rc::clone(&ground.outside),
        timers: Rc::clone(&ground.timers),
        page: RefCell::default(),
    });
    let configs = Configs::new(Store::new(ConfigState::default()), window.clone());
    let toasts = Toasts::new(Store::default(), window.clone(), configs.clone());
    let projects = Projects::new(
        Store::new(ProjectsState::default()),
        window.clone(),
        configs.clone(),
    );
    let sessions = Store::default();
    let updater = Updater::new(Store::default(), window.clone());
    let pop_outs = Store::new(PopOutState::default());
    let neighbors = SessionNeighbors {
        configs: configs.clone(),
        updater: updater.clone(),
        reasons: Rc::new(ReasonStarts::default()),
    };
    let windows = WindowsApp::new(WindowsParts {
        layers: ground.layers,
        host: window.clone(),
        views: ground.views,
        core: Core::new(Link(ground.outside)),
        pushes: ground.pushes,
        timers: ground.timers,
        closing: Rc::default(),
        resizes: ground.resizes,
        layouts: ground.layouts,
        overlays: OverlayGate::default(),
        board: Store::default(),
        sessions: sessions.clone(),
        configs: configs.store().clone(),
        projects: projects.store().clone(),
        pop_outs: pop_outs.clone(),
    });
    let page = CommandTerminalPage::new(CommandTerminalParts {
        windows,
        window: window.clone(),
        sessions: Sessions::new(sessions.clone(), window.clone()),
        session_replica: SessionReplica::new(sessions, window.clone(), neighbors),
        configs,
        projects,
        toasts,
        pages: AppPages {
            usage: Store::default(),
            monitor: Store::default(),
            knowledge_graph: Store::default(),
            workflows: Store::default(),
            announcements: Store::default(),
            updater: updater.store().clone(),
            pop_outs,
            close: Rc::new(|_| {}),
        },
        failures,
        find_bars: ground.find_bars,
        others: ground.others,
        memory: ground.memory,
    });
    window.page.replace(Some(page.clone()));
    page
}

/// A project with nothing but a name.
pub fn project(id: &str) -> Shared<Project> {
    let row = json!({
        "id": id, "name": format!("Project {id}"), "path": format!("/work/{id}"), "github_url": null,
        "default_agent": "claude", "default_model": null, "default_effort": null, "group_id": null,
        "position": 0, "last_opened": "", "created_at": "",
    });
    Shared::new(serde_json::from_value(row).unwrap())
}
