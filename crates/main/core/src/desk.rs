//! What the core's one thread holds: the databases, the settings and the open project.
//!
//! Nothing here needs a lock of its own.

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::utility_process::restart_policy::UtilityCrashRun;
use kangentic_automations::unique_name;
use kangentic_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, BoardFileError, ConfigManager,
    LaunchEnvironment, PriorityLevelLookup, SettingsOutside, WriteFailureNotices, app_config,
    platform_name,
};
use kangentic_config::databases::{Databases, OpenError, ProjectAccess, SoftDatabase};
use kangentic_config::disk::{Disk, LocalDisk};
use kangentic_config::platform::StayAwake;
use kangentic_core_link::Failure;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    DevPortListeners, ProjectRepository, RepositoryError, WorkflowHomeLinks,
};
use kangentic_ipc_handlers::i18n::init_language;
use kangentic_ipc_handlers::register_all::message_failures::MessageFailures;
use kangentic_pty_lifecycle::main_thread::{MainThread, TokioTasks};
use kangentic_pty_lifecycle::readers::system_watches::SystemWatches;
use kangentic_remote_hosts::hosting::remote_hosting::system_host_name;
use kangentic_remote_hosts::ssh::ssh_setup::system_user_name;
use kangentic_run_guard::{RunGuard, RunRefused};
use kangentic_shared_types::{Project, ProjectCreateInput, SeenByCore};
use kangentic_startup::files::{JsonDisk, JsonFiles, LocalJsonDisk, LocalReads, OpenReads};
use kangentic_startup::quit::ShutdownFlag;
use kangentic_startup::start::BootSettle;
use kangentic_startup::updater::AutoUpdateSetting;
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedReceiver;

use super::db::database_reports::DatabaseReports;
use super::developer::Developer;
use super::outside::{DeskWatcher, FoldersOfReports, Log, LogUntilQuit, WatchedFiles};
use super::paths::plain;
use super::remote::hosts::HostsLater;
use super::reports;
use super::shared::{AppProjects, OpenNow};
use super::startup::app_program::facts;
use super::workflows::WorkflowsLater;
use kangentic_browser_window_panes::without_windows::panes_without_windows;
use kangentic_window::link::{News, WindowLink};
use kangentic_window::pushes::Pushes;

/// The folder and the name of the project the first start makes.
const TEST_PROJECT: (&str, &str) = ("test-project", "Test project");

/// Names both, for a script that opens a window. The windows of several tasks can be open at once, and the name of the
/// project tells them apart (`scripts/port-bench/test-project.mjs`).
const TEST_PROJECT_IS: &str = "KANGENTIC_TEST_PROJECT";

