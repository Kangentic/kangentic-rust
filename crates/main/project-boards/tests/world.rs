//! Two projects with real databases and real files in a folder of the test's own, and stand-ins for the rest of the app.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_app_traits::{PartError, Projects};
use kangentic_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, BoardWindow, FileWatching, HostTeamFile,
    HostTeamFiles, HostTeamRead, HostTeamWrite, LaunchEnvironment, board_fingerprint,
};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::{Disk, DiskError, FileStamp, LocalDisk, Syscall};
use kangentic_config::outside::{ErrorReports, HandledReport, Later, ReportLevel, ReportTags};
use kangentic_database::Stamps;
use kangentic_db_repositories::{FailureLog, SoftAccess, TaskRepository};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_project_boards::{
    BoardAnnouncer, BoardTasks, OnlyIf, ProjectBoardParts, ProjectBoardService, UnfinishedWorkflow,
};
use kangentic_shared_types::{Project, Task};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;

pub const PROJECTS: [&str; 2] = ["one", "two"];
pub const TEAM: &str = "kangentic.json";
pub const LOCAL: &str = "kangentic.local.json";

/// The recording's clock, which stands still, and its ids, which count up from 1.
#[derive(Default)]
pub struct CountedStamps {
    count: AtomicU32,
    /// The next id panics, as a defect would.
    pub breaks: AtomicBool,
}

impl Stamps for CountedStamps {
    fn now(&self) -> String {
        "2026-12-23T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        assert!(!self.breaks.swap(false, Ordering::Relaxed), "a defect");
        let number = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        format!("00000000-0000-4000-8000-{number:012}")
    }
}

/// The real disk, which can be full for one file.
#[derive(Default)]
pub struct FullDisk(pub Mutex<Option<&'static str>>, pub AtomicBool);

impl FullDisk {
    /// The next write of this file fails, and the ones after it do not.
    pub fn fails_once(&self, name: &'static str) {
        *self.0.lock().unwrap() = Some(name);
        self.1.store(true, Ordering::Relaxed);
    }
}

impl Disk for FullDisk {
    fn exists(&self, path: &Path) -> bool {
        LocalDisk.exists(path)
    }
    fn is_link(&self, path: &Path) -> bool {
        LocalDisk.is_link(path)
    }
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        LocalDisk.create_folder(path)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        LocalDisk.read(path)
    }
    fn write(&self, path: &Path, content: &[u8]) -> Result<(), DiskError> {
        let name = path.file_name().unwrap().to_string_lossy();
        let mut full = self.0.lock().unwrap();
        if full.is_some_and(|full| name.starts_with(full)) {
            if self.1.load(Ordering::Relaxed) {
                *full = None;
            }
            return Err(DiskError {
                syscall: Syscall::Write,
                path: path.to_path_buf(),
                target: None,
                source: io::ErrorKind::StorageFull.into(),
            });
        }
        LocalDisk.write(path, content)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        LocalDisk.rename(from, to)
    }
    fn stamp(&self, path: &Path) -> io::Result<FileStamp> {
        LocalDisk.stamp(path)
    }
}

/// The host that has a project's file, when `project` names one.
#[derive(Default)]
pub struct HostState {
    pub project: Option<PathBuf>,
    pub text: Option<String>,
    pub reads_fail: bool,
    pub writes_fail: bool,
    /// How many writes did not get there.
    pub failed_writes: usize,
}

#[derive(Clone, Default)]
pub struct Host(pub Arc<Mutex<HostState>>);

impl HostTeamFiles for Host {
    fn place_of(&self, project: &Path) -> Result<Option<HostTeamFile>, Box<CaughtError>> {
        let is_there = self.0.lock().unwrap().project.as_deref() == Some(project);
        Ok(is_there.then(|| HostTeamFile {
            host_id: "host".to_owned(),
            file: "/home/dev/one/kangentic.json".to_owned(),
        }))
    }

    fn read(&self, _: &HostTeamFile) -> Later<HostTeamRead> {
        let state = self.0.lock().unwrap();
        let answer = match &state.text {
            _ if state.reads_fail => HostTeamRead::Unreachable(None),
            Some(text) => HostTeamRead::Present(text.clone()),
            None => HostTeamRead::Missing,
        };
        Box::pin(async { answer })
    }

