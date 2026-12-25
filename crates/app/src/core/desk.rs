//! What the core's one thread holds: the databases, the settings and the open project.
//!
//! Nothing here needs a lock. The board's files are watched by other threads. They take turns with this one inside
//! [`Databases`].

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_app_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, BoardFileError, ConfigManager, LaunchEnvironment,
    PriorityLevelLookup, SettingsOutside, WriteFailureNotices, app_config, platform_name,
};
use kangentic_app_config::databases::{
    DatabaseConnection, Databases, OpenError, ProjectAccess, SoftDatabase,
};
use kangentic_app_config::disk::LocalDisk;
use kangentic_app_core::files::{JsonFiles, LocalJsonDisk, LocalReads, OpenReads};
use kangentic_app_services::app::OpenProject;
use kangentic_automations::unique_name;
use kangentic_core_link::Failure;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    DevPortListeners, ProjectRepository, RepositoryError, SwimlaneRepository, TaskRepository,
    WorkflowHomeLinks,
};
use kangentic_remote_hosts::remote_hosting::system_host_name;
use kangentic_run_guard::{RunGuard, RunRefused};
use kangentic_shared_types::{Project, ProjectCreateInput};
use tokio::runtime::Handle;

use super::outside::{Log, LookingWatcher, NoHosts, NoReports, NotQuitting};
use super::pushes::Pushes;
use super::shared::OpenNow;
use crate::messages::not_yet;

/// The folder and the name of the project the first start makes.
const TEST_PROJECT: (&str, &str) = ("test-project", "Test project");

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
    /// Something in the message needs a part of the app that has not landed.
    #[error("this part of the app is not available yet")]
    NotYet,
    /// The work panicked. The log has the message.
    #[error("the core could not finish this, and its log says why")]
    Broken,
    #[error("the core has stopped")]
    Stopped,
}

impl DeskError {
    pub fn refusal(text: impl Into<String>) -> Self {
        Self::Refusal(text.into())
    }
}

impl From<DeskError> for Failure {
    fn from(error: DeskError) -> Self {
        let name = match &error {
            DeskError::NotYet => return not_yet(),
            DeskError::NoProject
            | DeskError::Refusal(_)
            | DeskError::BoardFile(BoardFileError::Unreadable(_))
            | DeskError::Repository(RepositoryError::Refused(_)) => "RefusalError",
            _ => "Error",
        };
        Self::new(name, error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, DeskError>;

/// The database of a project.
pub struct OpenedProject {
    database: DatabaseConnection,
}

impl OpenedProject {
    pub fn database(&self) -> &DatabaseConnection {
        &self.database
    }

    pub fn tasks(&self) -> TaskRepository<'_> {
        TaskRepository::new(&self.database, &SystemStamps)
    }

    pub fn columns(&self) -> SwimlaneRepository<'_> {
        SwimlaneRepository::new(&self.database, &SystemStamps)
    }
}

/// What the thread holds.
pub struct Desk {
    pub databases: Arc<Databases>,
    pub configs: ConfigManager,
    pub board_files: BoardConfigManager,
    pub pushes: Pushes,
    /// The guarded write of the small files the app keeps.
    pub writer: Arc<JsonFiles>,
    /// The files that are read right now, which Windows lets nobody replace.
    pub open_reads: Arc<OpenReads>,
    /// `softly`, for what a page asks while it starts.
    pub soft: Arc<SoftDatabase>,
    pub dev_ports: Arc<DevPortListeners>,
    pub home_links: Arc<WorkflowHomeLinks>,
    /// The open project. Its record is read each time, because a rename changes it.
    pub open_now: OpenNow,
    /// The runtime of the link, which has threads of its own.
    pub runtime: Handle,
    /// The timers of this thread.
    pub timers: Rc<Timers>,
}

impl Desk {
    pub fn new(guard: &RunGuard, runtime: Handle, timers: Rc<Timers>) -> Result<Self> {
        let data_dir = plain(guard.data_dir());
        let inside = |name: &str| data_dir.join(name).display().to_string();
        let paths = AppPaths::new(&LaunchEnvironment {
            arguments: Vec::new(),
            data_dir: Some(data_dir.display().to_string()),
            // Only the folder of downloaded models hangs off these. It stays in the port's folder too.
            app_data: Some(inside("app-data")),
            home: inside("home"),
        })?;
        let databases = Arc::new(Databases::new(
            paths.clone(),
            Arc::new(LocalDisk),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        ));
        let pushes = Pushes::default();
        let notices = Arc::new(WriteFailureNotices::new(Arc::new(Log)));
        let telling = pushes.clone();
        notices.set_notifier(Arc::new(move |message| telling.write_failed(message)));
        let writer = Arc::new(JsonFiles::new(Arc::new(LocalJsonDisk), Arc::clone(&notices)));
        let open_reads = Arc::new(OpenReads::new(Platform::current(), Arc::new(LocalReads)));
        let configs = ConfigManager::new(
            paths,
            SettingsOutside {
                disk: Arc::new(LocalDisk),
                writer: writer.clone(),
                open_reads: open_reads.clone(),
                notices,
                now: Arc::new(std::time::Instant::now),
                timer: Arc::new(|_, _| {}),
                platform: platform_name(),
                runtime: runtime.clone(),
            },
        );
        let soft = SoftDatabase::new(Arc::new(Log), Arc::new(NotQuitting));
        // The dialog of a database that cannot be read is not ported yet.
        soft.set_failure_notifier(Arc::new(|error, operation| {
            eprintln!("[db] {operation}: {error}");
        }));
        let named = |names: &[&str]| names.iter().find_map(|name| std::env::var(name).ok());
        let board_files = BoardConfigManager::new(BoardConfigOutside {
            databases: Arc::clone(&databases),
            disk: Arc::new(LocalDisk),
            log: Arc::new(Log),
            reports: Arc::new(Log),
            hosts: Arc::new(NoHosts),
            watcher: Arc::new(LookingWatcher {
                runtime: runtime.clone(),
            }),
            priority_levels: Some(priority_levels(Arc::clone(&databases), configs.clone())),
            unique_name: Arc::new(|base: &str, taken: &[String]| {
                let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
                unique_name(base, &taken, now_ms)
            }),
            host_name: system_host_name().unwrap_or_default(),
            user_name: named(&["USERNAME", "USER"]).unwrap_or_else(|| "unknown".to_owned()),
            is_ephemeral: false,
            runtime: runtime.clone(),
        });
        Ok(Self {
            databases,
            configs,
            board_files,
            pushes,
            writer,
            open_reads,
            soft: Arc::new(soft),
            dev_ports: Arc::default(),
            home_links: Arc::default(),
            open_now: OpenNow::default(),
            runtime,
            timers,
        })
    }