#[derive(Debug, thiserror::Error)]
pub enum DeskError {
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    #[error(transparent)]
    Refused(#[from] RunRefused),
    #[error(transparent)]
    Open(#[from] OpenError),
    #[error(transparent)]
    BoardFile(#[from] BoardFileError),
    #[error("cannot make the test project's folder: {0}")]
    Folder(#[from] io::Error),
    #[error("a stored value has another shape: {0}")]
    Shape(#[from] serde_json::Error),
    /// A `RefusalError` of the original's handlers, in its words.
    #[error("{0}")]
    Refusal(String),
    #[error("No project is currently open")]
    NoProject,
    /// The work panicked. The log has the message.
    #[error("the core could not finish this, and its log says why")]
    Broken,
    #[error("the core has stopped")]
    Stopped,
}

impl From<DeskError> for Failure {
    fn from(error: DeskError) -> Self {
        let name = match &error {
            DeskError::NoProject
            | DeskError::Refusal(_)
            | DeskError::BoardFile(BoardFileError::Unreadable(_))
            | DeskError::Repository(RepositoryError::Refused(_)) => "RefusalError",
            _ => "Error",
        };
        let mut failure = Self::new(name, error.to_string());
        if matches!(error, DeskError::Broken) {
            // The hook reported the panic.
            failure.seen = SeenByCore::Seen;
        }
        failure
    }
}

pub type Result<T> = std::result::Result<T, DeskError>;

/// The disk under the settings, the board's files and the databases' folders. A test puts a slow one there.
#[derive(Clone)]
pub struct Disks {
    pub files: Arc<dyn Disk>,
    pub json: Arc<dyn JsonDisk>,
}

impl Default for Disks {
    fn default() -> Self {
        Self {
            files: Arc::new(LocalDisk),
            json: Arc::new(LocalJsonDisk),
        }
    }
}

/// What the thread holds.
pub struct Desk {
    pub databases: Arc<Databases>,
    pub configs: ConfigManager,
    pub board_files: BoardConfigManager,
    pub pushes: Pushes,
    /// The way to the window's program, and what it says of its windows until somebody hears it.
    pub window: WindowLink,
    pub window_news: RefCell<Option<UnboundedReceiver<News>>>,
    /// The guarded write of the small files the app keeps.
    pub writer: Arc<JsonFiles>,
    /// Tells the user that a file was not written.
    pub write_failures: Arc<WriteFailureNotices>,
    /// The files that are read right now, which Windows lets nobody replace.
    pub open_reads: Arc<OpenReads>,
    /// `softly`, for what a page asks while it starts.
    pub soft: Arc<SoftDatabase>,
    pub database_reports: Arc<DatabaseReports>,
    pub dev_ports: Arc<DevPortListeners>,
    /// Which project is on another computer. The way to it is filled in once the agents are made.
    pub hosts: HostsLater,
    pub home_links: Arc<WorkflowHomeLinks>,
    /// The open project. Its record is read each time, because a rename changes it.
    pub open_now: OpenNow,
    /// Filled once the workflows are made.
    pub workflows: WorkflowsLater,
    /// The runtime of the link, which has threads of its own.
    pub runtime: Handle,
    /// This thread, for what watches files.
    pub main: MainThread,
    _watched_files: Rc<WatchedFiles>,
    /// The timers of this thread.
    pub timers: Rc<Timers>,
    /// When the start has calmed down.
    pub boot: Rc<BootSettle>,
    /// Tells the updater of a change of its setting.
    pub auto_update: Rc<AutoUpdateSetting>,
    /// Keeps the computer awake while agents run.
    pub stay_awake: Arc<StayAwake>,
    /// Set when the core begins to end.
    pub quitting: Arc<ShutdownFlag>,
    /// The crashes of all the processes that the core starts.
    pub crashes: Arc<UtilityCrashRun>,
    /// Reports what the messages of the pages fail with.
    pub message_reports: Rc<MessageFailures>,
    /// Empty in a build that is no developer's.
    pub developer: Developer,
}

/// Where the core and its workers keep the app's files. All of them ask here, so they agree.
pub fn app_paths(guard: &RunGuard) -> std::result::Result<AppPaths, RunRefused> {
    let data_dir = plain(guard.data_dir());
    let inside = |name: &str| data_dir.join(name).display().to_string();
    AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(data_dir.display().to_string()),
        // Only the folder of downloaded models hangs off these. It stays in the port's folder too.
        app_data: Some(inside("app-data")),
        home: inside("home"),
    })
}

impl Desk {
    /// Has to be called inside the `LocalSet` of the thread.
    #[cfg(test)]
    pub fn new(guard: &RunGuard, runtime: Handle, timers: Rc<Timers>) -> Result<Self> {
        Self::on_disks(guard, runtime, timers, Disks::default())
    }

    /// Has to be called inside the `LocalSet` of the thread.
    pub fn on_disks(
        guard: &RunGuard,
        runtime: Handle,
        timers: Rc<Timers>,
        disks: Disks,
    ) -> Result<Self> {
        let paths = app_paths(guard)?;
        let databases = Arc::new(Databases::new(
            paths.clone(),
            Arc::clone(&disks.files),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        ));
        let database_reports = DatabaseReports::listen(&databases);
        let pushes = Pushes::new(reports::page_of_others_gone);
        let (window, window_news) = WindowLink::new(panes_without_windows(guard));
        let notices = Arc::new(WriteFailureNotices::new(Arc::new(Log)));
        let telling = pushes.clone();
        notices.set_notifier(Arc::new(move |message| telling.write_failed(message)));
        let writer = Arc::new(JsonFiles::new(disks.json, Arc::clone(&notices)));
        let open_reads = Arc::new(OpenReads::new(Platform::current(), Arc::new(LocalReads)));
        let configs = ConfigManager::new(
            paths,
            SettingsOutside {
                disk: Arc::clone(&disks.files),
                writer: writer.clone(),
                open_reads: open_reads.clone(),
                notices: Arc::clone(&notices),
                now: Arc::new(std::time::Instant::now),
                timer: Arc::new(|_, _| {}),
                platform: platform_name(),
                runtime: runtime.clone(),
            },
        );
        // Before anything is answered, so that a window which opens right after the start is in this language too.
        init_language(&app_config(&configs.load()));
        let quitting = Arc::<ShutdownFlag>::default();
        let soft = SoftDatabase::new(Arc::new(Log), quitting.clone());
        // Until the program has a dialog for it (`database_dialog.rs`).
        let unread = Arc::clone(&database_reports);
        soft.set_failure_notifier(Arc::new(move |error, operation| {
            tracing::error!("[db] {operation}: {error}");
            unread.global_unread(error, operation);
        }));
        let tasks = Rc::new(TokioTasks);
        let main = MainThread {
            timers: Rc::clone(&timers),
            tasks: tasks.clone(),
            files: Arc::new(SystemFiles),
            watches: Rc::new(SystemWatches::new(tasks)),
        };
        let (watcher, watched_files) = DeskWatcher::new(main.clone());
        let (dev_ports, open_now) = (Arc::<DevPortListeners>::default(), OpenNow::default());
        let hosts = HostsLater::new(AppProjects {
            databases: Arc::clone(&databases),
            open: open_now.clone(),
            dev_ports: Arc::clone(&dev_ports),
        });
        let named = |names: &[&str]| names.iter().find_map(|name| std::env::var(name).ok());
        let board_files = BoardConfigManager::new(BoardConfigOutside {
            databases: Arc::clone(&databases),
            disk: disks.files,
            log: Arc::new(Log),
            reports: Arc::new(Log),
            hosts: Arc::new(hosts.clone()),
            watcher: Arc::new(watcher),
            priority_levels: Some(priority_levels(Arc::clone(&databases), configs.clone())),
            unique_name: Arc::new(|base: &str, taken: &[String]| {
                let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
                unique_name(base, &taken, now_ms)
            }),
            host_name: system_host_name().unwrap_or_default(),
            user_name: system_user_name()()
                .ok()
                .or_else(|| named(&["USERNAME", "USER"]))
                .unwrap_or_else(|| "unknown".to_owned()),
            is_ephemeral: facts().is_preview(),
            runtime: runtime.clone(),
        });
        Ok(Self {
            databases,
            configs,
            board_files,
            pushes,
            window,
            window_news: RefCell::new(Some(window_news)),
            writer,
            write_failures: notices,
            open_reads,
            soft: Arc::new(soft),
            database_reports,
            dev_ports,
            hosts,
            home_links: Arc::default(),
            open_now,
            workflows: WorkflowsLater::default(),
            runtime,
            main,
            _watched_files: watched_files,
            boot: BootSettle::new(Rc::clone(&timers)),
            timers,
            auto_update: Rc::default(),
            stay_awake: Arc::default(),
            message_reports: Rc::new(MessageFailures::new(Arc::new(LogUntilQuit(Arc::clone(
                &quitting,
            ))))),
            quitting,
            crashes: Arc::default(),
            developer: Developer::default(),
        })
    }

    pub fn last_project(&self) -> Result<Option<Project>> {
        self.projects(|projects| projects.get_last_opened())
    }

    /// The project that was open last. The test project is made when there is none at all. The original's own tests get
    /// none, because they start with an app that has no project and open theirs.
    pub fn first_project(&self) -> Result<Option<Project>> {
        let last = self.last_project()?;
        if last.is_some() || std::env::var("NODE_ENV").is_ok_and(|mode| mode == "test") {
            return Ok(last);
        }
        let named = std::env::var(TEST_PROJECT_IS).ok();
        let input = test_project(self.databases.paths(), named.as_deref())?;
        self.projects(|projects| projects.create(&input)).map(Some)
    }

    pub fn projects<T>(
        &self,
        work: impl FnOnce(&ProjectRepository<'_>) -> std::result::Result<T, RepositoryError>,
    ) -> Result<T> {
        let global = self.databases.global()?;
        let projects = ProjectRepository::new(
            &*global,
            &SystemStamps,
            &self.dev_ports,
            &FoldersOfReports,
            &Log,
        );
        Ok(work(&projects)?)
    }

    /// Writes what is not written yet, and closes every database.
    pub fn close(&self) {
        self.board_files.detach();
        self.configs.flush_unwritten_project_overrides();
        self.databases.close_all();
    }
}

/// The names of a project's priorities, lowest first, as its own settings have them.
///
/// The board's files ask for them inside their turn, on this thread or on one of the runtime. That turn already
/// holds the lock of [`Databases`], so the lookup never waits for a thread that waits for it.
pub fn priority_levels(databases: Arc<Databases>, configs: ConfigManager) -> PriorityLevelLookup {
    Arc::new(move |project_id| {
        let global = databases.global()?;
        let dev_ports = DevPortListeners::default();
        let projects =
            ProjectRepository::new(&*global, &SystemStamps, &dev_ports, &FoldersOfReports, &Log);
        let Some(project) = projects.get_by_id(project_id)? else {
            return Ok(None);
        };
        let settings = app_config(&configs.effective_config(Some(Path::new(&project.path))));
        let labels = settings
            .backlog
            .priorities
            .into_iter()
            .map(|level| level.label);
        Ok(Some(labels.collect()))
    })
}

fn now_ms() -> f64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0.0, |since| (since.as_secs_f64() * 1000.0).floor())
}

fn test_project(paths: &AppPaths, named: Option<&str>) -> Result<ProjectCreateInput> {
    let named = named.filter(|name| !name.is_empty());
    let (folder, name) = named.map_or(TEST_PROJECT, |name| (name, name));
    // Asked before the folder is made, and links in it are gone from the answer. A name that leads elsewhere is refused.
    let folder = paths.check_project(&paths.guard().test_projects_dir().join(folder))?;
    std::fs::create_dir_all(&folder)?;
    Ok(ProjectCreateInput {
        name: name.to_owned(),
        path: folder.display().to_string(),
        remote: None,
        github_url: None,
        default_agent: None,
        default_model: None,
        default_effort: None,
    })
}

#[cfg(test)]
mod tests {
    use kangentic_error_reporting::refusal::RefusalError;

    use super::*;
    use crate::artifacts::design_app::gone::gone;

    /// A refusal is told to the user, and any other failure is reported too, but for a panic, which was already.
    #[test]
    fn a_page_can_tell_a_refusal_from_a_failure_and_knows_what_was_reported() {
        let text = || "It is taken".to_owned();
        let unreadable = BoardFileError::Unreadable(RefusalError::new(text()));
        for (failed, name) in [
            (DeskError::Refusal(text()), "RefusalError"),
            (unreadable.into(), "RefusalError"),
            (RepositoryError::Refused(text()).into(), "RefusalError"),
            (RepositoryError::Failed(text()).into(), "Error"),
        ] {
            assert_eq!(Failure::from(failed), Failure::new(name, text()));
        }
        let none = Failure::new("RefusalError", "No project is currently open");
        assert_eq!(Failure::from(DeskError::NoProject), none);
        let broken = Failure::from(DeskError::Broken);
        assert_eq!(
            (broken.name.as_str(), broken.seen),
            ("Error", SeenByCore::Seen)
        );
    }

    // runs-here: no thread runs, and the files are in a temp folder
    #[tokio::test]
    async fn the_board_gets_the_names_that_a_project_gave_its_priorities() {
        let app = gone().await;
        let own = serde_json::json!({ "backlog": { "priorities": [
            { "label": "Later", "color": "#111111" }, { "label": "Now", "color": "#222222" },
        ] } });
        let (configs, path) = (app.desk.configs.clone(), Path::new(&app.project.path));
        configs.save_project_overrides(path, serde_json::from_value(own).unwrap());
        let levels = priority_levels(Arc::clone(&app.desk.databases), configs);
        let named = ["Later", "Now"].map(str::to_owned).to_vec();
        assert_eq!(levels(&app.project.id).unwrap(), Some(named));
        assert_eq!(levels("no such project").unwrap(), None);
    }

    /// The last way to a free name for a column, when 999 have the same one.
    #[test]
    fn the_time_in_a_name_is_in_whole_milliseconds() {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs_f64() * 1000.0;
        assert!(now_ms().fract() == 0.0 && (now_ms() - now).abs() < 60_000.0);
    }

    // runs-here: it makes folders in a temporary one.
    #[test]
    fn a_script_names_the_test_project() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let paths = app_paths(&guard).unwrap();
        for (named, name, inside) in [
            (None, "Test project", "test-project"),
            (Some(""), "Test project", "test-project"),
            (Some("drive-145"), "drive-145", "drive-145"),
        ] {
            let made = test_project(&paths, named).unwrap();
            assert_eq!(made.name, name);
            let path = Path::new(&made.path);
            assert!(path.is_dir() && path.ends_with(inside), "{}", made.path);
        }
        let elsewhere = test_project(&paths, Some("../elsewhere"));
        assert!(matches!(elsewhere, Err(DeskError::Refused(_))));
        assert!(!guard.data_dir().join("elsewhere").exists());
    }
}
