//! Stand-ins for what reaches outside.

use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_browser_cdp::{
    CommandError, CpuSpeedLimit, DevTools, EventListener, FrameOptions, FrameReply, Host,
    HostGapMark, Machine, Page, PageDriver, Reply, ShotFile, ShotFiles, ShotFolder, Subscription,
    Surface, WindowState,
};
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{FailureLog, ProjectRoots, SoftAccess};
use kangentic_devtools::app_data::AppData;
use kangentic_devtools::preview::lockfile::Lockfiles;
use kangentic_shared_types::Project;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::runtime::Handle;
use tokio::time::Instant;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use crate::memory::MemoryFiles;

/// The lines this thread writes to the log, each with its level and all its fields.
pub struct Log {
    lines: Arc<Mutex<Vec<String>>>,
    _listening: tracing::subscriber::DefaultGuard,
}

impl Log {
    pub fn listen() -> Self {
        kangentic_port_fixtures::keep_every_line();
        let lines = Arc::default();
        Self {
            _listening: tracing::subscriber::set_default(Lines(Arc::clone(&lines))),
            lines,
        }
    }

    /// The lines that hold this.
    pub fn holding(&self, part: &str) -> Vec<String> {
        let lines = self.lines.lock().unwrap();
        let holds = lines.iter().filter(|line| line.contains(part));
        holds.cloned().collect()
    }
}

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0 = format!("{} {}={value:?}", self.0, field.name());
    }
}

/// Keeps every line.
struct Lines(Arc<Mutex<Vec<String>>>);

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = Line(event.metadata().level().to_string());
        event.record(&mut line);
        self.0.lock().unwrap().push(line.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// A clock that stands still.
pub struct At(pub i64);

impl Clock for At {
    fn now_ms(&self) -> i64 {
        self.0
    }
}

/// 2026-01-01T00:00:00.000Z, which is also the time of every file in memory.
pub const START: i64 = 1_767_225_600_000;

/// Goes with the time of the runtime, which stands still in a paused test until everything waits.
#[derive(Clone, Copy)]
pub struct Virtual(Instant);

impl Virtual {
    pub fn new() -> Self {
        Self(Instant::now())
    }

    pub fn since_start(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_millis()).unwrap()
    }
}

impl Clock for Virtual {
    fn now_ms(&self) -> i64 {
        START + self.since_start()
    }
}

/// The databases of an app, in a folder of the test's own.
pub struct TestData {
    pub folder: TempDir,
    pub data: AppData,
}

/// Fails the test on every failure that would only be written to the log.
struct NoFailures;

impl FailureLog for NoFailures {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        panic!("{stage}: {error}")
    }

    fn degraded(&self, error: &(dyn Error + 'static), access: SoftAccess) {
        panic!("{}: {error}", access.operation)
    }
}

impl ProjectRoots for NoFailures {
    fn remember(&self, _: &[&str]) {}
}

impl TestData {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let text = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
        let paths = AppPaths::new(&LaunchEnvironment {
            arguments: Vec::new(),
            data_dir: Some(text("data")),
            app_data: Some(text("settings")),
            home: text("home"),
        });
        let stamps = Arc::new(SystemStamps);
        let disk = Arc::new(LocalDisk);
        let databases = Databases::new(paths.unwrap(), disk, stamps.clone(), ProjectAccess::Owner);
        let data = AppData {
            databases: Arc::new(databases),
            stamps,
            dev_ports: Arc::default(),
            roots: Arc::new(NoFailures),
            log: Arc::new(NoFailures),
        };
        Self { folder, data }
    }

    /// Registers a project that has a folder and no database yet.
    pub fn add_project(&self, name: &str) -> Project {
        let projects = self.data.databases.paths().guard().test_projects_dir();
        std::fs::create_dir_all(projects.join(name)).unwrap();
        let path = (self.data.databases.paths())
            .check_project(&projects.join(name))
            .unwrap();
        let input = json!({ "name": name, "path": path.to_string_lossy() });
        let input = serde_json::from_value(input).unwrap();
        self.data
            .with_projects(|projects| projects.create(&input))
            .unwrap()
    }
}

