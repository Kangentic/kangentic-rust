//! Two projects with real databases and real files in a folder of the test's own, and stand-ins for the rest of the app.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_app_traits::{PartError, Projects};
use kangentic_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, BoardWindow, FileWatching, HostTeamFile,
    HostTeamFiles, HostTeamRead, HostTeamWrite, LaunchEnvironment, board_fingerprint,
};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::{Disk, DiskError, FileStamp, LocalDisk, Syscall};
use kangentic_config::outside::{ErrorReports, HandledReport, Later, ReportLevel, ReportTags};
use kangentic_database::Stamps;
use kangentic_db_repositories::{FailureLog, SoftAccess};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_project_boards::{BoardAnnouncer, ProjectBoardParts, ProjectBoardService};
use kangentic_shared_types::Project;
use rusqlite::Connection;
use rusqlite::types::ValueRef;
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
pub struct FullDisk(pub Mutex<Option<&'static str>>);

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
        let full = *self.0.lock().unwrap();
        if full.is_some_and(|full| name.starts_with(full)) {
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

/// Each change that the app was told of, with its project and the new columns.
#[derive(Clone, Default)]
pub struct Told(Rc<RefCell<Vec<ToldChange>>>);

/// The project, and the columns that are new.
type ToldChange = (String, Vec<String>);

impl Told {
    pub fn take(&self) -> Vec<ToldChange> {
        self.0.take()
    }
}

impl BoardAnnouncer for Told {
    fn boards_changed(&self, project_id: &str, column_ids: Vec<String>) {
        self.0
            .borrow_mut()
            .push((project_id.to_owned(), column_ids));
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
    pub list_fails: Arc<AtomicBool>,
    /// Where the databases of the projects are.
    pub database_folder: PathBuf,
    folder: PathBuf,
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
        let service = service(&databases, &files, &told, &folder, &list_fails);
        Self {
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
            &self.told,
            &self.folder,
            &self.list_fails,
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
    told: &Told,
    folder: &Path,
    list_fails: &Arc<AtomicBool>,
) -> ProjectBoardService {
    ProjectBoardService::new(ProjectBoardParts {
        projects: Arc::new(ProjectList {
            folder: folder.to_path_buf(),
            fails: Arc::clone(list_fails),
        }),
        databases: Arc::clone(databases),
        files: files.clone(),
        announcer: Rc::new(told.clone()),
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
