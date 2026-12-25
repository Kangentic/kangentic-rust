//! The one thread that reads and writes the databases and the settings, as the original's main process does.
//!
//! What it is asked is done one after the other, so nothing here needs a lock. The board's files are watched by
//! other threads. They take turns with this one inside [`Databases`].

use std::cell::RefCell;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;

use kangentic_app_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, BoardFileError, ConfigManager, LaunchEnvironment,
    PriorityLevelLookup, SettingsOutside, WriteFailureNotices, app_config, log_has_details_reason,
    platform_name, team_not_applied_warning,
};
use kangentic_app_config::databases::{
    DatabaseConnection, Databases, OpenError, ProjectAccess, SoftDatabase, SoftlyOptions,
};
use kangentic_app_config::disk::LocalDisk;
use kangentic_automations::unique_name;
use kangentic_core_link::Failure;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    AttachmentRepository, AutomationRepository, AutomationRunRepository, DevPortListeners, DevPortRepository,
    LocalAttachmentFiles, ProjectGroupRepository, ProjectRepository, RepositoryError, SwimlaneRepository,
    TaskRepository, WorkflowHomeLinks,
};
use kangentic_run_guard::{RunGuard, RunRefused};
use kangentic_shared_types::{Project, ProjectCreateInput, ipc};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use super::outside::{GuardedWrite, Log, LookingWatcher, NoHosts, NoOpenReads, NoReports, NotQuitting};
use super::pushes::Pushes;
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

/// A project, and its database.
pub struct OpenedProject {
    pub about: Project,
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

    pub fn automations(&self) -> AutomationRepository<'_> {
        AutomationRepository::new(&self.database, &SystemStamps, &Log)
    }

    pub fn automation_runs(&self) -> AutomationRunRepository<'_> {
        AutomationRunRepository::new(&self.database, &SystemStamps)
    }

    pub fn attachments(&self) -> AttachmentRepository<'_> {
        AttachmentRepository::new(&self.database, &SystemStamps, &LocalAttachmentFiles)
    }

    pub fn path(&self) -> &Path {
        Path::new(&self.about.path)
    }
}

type Later = Box<dyn FnOnce(&Desk) + Send>;

/// What the thread holds.
pub struct Desk {
    databases: Arc<Databases>,
    pub configs: ConfigManager,
    pub board_files: BoardConfigManager,
    pub pushes: Pushes,
    soft: SoftDatabase,
    dev_ports: DevPortListeners,
    home_links: WorkflowHomeLinks,
    /// The id of the open project. Its record is read each time, because a rename changes it.
    current: RefCell<Option<String>>,
    /// Work for after the answer that is being made: the original's `setImmediate`.
    later: RefCell<Vec<Later>>,
    pub runtime: Handle,
}

impl Desk {
    fn new(guard: &RunGuard, runtime: Handle) -> Result<Self> {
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
        let configs = ConfigManager::new(
            paths,
            SettingsOutside {
                disk: Arc::new(LocalDisk),
                writer: Arc::new(GuardedWrite {
                    notices: Arc::clone(&notices),
                }),
                open_reads: Arc::new(NoOpenReads),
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
            host_name: named(&["COMPUTERNAME", "HOSTNAME"]).unwrap_or_default(),
            user_name: named(&["USERNAME", "USER"]).unwrap_or_else(|| "unknown".to_owned()),
            is_ephemeral: false,
            runtime: runtime.clone(),
        });
        Ok(Self {
            databases,
            configs,
            board_files,
            pushes,
            soft,
            dev_ports: DevPortListeners::default(),
            home_links: WorkflowHomeLinks::default(),
            current: RefCell::default(),
            later: RefCell::default(),
            runtime,
        })
    }

    /// Opens the project that was open last, and makes the test project when there is none at all.
    fn open_last(&self) -> Result<()> {
        let last = self.projects(|projects| projects.get_last_opened())?;
        let about = match last {
            Some(project) => project,
            None => {
                let input = test_project(self.databases.paths())?;
                self.projects(|projects| projects.create(&input))?
            }
        };
        self.open(&about.id)
    }