/// The processes that live, and those another user has. Starts nothing.
#[derive(Default)]
pub struct Living {
    pub own: Vec<u32>,
    pub of_others: Vec<u32>,
    pub asked: Mutex<Vec<u32>>,
}

impl Processes for Living {
    fn spawn(&self, _: &str, _: &[String], _: &SpawnOptions) -> Child {
        panic!("nothing is started here")
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        let SignalTarget::Process(pid) = target else {
            panic!("a group is never asked for")
        };
        assert_eq!(signal, None);
        self.asked.lock().unwrap().push(pid);
        match pid {
            pid if self.own.contains(&pid) => Ok(()),
            pid if self.of_others.contains(&pid) => Err(SignalError::NotPermitted),
            _ => Err(SignalError::NoSuchProcess),
        }
    }
}

/// The screenshots, in the same files as the rest.
pub struct Shots(pub Arc<MemoryFiles>);

impl ShotFiles for Shots {
    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        self.0.create_directories(&in_memory(folder))
    }

    fn files(&self, _: &Path) -> io::Result<Vec<ShotFile>> {
        Ok(Vec::new())
    }

    fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()> {
        self.0.write(&in_memory(file), bytes)
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        self.0.remove_file(&in_memory(file))
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        self.0.remove_tree(&in_memory(folder))
    }

    fn random(&self) -> [u8; 3] {
        [0; 3]
    }
}

fn in_memory(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub fn lockfiles(files: &Arc<MemoryFiles>, processes: Arc<Living>, now_ms: i64) -> Lockfiles {
    Lockfiles {
        files: Arc::clone(files) as Arc<dyn Files>,
        shots: Arc::new(Shots(Arc::clone(files))),
        processes,
        clock: Arc::new(At(now_ms)),
        platform: Platform::Linux,
    }
}

pub fn memory(files: &BTreeMap<String, String>) -> Arc<MemoryFiles> {
    Arc::new(MemoryFiles::new(files))
}

type Answer = dyn Fn(&str, &Value) -> Result<Value, CommandError> + Send + Sync;

/// A page that answers each command with what the test says, and keeps the commands.
pub struct FakePage {
    answer: Box<Answer>,
    commands: Mutex<Vec<(String, Value)>>,
}

impl FakePage {
    pub fn new(
        answer: impl Fn(&str, &Value) -> Result<Value, CommandError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            answer: Box::new(answer),
            commands: Mutex::default(),
        }
    }

    /// What this command was sent with, each time.
    pub fn sent(&self, method: &str) -> Vec<Value> {
        let commands = self.commands.lock().unwrap();
        let sent = commands.iter().filter(|(sent, _)| sent == method);
        sent.map(|(_, params)| params.clone()).collect()
    }
}

impl DevTools for FakePage {
    fn send(&self, _: &str, method: &str, params: Option<Value>) -> Reply {
        let params = params.unwrap_or_default();
        let answer = (self.answer)(method, &params);
        self.commands
            .lock()
            .unwrap()
            .push((method.to_owned(), params));
        Box::pin(async { answer })
    }

    fn listen(&self, _: EventListener) -> Result<Subscription, CommandError> {
        Ok(Subscription::new(()))
    }
}

impl Surface for FakePage {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn window(&self) -> Option<WindowState> {
        Some(WindowState {
            minimized: false,
            visible: true,
        })
    }

    fn take_frame(&self, _: FrameOptions) -> FrameReply {
        Box::pin(async {})
    }
}

impl Page for FakePage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        None
    }

    fn zoom_factor(&self) -> f64 {
        1.0
    }

    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        Ok(false)
    }

    fn on_document_commit(&self, _: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
}

struct FakeMachine;

impl Machine for FakeMachine {
    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
    }

    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        CpuSpeedLimit::None
    }

    fn host_gap_mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }

    fn shot_folder(&self) -> Option<ShotFolder> {
        None
    }
}

/// The driver of a page, connected to it.
pub fn attached_driver(page: &Arc<FakePage>) -> PageDriver {
    let page = Arc::clone(page) as Arc<dyn Page>;
    let driver = PageDriver::new(page, Arc::new(FakeMachine), Handle::current());
    assert!(driver.attach());
    driver
}