    fn write(
        &self,
        _: &HostTeamFile,
        content: String,
        expected: Option<String>,
    ) -> Later<HostTeamWrite> {
        let mut state = self.0.lock().unwrap();
        let answer = if state.writes_fail {
            state.failed_writes += 1;
            HostTeamWrite::Failed(None)
        } else if state.text == expected {
            state.text = Some(content);
            HostTeamWrite::Written
        } else {
            HostTeamWrite::Conflict
        };
        Box::pin(async { answer })
    }
}

/// The rest of the app, which watches nothing and hears nothing.
struct Nobody;

impl ErrorReports for Nobody {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}
    fn send(&self, _: HandledReport) {}
}

impl FailureLog for Nobody {
    fn report(&self, _: &(dyn Error + 'static), _: &'static str) {}
    fn degraded(&self, _: &(dyn Error + 'static), _: SoftAccess) {}
}

impl FileWatching for Nobody {
    fn watch(&self, _: &Path, _: Duration, _: Box<dyn Fn() + Send + Sync>) -> Box<dyn Send + Sync> {
        Box::new(())
    }
}

impl BoardWindow for Nobody {
    fn config_changed(&self, _: &str) {}
    fn local_config_applied(&self, _: &str) {}
    fn config_warnings(&self, _: &str, _: &[String]) {}
}

/// The list of projects, which can fail to be read.
struct ProjectList {
    folder: PathBuf,
    fails: Arc<AtomicBool>,
}

impl Projects for ProjectList {
    fn get(&self, project_id: &str) -> Result<Option<Project>, PartError> {
        if self.fails.load(Ordering::Relaxed) {
            return Err(PartError::Refused("no list of projects".to_owned()));
        }
        Ok(PROJECTS.contains(&project_id).then(|| Project {
            id: project_id.to_owned(),
            name: format!("Project {project_id}"),
            path: self.folder.join(project_id).to_string_lossy().into_owned(),
            github_url: None,
            default_agent: "claude".to_owned(),
            default_model: None,
            default_effort: None,
            group_id: None,
            position: 0.into(),
            remote: None,
            last_opened: String::new(),
            created_at: String::new(),
        }))
    }

    fn has_any(&self) -> Result<bool, PartError> {
        Ok(true)
    }

    fn current(&self) -> Option<String> {
        None
    }
}

/// What the app was told: the project, what changed and the ids. The main window then reads the project again.
#[derive(Clone, Default)]
pub struct Told(Rc<RefCell<Vec<Value>>>);

impl Told {
    pub fn take(&self) -> Vec<Value> {
        self.0.take()
    }

    fn note(&self, project_id: &str, change: &str, ids: &[String]) {
        self.0.borrow_mut().push(json!([project_id, change, ids]));
    }
}

impl BoardAnnouncer for Told {
    fn boards_changed(&self, project_id: &str, column_ids: Vec<String>) {
        self.note(project_id, "swimlane-updated", &column_ids);
    }
}

/// What happens in the moment when a task is deleted.
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct During {
    sql: Option<String>,
    agents: Option<HashSet<String>>,
    fails: Option<String>,
}

/// What the rest of the app knows of the tasks, as `fixtures/newer/record.ts` says it.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TaskFacts {
    agents: HashSet<String>,
    /// Id, title and state by the id of a task, or nothing when it cannot be read.
    workflows: HashMap<String, Option<[String; 3]>>,
    /// Titles by `project/board`.
    plans: HashMap<String, Vec<String>>,
    during: HashMap<String, During>,
}

#[derive(Clone)]
struct FakeTasks {
    facts: Rc<RefCell<TaskFacts>>,
    databases: Arc<Databases>,
    told: Told,
}

impl BoardTasks for FakeTasks {
    fn has_agent(&self, task_id: &str) -> bool {
        self.facts.borrow().agents.contains(task_id)
    }

    fn unfinished_workflow(
        &self,
        task: &Task,
        _: &str,
    ) -> Result<Option<UnfinishedWorkflow>, PartError> {
        Ok(match self.facts.borrow().workflows.get(&task.id) {
            Some(None) => {
                let message = "The workflow cannot be read.".to_owned();
                return Err(PartError::Refused(message));
            }
            Some(Some([id, title, state])) if state != "done" => Some(UnfinishedWorkflow {
                id: id.clone(),
                title: title.clone(),
            }),
            _ => None,
        })
    }

    fn plans_on_board(&self, project_id: &str, board_id: &str) -> Result<Vec<String>, PartError> {
        let place = format!("{project_id}/{board_id}");
        let plans = self.facts.borrow().plans.get(&place).cloned();
        Ok(plans.unwrap_or_default())
    }

    fn delete<'a>(
        &'a self,
        project: &'a Project,
        task_id: &'a str,
        only_if: OnlyIf<'a>,
    ) -> LocalBoxFuture<'a, Result<bool, PartError>> {
        Box::pin(async move {
            let during = self.facts.borrow().during.get(task_id).cloned();
            let during = during.unwrap_or_default();
            let deleted = {
                let connection = self.databases.project(&project.id).unwrap();
                connection
                    .execute_batch(&during.sql.unwrap_or_default())
                    .unwrap();
                if let Some(agents) = during.agents {
                    self.facts.borrow_mut().agents = agents;
                }
                let tasks = TaskRepository::new(&connection, self.databases.stamps());
                let task = tasks.get_by_id(task_id).unwrap();
                if task.is_some_and(|task| !only_if(&task)) {
                    Ok(false)
                } else if let Some(reason) = during.fails {
                    Err(PartError::Refused(reason))
                } else {
                    let sql = "DELETE FROM tasks WHERE id = ?";
                    connection.execute(sql, [task_id]).unwrap();
                    Ok(true)
                }
            };
            // The other one's turn, as after each `await` of the original.
            tokio::task::yield_now().await;
            deleted
        })
    }

