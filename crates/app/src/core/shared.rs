//! What many parts of the app ask for, made once: the open project, the projects, their databases, the settings, the
//! main window and who hears of a change on a board.
//!
//! Each is a thin answer to a trait of the crates that ask. What this thread alone uses is behind an [`Rc`]. What the
//! parts with threads of their own use is `Send` and `Sync`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures_util::future::LocalBoxFuture;
use kangentic_agents_antigravity_qwen::pop_out::PopOutWindowManager;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::mobile_bridge::push::notifier::BoardChanged;
use kangentic_app_config::config::{BoardConfigManager, ConfigManager, app_config};
use kangentic_app_config::databases::Databases;
use kangentic_app_core::quit::ShutdownFlag;
use kangentic_app_messages::app::Windows;
use kangentic_app_messages::ipc_context::{AppWindow, IpcContext};
use kangentic_app_messages::register_all::messages::caught;
use kangentic_app_messages::send_to_renderer::Renderer;
use kangentic_app_messages::task_lifecycle_lock::TaskLifecycleLocks;
use kangentic_app_messages_sessions::task_parts::BulkDeletePage;
use kangentic_app_messages_tasks::projects::{ProjectWindow, ShownProject};
use kangentic_app_messages_tasks::session_resume_controllers::ResumesInFlight;
use kangentic_app_services::agent_spawn::OpenBoard;
use kangentic_app_services::app::{AppState, Failure, MainWindow, OpenProject};
use kangentic_app_services::default_base_branch::resolve_project_default_base_branch;
use kangentic_app_services::pending_conversation_expired::PendingConversationExpired;
use kangentic_app_services::project_repos::ProjectRepos;
use kangentic_app_services::task_write_announce::{BoardEvents, TaskBoardChange, TaskWriteAnnouncer};
use kangentic_automations::app::ErrorFacts;
use kangentic_automations::held_messages::{HeldMessages, HeldParts};
use kangentic_automations::turn_end::{
    AbandonedTurns, AgentMessages, MessageParts, RecapTurns, TurnEndPasses,
};
use kangentic_automations::{ChokepointReports, FailureWindow, SentMessageRuns};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{DevPortListeners, LocalAttachmentFiles, ProjectRepository, RepositoryError};
use kangentic_diagnostics::artifacts::{ArtifactError, outside as artifacts};
use kangentic_pull_requests::linking::ProjectContext;
use kangentic_search_index::app as index;
use kangentic_shared_types::{
    AppConfig, ArtifactsConfig, AutoCommandResultNotice, AutomationInterruptedSummary, AutomationRunFailure,
    ConversationExpiredNotice, LeftoverProcessReport, Number, Project, SpawnWarningKind,
    StopScriptFailedEvent, TaskBulkDeleteProgress, ipc,
};
use kangentic_workflow_core::WorkflowError;
use kangentic_workflow_core::agent_app::{Background, Settings};
use kangentic_workflow_core::app::{self as workflows, Database, Projects};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::sync::mpsc::{self, UnboundedSender};

use super::agent_parts::AgentParts;
use super::desk::Desk;
use super::desktop::{Desktop, PageNumbers};
use super::desktop_side::{BadgeLater, NoticesLater, NotifierLater};
use super::outside::{Log, LogUntilQuit, NoReports};
use super::phones::PhonesLater;
use super::pop_outs;
use super::pushes::Pushes;
use super::stretches;
use super::thread::named;
use super::tools::StartTried;
use super::window_link::WindowLink;
use super::window_place::keep_the_place;
use super::workflows::WorkflowsLater;
use crate::window_messages::{WindowAct, WindowCall};

/// The project the main window shows: `currentProjectId` and `currentProjectPath`. A copy is the same one.
#[derive(Clone, Default)]
pub struct OpenNow(Arc<Mutex<Option<Shown>>>);

struct Shown {
    id: String,
    path: String,
}

impl OpenNow {
    fn read<T>(&self, part: impl FnOnce(&Shown) -> T) -> Option<T> {
        let shown = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        shown.as_ref().map(part)
    }

    fn change(&self, shown: Option<Shown>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = shown;
    }
}

impl OpenProject for OpenNow {
    fn id(&self) -> Option<String> {
        self.read(|shown| shown.id.clone())
    }

    fn path(&self) -> Option<String> {
        self.read(|shown| shown.path.clone())
    }

    fn close(&self) {
        self.change(None);
    }
}