    pub fn projects<T>(
        &self,
        work: impl FnOnce(&ProjectRepository<'_>) -> std::result::Result<T, RepositoryError>,
    ) -> Result<T> {
        let global = self.databases.global()?;
        let projects = ProjectRepository::new(&*global, &SystemStamps, &self.dev_ports, &NoReports, &Log);
        Ok(work(&projects)?)
    }

    pub fn project_groups<T>(
        &self,
        work: impl FnOnce(&ProjectGroupRepository<'_>) -> std::result::Result<T, RepositoryError>,
    ) -> Result<T> {
        let global = self.databases.global()?;
        Ok(work(&ProjectGroupRepository::new(&*global, &SystemStamps))?)
    }

    /// `softly`: `fallback` in place of a failure. With `notify` the user has to know of it.
    pub fn softly<T>(&self, operation: &str, fallback: T, answer: Result<T>, notify: bool) -> T {
        let options = SoftlyOptions {
            notify,
            ..SoftlyOptions::default()
        };
        self.soft.softly(operation, fallback, || answer, options)
    }

    pub fn is_current(&self, id: &str) -> bool {
        self.current.borrow().as_deref() == Some(id)
    }

    /// The record of the open project.
    pub fn current(&self) -> Result<Option<Project>> {
        let id = self.current.borrow().clone();
        match id {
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
        Ok(OpenedProject { about, database })
    }

    /// Deletes the row of a task and what hangs on it.
    pub fn delete_task(&self, project: &OpenedProject, id: &str) -> Result<()> {
        let global = self.databases.global_when_needed();
        let dev_ports = DevPortRepository::new(&global, &SystemStamps, &self.dev_ports, &Log);
        Ok(project.tasks().delete(id, dev_ports, &self.home_links)?)
    }

    /// `PROJECT_OPEN`, without what starts agents, fetches or reads pull requests.
    pub fn open(&self, id: &str) -> Result<()> {
        let project = self
            .projects(|projects| projects.get_by_id(id))?
            .ok_or_else(|| DeskError::Refusal(format!("{}{id}", ipc::PROJECT_NOT_FOUND_PREFIX)))?;
        let folder = Path::new(&project.path);
        self.databases.paths().check_project(folder)?;
        if !folder.exists() {
            let refusal = format!("{}{}", ipc::PROJECT_PATH_MISSING_PREFIX, project.path);
            return Err(DeskError::Refusal(refusal));
        }
        // Before anything else changes, so a database that does not open leaves the project that is open.
        self.databases.project(id)?;
        self.projects(|projects| projects.update_last_opened(id))?;
        *self.current.borrow_mut() = Some(project.id.clone());
        self.board_files
            .attach(&project.id, folder, Arc::new(self.pushes.clone()));
        self.after_the_answer(move |desk| desk.reconcile_board_files(&project.id));
        Ok(())
    }

    /// `deferBoardConfigReconcile`: the board takes over its files, and is written to them.
    fn reconcile_board_files(&self, project_id: &str) {
        if !self.is_current(project_id) {
            return;
        }
        let files = &self.board_files;
        let mut warnings = Vec::new();
        // No project is on a host, so there is nothing to wait for first.
        if let Some(reason) = files.team_reconcile_blocked_reason() {
            warnings.push(team_not_applied_warning(&reason.show()).show());
        } else {
            if files.exists() {
                match files.apply_config_on_open() {
                    Ok(told) => warnings = told,
                    Err(error) => {
                        eprintln!("[PROJECT_OPEN] Deferred board config work failed: {error}");
                        warnings.push(team_not_applied_warning(&log_has_details_reason().show()).show());
                        files.send_open_warnings(project_id, warnings);
                        return;
                    }
                }
            }
            files.export_from_database();
        }
        files.send_open_warnings(project_id, warnings);
    }

    pub fn after_the_answer(&self, work: impl FnOnce(&Self) + Send + 'static) {
        self.later.borrow_mut().push(Box::new(work));
    }

    fn do_what_waits(&self) {
        loop {
            let waiting = std::mem::take(&mut *self.later.borrow_mut());
            if waiting.is_empty() {
                return;
            }
            for work in waiting {
                // The panic has written its message to the log. The desk goes on, as the original does after
                // an error that nobody caught.
                let _ = catch_unwind(AssertUnwindSafe(|| work(self)));
            }
        }
    }

    /// Writes what is not written yet, and closes every database.
    fn close(&self) {
        self.board_files.detach();
        self.configs.flush_unwritten_project_overrides();
        self.databases.close_all();
    }
}

/// The names of a project's priorities, lowest first, as its own settings have them.
///
/// The board's files ask for them inside their turn, on this thread or on one of the runtime. That turn already
/// holds the lock of [`Databases`], so the lookup never waits for a thread that waits for it.
fn priority_levels(databases: Arc<Databases>, configs: ConfigManager) -> PriorityLevelLookup {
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

enum Job {
    Work(Later),
    /// Closes the databases, says so and ends the thread.
    End(oneshot::Sender<()>),
}

/// The way to the thread. It ends with its last owner.
#[derive(Clone)]
pub struct DeskThread {
    jobs: mpsc::Sender<Job>,
    pub pushes: Pushes,
}

impl DeskThread {
    /// Opens the databases before it returns. When that fails, [`Pushes`] says why to every window.
    pub fn start(guard: &RunGuard, runtime: Handle) -> io::Result<Self> {
        let desk = Desk::new(guard, runtime).map_err(io::Error::other)?;
        if let Err(error) = desk.open_last() {
            desk.pushes.no_project(error.to_string());
        }
        let pushes = desk.pushes.clone();
        let (jobs, waiting) = mpsc::channel::<Job>();
        thread::Builder::new().name("desk".to_owned()).spawn(move || {
            desk.do_what_waits();
            for job in waiting {
                match job {
                    Job::Work(work) => {
                        work(&desk);
                        desk.do_what_waits();
                    }
                    Job::End(closed) => {
                        desk.close();
                        drop(desk);
                        // Fails only when nobody waits for it any more.
                        let _ = closed.send(());
                        return;
                    }
                }
            }
            desk.close();
        })?;
        Ok(Self { jobs, pushes })
    }

    /// The work is in the queue when this returns, so two calls are done in their order.
    pub fn ask<T, W>(
        &self,
        work: W,
    ) -> impl Future<Output = std::result::Result<T, Failure>> + Send + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Desk) -> Result<T> + Send + 'static,
    {
        let (answer, answered) = oneshot::channel();
        let queued = self.jobs.send(Job::Work(Box::new(move |desk| {
            // One request that panics is one failed request, as an error in a handler of the original is.
            let done = catch_unwind(AssertUnwindSafe(|| work(desk)));
            // Fails only when nobody waits for the answer any more.
            let _ = answer.send(done.unwrap_or(Err(DeskError::Broken)));
        })));
        async move {
            queued.map_err(|_| DeskError::Stopped)?;
            Ok(answered.await.map_err(|_| DeskError::Stopped)??)
        }
    }

    /// Returns once everything that was asked before is done and the databases are closed. What is asked after
    /// this is refused.
    pub async fn finish(&self) {
        let (closed, is_closed) = oneshot::channel();
        if self.jobs.send(Job::End(closed)).is_ok() {
            let _ = is_closed.await;
        }
    }
}