    fn deleted(&self, project_id: &str, task_ids: Vec<String>) {
        self.told.note(project_id, "task-deleted", &task_ids);
    }
}

pub type State = Vec<(&'static str, Value)>;

pub struct World {
    pub databases: Arc<Databases>,
    pub files: BoardConfigManager,
    pub service: ProjectBoardService,
    pub disk: Arc<FullDisk>,
    pub host: Host,
    pub stamps: Arc<CountedStamps>,
    pub told: Told,
    pub facts: Rc<RefCell<TaskFacts>>,
    pub list_fails: Arc<AtomicBool>,
    pub projects: Arc<dyn Projects>,
    /// Where the databases of the projects are.
    pub database_folder: PathBuf,
    folder: PathBuf,
    tasks: FakeTasks,
    _root: tempfile::TempDir,
}

impl World {
    /// Call it on a runtime.
    pub fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let text = |name: &str| root.path().join(name).to_string_lossy().into_owned();
        let paths = AppPaths::new(&LaunchEnvironment {
            data_dir: Some(text("data")),
            app_data: Some(text("settings")),
            ..LaunchEnvironment::default()
        })
        .unwrap();
        let folder = paths.config_dir().join("test-projects");
        let database_folder = paths.projects_dir().to_path_buf();
        std::fs::create_dir_all(&database_folder).unwrap();
        let stamps = Arc::new(CountedStamps::default());
        let databases = Arc::new(Databases::new(
            paths,
            Arc::new(LocalDisk),
            Arc::<CountedStamps>::clone(&stamps),
            ProjectAccess::Owner,
        ));
        for project in PROJECTS {
            std::fs::create_dir_all(folder.join(project)).unwrap();
            drop(databases.project(project).unwrap());
        }
        let (disk, host) = (Arc::new(FullDisk::default()), Host::default());
        let (told, list_fails) = (Told::default(), Arc::<AtomicBool>::default());
        let files = manager(&databases, &disk, &host);
        let facts = Rc::<RefCell<TaskFacts>>::default();
        let tasks = FakeTasks {
            facts: Rc::clone(&facts),
            databases: Arc::clone(&databases),
            told: told.clone(),
        };
        let projects: Arc<dyn Projects> = Arc::new(ProjectList {
            folder: folder.clone(),
            fails: Arc::clone(&list_fails),
        });
        let service = service(&databases, &files, tasks.clone(), &projects);
        Self {
            tasks,
            projects,
            facts,
            databases,
            files,
            service,
            disk,
            host,
            stamps,
            told,
            list_fails,
            database_folder,
            folder,
            _root: root,
        }
    }

    /// The app's next run, which knows nothing of what the last one applied.
    pub fn restart(&mut self) {
        self.files.detach();
        self.files = manager(&self.databases, &self.disk, &self.host);
        self.service = service(
            &self.databases,
            &self.files,
            self.tasks.clone(),
            &self.projects,
        );
    }

    pub fn folder(&self, project: &str) -> PathBuf {
        self.folder.join(project)
    }

    pub fn read(&self, project: &str, name: &str) -> Option<String> {
        std::fs::read_to_string(self.folder(project).join(name)).ok()
    }

    pub fn read_json(&self, project: &str, name: &str) -> Value {
        serde_json::from_str(&self.read(project, name).unwrap()).unwrap()
    }

    pub fn write(&self, project: &str, name: &str, content: &str) {
        std::fs::write(self.folder(project).join(name), content).unwrap();
    }

    /// Takes a project's files in and writes them back, as an open does.
    pub fn apply(&self, project: &str) -> Option<String> {
        let folder = self.folder(project);
        self.files.apply_config(project, &folder).unwrap();
        self.files.write_back_for_project(project, &folder)
    }

    pub fn attach(&self, project: &str) {
        let folder = self.folder(project);
        self.files.attach(project, &folder, Arc::new(Nobody));
    }

    pub fn sql(&self, project: &str, statements: &str) {
        let connection = self.databases.project(project).unwrap();
        connection.execute_batch(statements).unwrap();
    }

    /// Each row's first column.
    pub fn column(&self, project: &str, sql: &str) -> Vec<Value> {
        let connection = self.databases.project(project).unwrap();
        let mut statement = connection.prepare(sql).unwrap();
        let rows = statement.query_map([], |row| Ok(cell(row.get_ref(0)?)));
        rows.unwrap().map(Result::unwrap).collect()
    }

    /// The names of the boards in their order.
    pub fn board_names(&self, project: &str) -> Value {
        self.column(project, "SELECT name FROM boards ORDER BY position")
            .into()
    }

    /// The id of a new project's only board.
    pub fn home(&self, project: &str) -> String {
        let ids = self.column(project, "SELECT id FROM boards WHERE is_home = 1");
        ids[0].as_str().unwrap().to_owned()
    }

    /// Both files and the tables of a project.
    pub fn state(&self, project: &str) -> State {
        // This computer and its user have a mark in the files. The recording calls it "me".
        let mark = board_fingerprint("", "");
        let text = |name: &str| {
            json!(
                self.read(project, name)
                    .map(|text| text.replace(&mark, "me"))
            )
        };
        let mut state = vec![("team", text(TEAM)), ("local", text(LOCAL))];
        let connection = self.databases.project(project).unwrap();
        for table in ["boards", "swimlanes", "column_automations", "tasks"] {
            state.push((table, rows(&connection, table)));
        }
        state
    }
}