impl ShownProject for OpenNow {
    fn show(&self, project_id: &str, project_path: &str) {
        self.change(Some(Shown {
            id: project_id.to_owned(),
            path: project_path.to_owned(),
        }));
    }
}

/// The open project for the parts of this thread, which ask the [`IpcContext`], and for those with threads of their own,
/// which ask [`OpenNow`]. Both change together.
pub struct ShownEverywhere {
    pub context: Rc<IpcContext>,
    pub open: OpenNow,
}

impl OpenProject for ShownEverywhere {
    fn id(&self) -> Option<String> {
        self.open.id()
    }

    fn path(&self) -> Option<String> {
        self.open.path()
    }

    fn close(&self) {
        OpenProject::close(&*self.context);
        self.open.close();
    }
}

impl ShownProject for ShownEverywhere {
    fn show(&self, project_id: &str, project_path: &str) {
        self.context.show(project_id, project_path);
        self.open.show(project_id, project_path);
    }
}

/// The projects of the app, and their databases. A copy is the same one.
///
/// The original makes a new database for an id that no project has. Here such an id is refused, because only a project's
/// folder can be checked by the guard.
#[derive(Clone)]
pub struct AppProjects {
    pub databases: Arc<Databases>,
    pub open: OpenNow,
    pub dev_ports: Arc<DevPortListeners>,
}

pub type Found<T> = std::result::Result<T, WorkflowError>;

thread_local! {
    /// The folders that passed the check in this turn of the thread.
    static ACCEPTED: RefCell<(u64, HashSet<String>)> = RefCell::default();
}

impl AppProjects {
    pub fn new(desk: &Desk) -> Self {
        Self {
            databases: Arc::clone(&desk.databases),
            open: desk.open_now.clone(),
            dev_ports: Arc::clone(&desk.dev_ports),
        }
    }

    pub fn rows<T>(
        &self,
        work: impl FnOnce(&ProjectRepository<'_>) -> std::result::Result<T, RepositoryError>,
    ) -> Found<T> {
        let global = self.databases.global().map_err(RepositoryError::from)?;
        let projects = ProjectRepository::new(&*global, &SystemStamps, &self.dev_ports, &NoReports, &Log);
        Ok(work(&projects)?)
    }

    /// `resolveProjectContext`: this project, or the open one with none given.
    pub fn context(&self, project_id: Option<&str>) -> std::result::Result<ProjectContext, ArtifactError> {
        let project_id = project_id.map(str::to_owned).or_else(|| self.open.id());
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return Ok(ProjectContext::default());
        };
        let path = self.context_path(&project_id).map_err(|error| told(&error))?;
        Ok(ProjectContext {
            project_id: Some(project_id),
            project_path: path,
        })
    }

    /// Refuses a project that is not there, and one outside the test projects.
    fn check(&self, project_id: &str) -> Found<()> {
        let project = Projects::get(self, project_id)?;
        project
            .map(drop)
            .ok_or_else(|| WorkflowError::Refused("No project is currently open".to_owned()))
    }

    /// Refuses a folder outside the test projects.
    ///
    /// The disk is asked once in each turn of the core's thread. One command asks for the same project for every card of a
    /// board, and all of that is one turn.
    pub fn check_folder(&self, folder: &str) -> Found<()> {
        let turn = stretches::turn_now();
        let is_known = |turn| ACCEPTED.with_borrow(|(of, folders)| *of == turn && folders.contains(folder));
        if turn.is_some_and(is_known) {
            return Ok(());
        }
        let paths = self.databases.paths();
        paths
            .check_project(Path::new(folder))
            .map_err(|refused| WorkflowError::App(refused.into()))?;
        if let Some(turn) = turn {
            ACCEPTED.with_borrow_mut(|(of, folders)| {
                if *of != turn {
                    folders.clear();
                    *of = turn;
                }
                folders.insert(folder.to_owned());
            });
        }
        Ok(())
    }
}

impl Projects for AppProjects {
    fn list(&self) -> Found<Vec<Project>> {
        self.rows(|projects| projects.list())
    }

    fn list_hidden(&self) -> Found<Vec<Project>> {
        self.rows(|projects| projects.list_hidden())
    }

    /// Whoever asks for one project goes on to work in its folder, so one outside the test projects is refused here.
    fn get(&self, project_id: &str) -> Found<Option<Project>> {
        let project = self.rows(|projects| projects.get_by_id(project_id))?;
        if let Some(project) = &project {
            self.check_folder(&project.path)?;
        }
        Ok(project)
    }