    /// The project that was open last. The test project is made when there is none at all.
    pub fn first_project(&self) -> Result<Project> {
        let last = self.projects(|projects| projects.get_last_opened())?;
        match last {
            Some(project) => Ok(project),
            None => {
                let input = test_project(self.databases.paths())?;
                self.projects(|projects| projects.create(&input))
            }
        }
    }

    pub fn projects<T>(
        &self,
        work: impl FnOnce(&ProjectRepository<'_>) -> std::result::Result<T, RepositoryError>,
    ) -> Result<T> {
        let global = self.databases.global()?;
        let projects = ProjectRepository::new(&*global, &SystemStamps, &self.dev_ports, &NoReports, &Log);
        Ok(work(&projects)?)
    }

    /// The record of the open project.
    pub fn current(&self) -> Result<Option<Project>> {
        match self.open_now.id() {
            Some(id) => self.projects(|projects| projects.get_by_id(&id)),
            None => Ok(None),
        }
    }

    /// `projectId ?? context.currentProjectId`, with its record.
    ///
    /// The original makes a new database for an id that no project has. The port refuses it, because only a
    /// project's folder can be checked by the guard.
    pub fn about(&self, asked: Option<&str>) -> Result<Project> {
        let found = match asked {
            Some(id) => self.projects(|projects| projects.get_by_id(id))?,
            None => self.current()?,
        };
        found.ok_or(DeskError::NoProject)
    }

    /// `getProjectRepos`.
    pub fn project(&self, asked: Option<&str>) -> Result<OpenedProject> {
        let about = self.about(asked)?;
        self.databases.paths().check_project(Path::new(&about.path))?;
        let database = self.databases.project(&about.id)?;
        Ok(OpenedProject { database })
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
        let projects = ProjectRepository::new(&*global, &SystemStamps, &dev_ports, &NoReports, &Log);
        let Some(project) = projects.get_by_id(project_id)? else {
            return Ok(None);
        };
        let settings = app_config(&configs.effective_config(Some(Path::new(&project.path))));
        let labels = settings.backlog.priorities.into_iter().map(|level| level.label);
        Ok(Some(labels.collect()))
    })
}

fn now_ms() -> f64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0.0, |since| (since.as_secs_f64() * 1000.0).floor())
}

fn test_project(paths: &AppPaths) -> Result<ProjectCreateInput> {
    let (folder, name) = TEST_PROJECT;
    // Asked before the folder is made, and links in it are gone from the answer.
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

/// A path as the original writes it. Windows puts `\\?\` before one whose links it followed.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}