fn manager(databases: &Arc<Databases>, disk: &Arc<FullDisk>, host: &Host) -> BoardConfigManager {
    BoardConfigManager::new(BoardConfigOutside {
        databases: Arc::clone(databases),
        disk: Arc::<FullDisk>::clone(disk),
        log: Arc::new(Nobody),
        reports: Arc::new(Nobody),
        hosts: Arc::new(host.clone()),
        watcher: Arc::new(Nobody),
        priority_levels: None,
        unique_name: Arc::new(|base: &str, _: &[String]| base.to_owned()),
        host_name: String::new(),
        user_name: String::new(),
        is_ephemeral: false,
        runtime: Handle::current(),
    })
}

fn service(
    databases: &Arc<Databases>,
    files: &BoardConfigManager,
    tasks: FakeTasks,
    projects: &Arc<dyn Projects>,
) -> ProjectBoardService {
    ProjectBoardService::new(ProjectBoardParts {
        projects: Arc::clone(projects),
        databases: Arc::clone(databases),
        files: files.clone(),
        announcer: Rc::new(tasks.told.clone()),
        tasks: Rc::new(tasks),
    })
}

fn cell(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
        ValueRef::Blob(bytes) => json!(bytes),
    }
}

/// The same value with every key in order. A configuration's keys are in another order in the original.
fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let members = members.into_iter().map(|(key, value)| (key, sorted(value)));
            Value::from_iter(members.collect::<BTreeMap<_, _>>())
        }
        value => value,
    }
}

/// Each row without what is null, as in the recording.
fn rows(connection: &Connection, table: &str) -> Value {
    let sql = format!("SELECT * FROM {table} ORDER BY rowid");
    let mut statement = connection.prepare(&sql).unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let mut values = Map::new();
        for (index, column) in columns.iter().enumerate() {
            let value = match cell(row.get_ref(index)?) {
                Value::Null => continue,
                Value::String(text) if column == "config_json" => {
                    sorted(serde_json::from_str(&text).unwrap())
                }
                value => value,
            };
            values.insert(column.clone(), value);
        }
        Ok(Value::Object(values))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

/// Waits for what another thread does.
pub async fn until(what: &str, is_so: impl Fn() -> bool) {
    for _ in 0..3_000 {
        if is_so() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("after 30 s not yet: {what}");
}