    fn is_hidden(&self, project_id: &str) -> Found<bool> {
        self.rows(|projects| projects.is_hidden(project_id))
    }

    fn list_including_hidden(&self) -> Found<Vec<Project>> {
        self.rows(|projects| projects.list_including_hidden())
    }

    fn context_path(&self, project_id: &str) -> Found<Option<String>> {
        if self.open.id().as_deref() == Some(project_id) {
            return Ok(self.open.path());
        }
        Ok(self.get(project_id)?.map(|project| project.path))
    }
}

/// The error as the index's own crate has it.
fn known(error: &(dyn Error + 'static)) -> index::Caught {
    Box::new(caught(error).error().clone())
}

impl index::KnownProjects for AppProjects {
    fn list(&self) -> std::result::Result<Vec<Project>, index::Caught> {
        Projects::list(self).map_err(|error| known(&error))
    }

    fn get(&self, project_id: &str) -> std::result::Result<Option<Project>, index::Caught> {
        Projects::get(self, project_id).map_err(|error| known(&error))
    }

    fn open_project_id(&self) -> Option<String> {
        self.open.id()
    }
}

impl workflows::Databases for AppProjects {
    fn get(&self, project_id: &str) -> Found<Database> {
        self.check(project_id)?;
        workflows::Databases::get(&*self.databases, project_id)
    }

    fn existing(&self, project_id: &str) -> Found<Option<Database>> {
        workflows::Databases::existing(&*self.databases, project_id)
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        workflows::Databases::open(&*self.databases, project_id)
    }

    fn peek(&self, project_id: &str, read: &mut dyn FnMut(&Connection) -> Found<()>) -> Found<()> {
        workflows::Databases::peek(&*self.databases, project_id, read)
    }
}

/// The failure as the parts with threads of their own have it.
fn told(error: &(dyn Error + 'static)) -> ArtifactError {
    caught(error).into()
}

impl artifacts::ProjectDatabases for AppProjects {
    fn with_existing(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> std::result::Result<(), ArtifactError> {
        let existing = self.databases.existing_project(project_id);
        if let Some(connection) = existing.map_err(|error| told(&RepositoryError::from(error)))? {
            work(&connection);
        }
        Ok(())
    }

    fn with_project(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> std::result::Result<(), ArtifactError> {
        self.check(project_id).map_err(|error| told(&error))?;
        let connection = self.databases.project(project_id);
        work(&*connection.map_err(|error| told(&RepositoryError::from(error)))?);
        Ok(())
    }
}

impl artifacts::Projects for AppProjects {
    fn get(&self, project_id: &str) -> std::result::Result<Option<Project>, ArtifactError> {
        Projects::get(self, project_id).map_err(|error| told(&error))
    }

    fn has_any(&self) -> std::result::Result<bool, ArtifactError> {
        let projects = Projects::list(self).map_err(|error| told(&error))?;
        Ok(!projects.is_empty())
    }

    fn current(&self) -> Option<String> {
        self.open.id()
    }
}

/// The settings of the app and of its projects. A copy is the same one.
#[derive(Clone)]
pub struct AppSettings {
    pub configs: ConfigManager,
    pub board_files: BoardConfigManager,
}

impl AppSettings {
    pub fn new(desk: &Desk) -> Self {
        Self {
            configs: desk.configs.clone(),
            board_files: desk.board_files.clone(),
        }
    }

    /// `resolveProjectDefaultBaseBranch`
    pub fn default_base_branch(&self, project_path: &str) -> String {
        resolve_project_default_base_branch(&self.board_files, &self.configs, project_path)
    }
}

impl Settings for AppSettings {
    fn effective(&self, project_path: &str) -> Rc<AppConfig> {
        Rc::new(app_config(
            &self.configs.effective_config(Some(Path::new(project_path))),
        ))
    }

    fn global(&self) -> Rc<AppConfig> {
        Rc::new(app_config(&self.configs.load()))
    }

    fn default_base_branch(&self, project_path: &str) -> String {
        Self::default_base_branch(self, project_path)
    }
}

impl OpenBoard for AppSettings {
    fn default_base_branch(&self) -> Option<String> {
        self.board_files.default_base_branch()
    }
}

impl artifacts::Settings for AppSettings {
    fn load(&self) -> AppConfig {
        app_config(&self.configs.load())
    }

    fn effective(&self, project_path: Option<&str>) -> AppConfig {
        app_config(&self.configs.effective_config(project_path.map(Path::new)))
    }

    fn save_artifacts(&self, artifacts: ArtifactsConfig) -> bool {
        match json!({ "artifacts": artifacts }) {
            Value::Object(changes) => self.configs.save(&changes),
            _ => false,
        }
    }
}

/// `isShuttingDown`. Work that has begun goes on for a moment while the agents end.
#[derive(Clone)]
pub struct Running(Arc<ShutdownFlag>);

impl AppState for Running {
    fn is_shutting_down(&self) -> bool {
        self.0.is_set()
    }
}

/// Work of this thread that nobody waits for.
pub struct OnTheDesk;

#[cfg(test)]
thread_local! {
    /// How much of it began so far, on the desk of a test.
    pub static BEGUN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Background for OnTheDesk {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        #[cfg(test)]
        BEGUN.with(|begun| begun.set(begun.get() + 1));
        tokio::task::spawn_local(named("background work", work));
    }
}

/// What a report says of a failure.
pub struct Facts;

impl ErrorFacts for Facts {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        caught(error)
    }
}

type OnBoardChange = Rc<dyn Fn(&str, &TaskBoardChange)>;

/// `boardEvents`: who hears that a board changed.
#[derive(Clone, Default)]
pub struct BoardBus(Rc<RefCell<Vec<OnBoardChange>>>);

impl BoardBus {
    /// `boardEvents.on('changed', listener)`
    pub fn listen(&self, listener: impl Fn(&str, &TaskBoardChange) + 'static) {
        self.0.borrow_mut().push(Rc::new(listener));
    }
}

impl BoardEvents for BoardBus {
    fn board_changed(&self, project_id: &str, change: &TaskBoardChange) -> std::result::Result<(), Failure> {
        // One that listens may add another.
        let listeners = self.0.borrow().clone();
        for listener in listeners {
            listener(project_id, change);
        }
        Ok(())
    }
}

/// What the parts with threads of their own tell the windows, and those who follow a board.
#[derive(Clone)]
pub struct Announcer {
    pub pushes: Pushes,
    changes: UnboundedSender<BoardChanged>,
}

impl Announcer {
    /// Has to be called on the desk's thread, where those who follow a board are.
    fn new(pushes: Pushes, board: BoardBus) -> Self {
        let (changes, mut told) = mpsc::unbounded_channel::<BoardChanged>();
        tokio::task::spawn_local(async move {
            while let Some(BoardChanged {
                project_id,
                change,
                ids,
            }) = told.recv().await
            {
                // It never fails.
                let _ = board.board_changed(&project_id, &TaskBoardChange { change, ids });
            }
        });
        Self { pushes, changes }
    }
}

impl artifacts::Announcements for Announcer {
    fn send_to_renderer(&self, channel: &str, arguments: &[Value]) {
        self.pushes.send_on(channel, arguments);
    }

    fn broadcast(&self, channel: &str) {
        self.pushes.send_on(channel, &[]);
    }

    fn board_changed(&self, event: BoardChanged) {
        // Fails only while the core ends.
        let _ = self.changes.send(event);
    }
}

/// The way of a message to an agent, once for the whole app.
#[derive(Clone)]
pub struct Messaging {
    pub messages: Rc<AgentMessages>,
    /// The messages that wait for a task's next agent.
    pub held: Rc<HeldMessages>,
    pub passes: Rc<TurnEndPasses>,
    /// The turns that were left for newer work.
    pub abandoned: Rc<AbandonedTurns>,
    pub recaps: Rc<RecapTurns>,
}

impl Messaging {
    fn new(
        desk: &Desk,
        projects: &AppProjects,
        agents: &AgentParts,
        reports: &Rc<ChokepointReports>,
    ) -> Self {
        let abandoned = Rc::<AbandonedTurns>::default();
        let passes = TurnEndPasses::new(Rc::clone(&abandoned));
        let recaps = RecapTurns::new(Rc::clone(&desk.timers));
        let messages = AgentMessages::new(MessageParts {
            sessions: Rc::clone(&agents.typing),
            turns: Rc::clone(&agents.waits),
            keys: Rc::clone(&agents.keys),
            terminal: Rc::clone(&agents.paste),
            paste_errors: Rc::clone(&agents.paste_errors),
            rules: Rc::clone(&agents.rules),
            passes: Rc::clone(&passes),
            timers: Rc::clone(&desk.timers),
            background: Rc::new(OnTheDesk),
        });
        let held = HeldMessages::new(HeldParts {
            databases: Rc::new(projects.clone()),
            stamps: Rc::new(SystemStamps),
            variables: Rc::clone(&agents.variables),
            reports: reports.clone(),
            messages: Rc::clone(&messages),
            recaps: Rc::clone(&recaps),
        });
        Self {
            messages,
            held,
            passes,
            abandoned,
            recaps,
        }
    }
}

/// All of this, once for the whole app.
pub struct Shared {
    pub projects: AppProjects,
    pub settings: AppSettings,
    pub window: MainPage,
    /// The dialogs, the clipboard and all else that the window's program does.
    pub desktop: Desktop,
    /// The windows beside the main one.
    pub pop_outs: Rc<PopOutWindowManager>,
    /// Shows what a workflow says on the desktop, once the notices are made.
    pub notifier: NotifierLater,
    /// Shows what an automation of a column says there.
    pub notices: NoticesLater,
    /// The number on the app's icon, once it is made.
    pub badge: BadgeLater,
    /// The link to the paired phones, once it is made.
    pub phones: PhonesLater,
    pub board: BoardBus,
    pub announcements: Announcer,
    pub reports: Rc<ChokepointReports>,
    pub agents: AgentParts,
    /// `withTaskLock`: one change of a task at a time.
    pub locks: TaskLifecycleLocks,
    pub workflows: WorkflowsLater,
    pub messaging: Messaging,
    /// The conversations that a page has to hear are gone, until it asks.
    pub expired: Rc<PendingConversationExpired>,
    /// The starts and resumes that a pause or a move can call off.
    pub resumes: ResumesInFlight,
    /// The automation runs whose message is still on its way.
    pub sent_runs: Rc<SentMessageRuns>,
    /// Whoever gives an agent the address of the tool server waits for this first.
    pub tools_tried: StartTried,
    pub running: Running,
}

impl Shared {
    pub fn new(desk: &Desk, numbers: PageNumbers, agents: AgentParts) -> Self {
        let board = BoardBus::default();
        let projects = AppProjects::new(desk);
        let log = Arc::new(LogUntilQuit(Arc::clone(&desk.quitting)));
        let reports = Rc::new(ChokepointReports::new(log, Rc::new(Facts)));
        let main = Arc::clone(&numbers.main);
        let desktop = Desktop::new(desk.window.clone(), desk.pushes.clone(), numbers);
        keep_the_place(desk, &desktop);
        let phones = PhonesLater::default();
        Self {
            messaging: Messaging::new(desk, &projects, &agents, &reports),
            projects,
            settings: AppSettings::new(desk),
            window: MainPage {
                pushes: desk.pushes.clone(),
                page: main,
                link: desk.window.clone(),
            },
            pop_outs: pop_outs::manager(desk, &desktop),
            desktop,
            notifier: NotifierLater::default(),
            notices: NoticesLater::new(phones.clone()),
            badge: BadgeLater::default(),
            phones,
            announcements: Announcer::new(desk.pushes.clone(), board.clone()),
            board,
            sent_runs: Rc::new(SentMessageRuns::new(reports.clone())),
            reports,
            agents,
            locks: TaskLifecycleLocks::default(),
            workflows: desk.workflows.clone(),
            expired: Rc::default(),
            resumes: ResumesInFlight::default(),
            tools_tried: StartTried::default(),
            running: Running(Arc::clone(&desk.quitting)),
        }
    }

    /// `getProjectRepos`
    pub fn repos(&self) -> ProjectRepos {
        ProjectRepos {
            open: Rc::new(self.projects.open.clone()),
            projects: Rc::new(self.projects.clone()),
            databases: Rc::new(self.projects.clone()),
            stamps: Rc::new(SystemStamps),
            failure_log: Rc::new(Log),
            attachment_files: Rc::new(LocalAttachmentFiles),
        }
    }

    pub fn announcer(&self) -> TaskWriteAnnouncer {
        TaskWriteAnnouncer {
            window: Rc::new(self.window.clone()),
            board_events: Rc::new(self.board.clone()),
            app: Rc::new(self.running.clone()),
            reports: self.reports.clone(),
        }
    }
}

/// The app's main window. The core has no window of its own, so what it says goes to whoever is connected, and to nobody
/// while no window is there.
#[derive(Clone)]
pub struct MainPage {
    pub pushes: Pushes,
    /// The number of the main window's page: the one that connected last without a number of its own.
    pub page: Arc<AtomicU32>,
    pub link: WindowLink,
}

impl MainPage {
    fn push(&self, channel: &str, values: &[Value]) {
        self.pushes.send_on(channel, values);
    }
}

impl FailureWindow for MainPage {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn automation_run_failed(&self, failure: &AutomationRunFailure) {
        self.push(ipc::AUTOMATION_RUN_FAILED, &[json!(failure)]);
    }

    fn stop_script_failed(&self, event: &StopScriptFailedEvent) {
        self.push(ipc::STOP_SCRIPT_FAILED, &[json!(event)]);
    }
}

impl Renderer for MainPage {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn send(&self, channel: &str, values: &[Value]) -> std::result::Result<(), Failure> {
        self.push(channel, values);
        Ok(())
    }
}

impl AppWindow for MainPage {
    fn is_focused(&self) -> bool {
        self.link.standing(None).is_some_and(|now| now.focused)
    }

    fn flash_frame(&self) {
        let act = WindowAct::Flash;
        self.link.tell(WindowCall::OnWindow { page: None, act });
    }
}

impl BulkDeletePage for MainPage {
    fn progress(&self, progress: &TaskBulkDeleteProgress) {
        self.push(ipc::TASK_BULK_DELETE_PROGRESS, &[json!(progress)]);
    }
}

impl ProjectWindow for MainPage {
    fn runs_interrupted(&self, project_id: &str, count: usize) {
        let summary = AutomationInterruptedSummary {
            project_id: project_id.to_owned(),
            count: Number::from(u32::try_from(count).unwrap_or(u32::MAX)),
        };
        self.push(ipc::AUTOMATION_RUNS_INTERRUPTED, &[json!(summary)]);
    }

    fn links_changed(&self, project_id: &str) -> std::result::Result<(), Failure> {
        self.push(ipc::TASK_PR_LINK_CHANGED, &[json!(project_id)]);
        Ok(())
    }
}

/// Everybody whose kind of window hears the channel.
impl Windows for MainPage {
    fn broadcast(&self, channel: &str, values: &[Value]) {
        self.push(channel, values);
    }
}

impl MainWindow for MainPage {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn page_id(&self) -> u32 {
        self.page.load(Ordering::Relaxed)
    }

    fn project_list_changed(&self) {
        self.push(ipc::PROJECT_LIST_CHANGED, &[]);
    }

    fn task_changed_in_other_window(&self, project_id: &str) -> std::result::Result<(), Failure> {
        self.push(ipc::TASK_CHANGED_IN_OTHER_WINDOW, &[json!(project_id)]);
        Ok(())
    }

    fn leftover_processes(&self, report: &LeftoverProcessReport) -> std::result::Result<(), Failure> {
        self.push(ipc::LEFTOVER_PROCESSES_REPORT, &[json!(report)]);
        Ok(())
    }

    fn auto_command_result(&self, notice: &AutoCommandResultNotice) -> std::result::Result<(), Failure> {
        self.push(ipc::TASK_AUTO_COMMAND_RESULT, &[json!(notice)]);
        Ok(())
    }

    fn spawn_blocked(&self, task_id: &str, title: &str, reason: &str, project_id: Option<&str>) {
        let values = [json!(task_id), json!(title), json!(reason), json!(project_id)];
        self.push(ipc::TASK_SPAWN_BLOCKED, &values);
    }

    fn spawn_warning(&self, task_id: &str, message: &str, project_id: Option<&str>, kind: SpawnWarningKind) {
        let values = [json!(task_id), json!(message), json!(project_id), json!(kind)];
        self.push(ipc::TASK_SPAWN_WARNING, &values);
    }

    fn conversation_expired(&self, notice: &ConversationExpiredNotice) {
        self.push(ipc::TASK_CONVERSATION_EXPIRED, &[json!(notice)]);
    }

    fn close_browser_panes(
        &self,
        project_id: &str,
        owner_keys: &[String],
    ) -> std::result::Result<(), Failure> {
        let values = [json!(project_id), json!(owner_keys)];
        self.push(ipc::BROWSER_PANE_CLOSE_REQUEST, &values);
        Ok(())
    }
}
