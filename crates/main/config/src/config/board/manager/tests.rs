//! Repeats the lists of steps in `fixtures/record/board-manager.ts`, with its stand-ins for the watcher, the host
//! and time. The files and the database are real ones in a folder of their own.

use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use kangentic_db_repositories::{BoardRepository, RepositoryError, SwimlaneRepository};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::Case;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::*;
use crate::config::board::apply::DroppedBoard;
use crate::config::board::file::MODIFIED_BY;
use crate::config::board::format::parse_config_json;
use crate::config::board::host::{HostTeamFile, HostTeamProblem, HostTeamRead, HostTeamWrite};
use crate::config::board::tests::{CountedStamps, changes, recorded, tables, unique_name};
use crate::config::{AppPaths, LaunchEnvironment};
use crate::databases::{ProjectAccess, SoftDatabase};
use crate::disk::{DiskError, FileStamp, LocalDisk, Syscall};
use crate::fakes::{Quitting, Reports, SlowDisk};
use crate::outside::{HandledReport, caught_error};
use kangentic_port_fixtures::Log;

const PROJECT: &str = "p";

/// Everything the rest of the app was told, in order.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<Value>>>);

impl Events {
    fn push(&self, event: Value) {
        self.0.lock().push(event);
    }

    fn take(&self) -> Vec<Value> {
        std::mem::take(&mut self.0.lock())
    }
}

impl BoardWindow for Events {
    fn config_changed(&self, project_id: &str) {
        self.push(json!(["changed", project_id]));
    }
    fn local_config_applied(&self, project_id: &str) {
        self.push(json!(["localApplied", project_id]));
    }
    fn config_warnings(&self, project_id: &str, warnings: &[String]) {
        self.push(json!(["warnings", project_id, warnings]));
    }
}

impl ErrorReports for Events {
    fn report(&self, source: &'static str, _: &CaughtError, tags: ReportTags, level: ReportLevel) {
        // The user sees nothing of profiles that were not cleaned up.
        let is_warning = tags["stage"] == "profile_prune";
        let expected = [ReportLevel::Error, ReportLevel::Warning][usize::from(is_warning)];
        assert_eq!((source, level), ("board_config", expected));
        self.push(json!(["report", tags["stage"]]));
    }
    fn send(&self, _: HandledReport) {}
}

/// The real disk, on which another program can hold a file, and which can be full.
#[derive(Default)]
struct BusyDisk {
    busy: Mutex<HashMap<String, fn() -> io::Error>>,
    is_full: AtomicBool,
    /// The file of which the next write fails.
    fails_once: Mutex<Option<&'static str>>,
    slow: SlowDisk,
    writes: AtomicUsize,
}

impl Disk for BusyDisk {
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
        let name = path.file_name().unwrap().to_string_lossy();
        match self.busy.lock().get(&*name) {
            Some(error) => Err(error()),
            None => LocalDisk.read(path),
        }
    }
    fn write(&self, path: &Path, content: &[u8]) -> Result<(), DiskError> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.slow.wait();
        let fails_now = self
            .fails_once
            .lock()
            .take_if(|name| {
                let written = path.file_name().unwrap().to_string_lossy();
                written.starts_with(*name)
            })
            .is_some();
        if fails_now || self.is_full.load(Ordering::Relaxed) {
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

type OnChange = Arc<dyn Fn() + Send + Sync>;

/// Watches nothing. The test says when a file changed. No watch begins while the test holds the second.
#[derive(Clone, Default)]
struct Watches(Arc<Mutex<Vec<(PathBuf, OnChange)>>>, Arc<Mutex<()>>);

struct Watch {
    watches: Watches,
    on_change: OnChange,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let mut watches = self.watches.0.lock();
        watches.retain(|(_, on_change)| !Arc::ptr_eq(on_change, &self.on_change));
    }
}

impl FileWatching for Watches {
    fn watch(
        &self,
        file: &Path,
        debounce: Duration,
        on_change: Box<dyn Fn() + Send + Sync>,
    ) -> Box<dyn Send + Sync> {
        assert_eq!(debounce, Duration::from_millis(300));
        drop(self.1.lock());
        let on_change: OnChange = on_change.into();
        self.0
            .lock()
            .push((file.to_path_buf(), Arc::clone(&on_change)));
        Box::new(Watch {
            watches: self.clone(),
            on_change,
        })
    }
}

/// The host of the project, with the switches of the recording.
#[derive(Default)]
struct HostState {
    text: Option<String>,
    answers: String,
    held_reads: u32,
    held_writes: u32,
    releases: Vec<oneshot::Sender<()>>,
    asked: Vec<Value>,
}

impl HostState {
    fn passes(&mut self, held: fn(&mut Self) -> &mut u32) -> Option<oneshot::Receiver<()>> {
        let count = held(self);
        *count = count.checked_sub(1)?;
        let (release, released) = oneshot::channel();
        self.releases.push(release);
        Some(released)
    }
}

struct Host {
    project: Option<PathBuf>,
    started: Instant,
    state: Arc<Mutex<HostState>>,
}

impl Host {
    fn now(&self) -> u128 {
        self.started.elapsed().as_millis()
    }
}

fn link_is_down() -> Option<CaughtError> {
    Some(caught_error(&io::Error::other("link is down")))
}

impl HostTeamFiles for Host {
    fn place_of(&self, project: &Path) -> Result<Option<HostTeamFile>, Box<CaughtError>> {
        assert_ne!(self.state.lock().answers, "breaks");
        if self.state.lock().answers == "no projects" {
            return Err(Box::new(caught_error(&io::Error::other(
                "the database is locked",
            ))));
        }
        Ok(
            (self.project.as_deref() == Some(project)).then(|| HostTeamFile {
                host_id: "host".to_owned(),
                file: "/home/dev/app/kangentic.json".to_owned(),
            }),
        )
    }

    fn read(&self, place: &HostTeamFile) -> Later<HostTeamRead> {
        let mut state = self.state.lock();
        state
            .asked
            .push(json!(["read", self.now(), place.host_id, place.file]));
        let answer = match (&*state.answers, state.text.clone()) {
            ("nothing" | "no reads", _) => {
                return Box::pin(async { HostTeamRead::Unreachable(link_is_down()) });
            }
            ("too much", _) => HostTeamRead::TooLarge,
            (_, Some(text)) => HostTeamRead::Present(text),
            (_, None) => HostTeamRead::Missing,
        };
        let held = state.passes(|state| &mut state.held_reads);
        Box::pin(async move {
            if let Some(released) = held {
                released.await.ok();
            }
            answer
        })
    }

    fn write(
        &self,
        _: &HostTeamFile,
        content: String,
        expected: Option<String>,
    ) -> Later<HostTeamWrite> {
        let mut state = self.state.lock();
        state
            .asked
            .push(json!(["write", self.now(), expected, content]));
        if matches!(&*state.answers, "nothing" | "no writes") {
            return Box::pin(async { HostTeamWrite::Failed(link_is_down()) });
        }
        let held = state.passes(|state| &mut state.held_writes);
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            if let Some(released) = held {
                released.await.ok();
            }
            let mut state = state.lock();
            if state.answers == "no writes" {
                return HostTeamWrite::Failed(link_is_down());
            }
            if state.text != expected {
                return HostTeamWrite::Conflict;
            }
            state.text = Some(content);
            HostTeamWrite::Written
        })
    }
}

/// A manager, its project and all that is around them.
struct Setup {
    manager: BoardConfigManager,
    databases: Arc<Databases>,
    project: PathBuf,
    events: Events,
    disk: Arc<BusyDisk>,
    watches: Watches,
    host: Arc<Mutex<HostState>>,
    stamps: Arc<CountedStamps>,
    _root: tempfile::TempDir,
}

impl Setup {
    /// Call it on a runtime whose time stands still.
    fn new(is_remote: bool, is_ephemeral: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let text = |name: &str| root.path().join(name).to_string_lossy().into_owned();
        let paths = AppPaths::new(&LaunchEnvironment {
            data_dir: Some(text("data")),
            app_data: Some(text("settings")),
            ..LaunchEnvironment::default()
        })
        .unwrap();
        let project = paths.config_dir().join("test-projects").join("one");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(paths.projects_dir()).unwrap();
        let disk = Arc::new(BusyDisk::default());
        let stamps = Arc::new(CountedStamps::default());
        let databases = Arc::new(Databases::new(
            paths,
            Arc::new(LocalDisk),
            Arc::<CountedStamps>::clone(&stamps),
            ProjectAccess::Owner,
        ));
        drop(databases.project(PROJECT).unwrap());
        stamps.without_the_home_board();
        let (events, watches) = (Events::default(), Watches::default());
        let host = Host {
            project: is_remote.then(|| project.clone()),
            started: Instant::now(),
            state: Arc::default(),
        };
        let host_state = Arc::clone(&host.state);
        let mut manager = BoardConfigManager::new(BoardConfigOutside {
            databases: Arc::clone(&databases),
            disk: Arc::<BusyDisk>::clone(&disk),
            log: Arc::new(SoftDatabase::new(
                Arc::new(Reports::default()),
                Arc::new(Quitting::default()),
            )),
            reports: Arc::new(events.clone()),
            hosts: Arc::new(host),
            watcher: Arc::new(watches.clone()),
            priority_levels: None,
            unique_name: Arc::new(unique_name),
            host_name: String::new(),
            user_name: String::new(),
            is_ephemeral,
            runtime: Handle::current(),
        });
        Arc::get_mut(&mut manager.inner).unwrap().fingerprint = "me".to_owned();
        let applied = events.clone();
        manager.on_applied(Arc::new(move |project_id| {
            assert_eq!(project_id, PROJECT);
            applied.push(json!(["applied"]));
        }));
        Self {
            manager,
            databases,
            project,
            events,
            disk,
            watches,
            host: host_state,
            stamps,
            _root: root,
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.project.join(file_name(name))
    }

    fn read_both(&self) -> [Option<String>; 2] {
        ["team", "local"].map(|name| std::fs::read_to_string(self.file(name)).ok())
    }

    /// The original watches from the moment it opens a project.
    fn until_watched(&self) {
        let is_watching = || {
            let state = self.manager.inner.state.lock();
            state
                .active
                .as_ref()
                .is_some_and(|active| active.watches.is_some())
        };
        while !is_watching() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// What the app was told, once all that was said is passed on. A watch that begins on another thread can take
    /// this thread's notice along, and then a call returns before the listener ran.
    fn take_told(&self) -> Vec<Value> {
        // Not the runtime's time, which stands still.
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let is_told = || {
            let state = self.manager.inner.state.lock();
            state.notices.is_empty() && !state.is_telling
        };
        while !is_told() {
            assert!(std::time::Instant::now() < deadline, "a notice is left");
            std::thread::sleep(Duration::from_millis(1));
        }
        self.events.take()
    }

    /// One of the steps the recording does not record.
    fn prepare(&self, step: &[Value]) -> bool {
        let text = |index: usize| step.get(index).and_then(Value::as_str);
        match text(0).unwrap() {
            "remote" | "ephemeral" => {}
            "attach" => {
                let window = Arc::new(self.events.clone());
                self.manager.attach(PROJECT, &self.project, window);
                self.until_watched();
            }
            "sql" => {
                let connection = self.databases.project(PROJECT).unwrap();
                for index in 1..step.len() {
                    connection.execute_batch(text(index).unwrap()).unwrap();
                }
            }
            "file" => {
                let file = self.file(text(1).unwrap());
                match text(2) {
                    Some(content) => std::fs::write(file, content).unwrap(),
                    None => std::fs::remove_file(file).unwrap(),
                }
            }
            "crlf" => {
                let file = self.file("team");
                let content = std::fs::read_to_string(&file).unwrap();
                std::fs::write(file, content.replace('\n', "\r\n")).unwrap();
            }
            "busy" => {
                let name = file_name(text(1).unwrap()).to_owned();
                let mut busy = self.disk.busy.lock();
                match text(2) {
                    Some("EBUSY") => busy.insert(name, || io::ErrorKind::ResourceBusy.into()),
                    Some("EPERM") => busy.insert(name, || {
                        io::Error::from_raw_os_error(if cfg!(windows) { 5 } else { 1 })
                    }),
                    Some(_) => busy.insert(name, || io::ErrorKind::PermissionDenied.into()),
                    None => busy.remove(&name),
                };
            }
            "full" => self.disk.is_full.store(step[1] == true, Ordering::Relaxed),
            "host" => self.host.lock().text = text(1).map(str::to_owned),
            "answers" => self.host.lock().answers = text(1).unwrap().to_owned(),
            "hold" if text(1) == Some("read") => self.host.lock().held_reads += 1,
            "hold" => self.host.lock().held_writes += 1,
            _ => return false,
        }
        true
    }

    /// The answer of the original's method, whose shapes differ here and there from the port's.
    fn call(&self, method: &str, values: &[Value]) -> Result<Value, BoardFileError> {
        let (manager, project) = (&self.manager, &*self.project);
        let applied = |applied: BoardApplied| json!({ "warnings": applied.warnings, "applied": applied.is_applied });
        let text = |index: usize| values.get(index).and_then(Value::as_str);
        let file = || match values.get(1).and_then(Value::as_str) {
            Some("team") => BoardFile::Team,
            _ => BoardFile::Local,
        };
        Ok(match method {
            "applyConfig" => applied(manager.apply_config(PROJECT, project).unwrap()),
            "applyConfigFromContent" => {
                let answer = manager.apply_config_from_content(PROJECT, text(0)).unwrap();
                let mut shown = applied(answer.applied);
                if let Some(branch) = answer.default_base_branch {
                    shown["defaultBaseBranch"] = branch.into();
                }
                shown
            }
            "applyConfigOnOpen" => json!(manager.apply_config_on_open().unwrap()),
            "applyFileChange" => json!(manager.apply_file_change(PROJECT, project).unwrap()),
            "readyForReconcile" => json!(manager.ready_for_reconcile().is_some()),
            "rememberHostTeamFile" => {
                manager.remember_host_team_file(project, text(0).map(str::to_owned));
                Value::Null
            }
            "writeBack" => {
                manager.write_back();
                Value::Null
            }
            "writeBackForProject" => json!(manager.write_back_for_project(PROJECT, project)),
            "exportFromDb" => {
                manager.export_from_database();
                Value::Null
            }
            "removeLocalColumn" => {
                manager.remove_local_columns(PROJECT, project, vec![parsed(&values[0])]);
                Value::Null
            }
            "removeLocalColumns" => {
                manager.remove_local_columns(PROJECT, project, parsed(&values[0]));
                Value::Null
            }
            "assertTeamFileReadable" => json!(manager.assert_team_file_readable(project)?),
            "assertLocalColumnsCopyable" => {
                json!(manager.assert_local_columns_copyable(PROJECT, project)?)
            }
            "teamColumnsOfBoard" => {
                let read = manager.team_columns_of_board(PROJECT, project, &parsed(&values[0]));
                let read = read.map_err(of_a_file)?;
                json!({
                    "columns": read.columns,
                    "personalColumns": read.personal_columns,
                    "overriddenColumns": read.overridden_columns,
                })
            }
            "copyLocalColumns" => {
                let of_column = |column: &Value| CopiedColumn {
                    source_id: parsed(&column["sourceId"]),
                    source_name: parsed(&column["sourceName"]),
                    id: parsed(&column["id"]),
                };
                let columns = values[1]["columns"].as_array().unwrap().iter();
                let columns: Vec<CopiedColumn> = columns.map(of_column).collect();
                let (source, copy) = (parsed(&values[0]), values[1]["boardId"].as_str().unwrap());
                let connection = self.databases.project(PROJECT).unwrap();
                // Whoever makes the board calls it in the same transaction.
                connection.execute_batch("BEGIN IMMEDIATE").unwrap();
                let copied = manager.copy_local_columns(PROJECT, project, &source, copy, &columns);
                let end = ["ROLLBACK", "COMMIT"][usize::from(copied.is_ok())];
                connection.execute_batch(end).unwrap();
                json!(copied.map_err(of_a_file)?)
            }
            "detach" => {
                manager.detach();
                Value::Null
            }
            "getLastWarnings" => json!(manager.last_warnings(PROJECT)),
            "getDefaultBaseBranch" => json!(manager.default_base_branch()),
            "getStopScript" => json!(manager.stop_script_for_path(project)),
            "setDefaultBaseBranch" => json!(manager.set_default_base_branch(text(0).unwrap())?),
            "setStopScript" => json!(manager.set_stop_script(project, text(0))?),
            "setBoardProfiles" => {
                json!(manager.set_board_profiles(parsed(&values[0]), Some(project))?)
            }
            "setShortcuts" => {
                let shortcuts: Vec<ShortcutConfig> = parsed(&values[0]);
                json!(manager.set_shortcuts(&shortcuts, file())?)
            }
            "setPrompts" => {
                json!(manager.set_prompts(parsed(&values[0]), file(), project)?)
            }
            "read" => {
                let prompts = manager.prompt_entries_for_path(project);
                json!([
                    manager.exists_for_path(project),
                    manager.default_base_branch_for_path(project),
                    manager.stop_script_for_path(project),
                    manager.serve_for_path(project),
                    manager.board_profiles(Some(project)),
                    manager.shortcuts_for_path(project),
                    [json!(prompts.team), json!(prompts.local)],
                ])
            }
            "readActive" => json!([
                manager.exists(),
                manager
                    .team_reconcile_blocked_reason()
                    .map(|reason| reason.english()),
                manager.default_base_branch(),
                manager.board_profiles(None),
                manager.shortcuts(),
                manager.load_team_config(),
                manager.load_local_overrides(),
                manager.effective_config(),
            ]),
            method => panic!("no method {method}"),
        })
    }

    /// Lets time pass. It goes on only once all other work waits for it, as in the recording.
    async fn wait(&self, milliseconds: u64) {
        tokio::time::sleep(Duration::from_millis(milliseconds)).await;
    }

    async fn step(&self, step: &[Value]) -> Value {
        match step[0].as_str().unwrap() {
            "wait" => self.wait(step[1].as_u64().unwrap()).await,
            "release" => {
                for release in std::mem::take(&mut self.host.lock().releases) {
                    release.send(()).ok();
                }
            }
            "changed" => {
                let name = file_name(step[1].as_str().unwrap());
                let watches = self.watches.0.lock().clone();
                for (_, on_change) in watches.iter().filter(|(path, _)| path.ends_with(name)) {
                    on_change();
                }
            }
            "call" => match self.call(step[1].as_str().unwrap(), &step[2..]) {
                Ok(answer) => return answer,
                Err(BoardFileError::Write(_)) => return json!(["threw", "NOT WRITTEN"]),
                Err(error) => return json!(["threw", error.to_string()]),
            },
            step => panic!("no step {step}"),
        }
        Value::Null
    }
}

/// The database of a recording never fails.
fn of_a_file(error: BoardCopyError) -> BoardFileError {
    match error {
        BoardCopyError::File(error) => error,
        BoardCopyError::Database(error) => panic!("{error}"),
    }
}

fn file_name(name: &str) -> &'static str {
    if name == "team" {
        TEAM_FILE
    } else {
        LOCAL_FILE
    }
}

fn parsed<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

/// The parser's words for a file that is no JSON are its own.
fn without_parser_text(value: Value, messages: &BTreeSet<String>) -> Value {
    match value {
        Value::String(text) => messages
            .iter()
            .fold(text, |text, message| text.replace(message, "NOT JSON"))
            .into(),
        Value::Array(items) => items
            .into_iter()
            .map(|item| without_parser_text(item, messages))
            .collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, item)| (key, without_parser_text(item, messages)))
            .collect(),
        value => value,
    }
}

async fn replay(case: &Case) {
    let steps: Vec<Vec<Value>> = case.argument(0);
    let has = |name: &str| steps.iter().any(|step| step[0] == name);
    let setup = Setup::new(has("remote"), has("ephemeral"));
    if case.is_newer() {
        setup.stamps.with_the_home_board();
    }
    let mut messages = BTreeSet::new();
    let mut recorded = Vec::new();
    for step in &steps {
        let texts = step.iter().filter_map(Value::as_str);
        messages.extend(texts.filter_map(|text| Some(parse_config_json(text).err()?.to_string())));
        if setup.prepare(step) {
            continue;
        }
        let files = setup.read_both();
        let rows = tables(&setup.databases.project(PROJECT).unwrap(), case.is_newer());
        let answer = setup.step(step).await;
        setup.wait(1).await;
        let mut written = Values::new();
        for ((name, before), after) in ["team", "local"].iter().zip(files).zip(setup.read_both()) {
            if before != after {
                written.insert((*name).to_owned(), after.into());
            }
        }
        let mut result = vec![
            without_parser_text(answer, &messages),
            without_parser_text(setup.take_told().into(), &messages),
            written.into(),
            changes(
                &rows,
                &tables(&setup.databases.project(PROJECT).unwrap(), case.is_newer()),
            ),
        ];
        if has("remote") {
            result.push(std::mem::take(&mut setup.host.lock().asked).into());
        }
        recorded.push(result);
    }
    case.assert_returns(&recorded);
}

/// A runtime whose time passes only while nothing else can run.
fn runtime() -> tokio::runtime::Runtime {
    let mut builder = tokio::runtime::Builder::new_current_thread();
    builder.enable_time().start_paused(true).build().unwrap()
}

#[test]
fn does_with_a_boards_files_what_the_original_does() {
    let cases = recorded("board-manager");
    std::thread::scope(|scope| {
        for cases in cases.chunks(cases.len().div_ceil(4)) {
            scope.spawn(|| {
                cases
                    .iter()
                    .for_each(|case| runtime().block_on(replay(case)))
            });
        }
    });
}

#[test]
fn keeps_the_file_on_a_host_as_the_original_does() {
    for case in recorded("board-manager-host") {
        runtime().block_on(replay(&case));
    }
}

/// A change that did not reach the host leaves why in the log. The turns of the manager run on threads of
/// their own, so each of them has to be heard too.
#[test]
fn logs_why_a_change_did_not_reach_the_host() {
    let log = Log::listen();
    let heard = tracing::dispatcher::get_default(tracing::Dispatch::clone);
    for case in recorded("board-manager-host") {
        let heard = heard.clone();
        let mut builder = tokio::runtime::Builder::new_current_thread();
        builder.enable_time().start_paused(true);
        builder.on_thread_start(move || {
            // It goes with the thread.
            std::mem::forget(tracing::dispatcher::set_default(&heard));
        });
        builder.build().unwrap().block_on(replay(&case));
    }
    let failed = HostTeamProblem::WriteFailed.reason().english();
    log.assert_says(&["WARN", "[BOARD_CONFIG]", &failed, "link is down"], &[]);
}

#[tokio::test(start_paused = true)]
async fn logs_why_a_host_file_was_dropped_when_the_projects_cannot_be_read() {
    let setup = Setup::new(true, false);
    setup.host.lock().answers = "no projects".to_owned();
    let log = Log::listen();
    setup
        .manager
        .remember_host_team_file(&setup.project, Some("{}".to_owned()));
    let why = "The projects cannot be read: the database is locked";
    log.assert_says(&["ERROR", why], &[]);
}

fn setup_with(content: &str) -> Setup {
    let setup = Setup::new(false, false);
    std::fs::write(setup.file("team"), content).unwrap();
    setup
}

/// The port keeps out of every folder but the test projects. The original has no such limit, so its recording
/// cannot say this: a file it may not read must not look like one that is not there, or a save would make it.
#[tokio::test]
async fn refuses_a_project_outside_the_test_folder() {
    let setup = setup_with("{}");
    let outside = tempfile::tempdir().unwrap();
    let manager = &setup.manager;
    manager
        .set_stop_script(outside.path(), Some("x"))
        .unwrap_err();
    assert!(
        manager
            .write_back_for_project(PROJECT, outside.path())
            .is_some()
    );
    assert!(
        !manager
            .apply_config(PROJECT, outside.path())
            .unwrap()
            .is_applied
    );
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

/// Starting agents after an apply reads the board's files again, from inside the listener. By then the database has what
/// the file says.
#[tokio::test]
async fn a_listener_can_call_the_manager() {
    let setup = setup_with(
        r#"{ "version": 1, "columns": [{ "id": "new", "name": "New" }], "stopScript": "stop" }"#,
    );
    let (manager, project) = (setup.manager.clone(), setup.project.clone());
    let (events, databases) = (setup.events.clone(), Arc::clone(&setup.databases));
    setup.manager.on_applied(Arc::new(move |project_id| {
        let connection = databases.project(project_id).unwrap();
        let columns = SwimlaneRepository::new(&connection, databases.stamps());
        assert!(columns.get_by_id("new").unwrap().is_some());
        events.push(json!(manager.stop_script_for_path(&project)));
    }));
    setup.manager.apply_config(PROJECT, &setup.project).unwrap();
    // The one of the set-up hears it too.
    assert_eq!(setup.events.take(), [json!(["applied"]), json!("stop")]);
}

/// What `prune-profile-references.test.ts` checks on the real file.
#[tokio::test]
async fn a_deleted_column_leaves_the_profiles_in_the_file() {
    let content = json!({ "version": 1, "columns": [], "profiles": [{
        "id": "fast",
        "columns": { "gone": {}, "build": { "planExitTarget": " gone ", "later": 1 } },
    }] });
    let setup = setup_with(&content.to_string());
    let project = Some(&*setup.project);
    let gone = DeletedColumn {
        id: "gone".to_owned(),
        name: "Gone".to_owned(),
        board_column_ids: ["gone", "build"].map(str::to_owned).into(),
    };
    let pruned = setup.manager.prune_deleted_columns(&[gone], project);
    assert_eq!(
        (pruned.removed_entries, pruned.cleared_plan_exit_targets),
        (1, 1)
    );
    let expected = json!([{ "id": "fast", "columns": { "build": { "later": 1 } } }]);
    let written: Value = serde_json::from_str(&setup.read_both()[0].take().unwrap()).unwrap();
    assert_eq!(written["profiles"], expected);
}

/// The original throws out of `attach`, so its recording has nothing after it.
#[tokio::test(start_paused = true)]
async fn a_project_nobody_could_look_up_is_not_taken_for_a_local_one() {
    let setup = Setup::new(true, false);
    setup.host.lock().answers = "no projects".to_owned();
    let manager = &setup.manager;
    manager.attach(PROJECT, &setup.project, Arc::new(setup.events.clone()));
    setup.until_watched();
    let watched = setup
        .watches
        .0
        .lock()
        .iter()
        .map(|(file, _)| file.clone())
        .collect::<Vec<_>>();
    assert_eq!(watched, [setup.file("local")]);

    setup.host.lock().answers.clear();
    manager.remember_host_team_file(
        &setup.project,
        Some(r#"{ "stopScript": "there" }"#.to_owned()),
    );
    let stop_script = manager.stop_script_for_path(&setup.project);
    assert_eq!(stop_script.as_deref(), Some("there"));
}

/// The original applies once and has no such moment, so its recording cannot say this.
#[tokio::test]
async fn a_board_applied_early_is_applied_again_only_after_another_project() {
    let setup = setup_with(r#"{ "version": 1, "columns": [{ "name": "By hand" }] }"#);
    let (manager, applied) = (&setup.manager, [json!(["applied"])]);
    let attach = |id: &str| manager.attach(id, &setup.project, Arc::new(setup.events.clone()));

    attach(PROJECT);
    manager.apply_config_early().unwrap();
    assert_eq!(setup.take_told(), applied);
    attach(PROJECT);
    manager.apply_config_on_open().unwrap();
    assert_eq!(
        setup.take_told(),
        [Value::Null; 0],
        "its files are the same"
    );

    manager.apply_config_early().unwrap();
    setup.take_told();
    attach("another");
    attach(PROJECT);
    manager.apply_config_on_open().unwrap();
    assert_eq!(setup.take_told(), applied);
}

const STOPS: &str = r#"{ "version": 1, "columns": [], "stopScript": "before" }"#;

/// Waits until as many writes began.
async fn until_writing(setup: &Setup, writes: usize) {
    while setup.disk.writes.load(Ordering::Relaxed) < writes {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_waits_for_a_slow_disk_to_read_what_was_set() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, setup.project.clone());
    manager.attach(PROJECT, &project, Arc::new(setup.events.clone()));
    let slow = setup.disk.slow.hold();
    let folder = project.clone();
    let first = manager.later(move |manager| manager.set_stop_script(&folder, Some("first")));
    until_writing(&setup, 1).await;
    // Each of these would wait for the disk, were anything held while the file is written.
    assert_eq!(
        manager.stop_script_for_path(&project).as_deref(),
        Some("first")
    );
    assert!(manager.exists());
    drop(setup.databases.project(PROJECT).unwrap());
    let folder = project.clone();
    let second = manager.later(move |manager| {
        let there = manager.stop_script_for_path(&folder);
        manager.set_stop_script(&folder, Some("second")).unwrap();
        there
    });
    drop(slow);
    assert!(first.await.unwrap().is_ok());
    assert_eq!(
        second.await.unwrap().as_deref(),
        Some("first"),
        "in their order"
    );
    let team = setup.read_both()[0].take().unwrap();
    assert!(team.contains(r#""stopScript": "second""#), "{team}");
}

/// The original watches before it reads, so its recording has no such moment.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_before_the_watch_is_there_is_heard() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, &*setup.project);
    let not_yet = setup.watches.1.lock();
    manager.attach(PROJECT, project, Arc::new(setup.events.clone()));
    manager.apply_config_on_open().unwrap();
    assert_eq!(
        manager.stop_script_for_path(project).as_deref(),
        Some("before")
    );
    setup.take_told();
    std::fs::write(setup.file("team"), STOPS.replace("before", "after")).unwrap();
    drop(not_yet);
    let heard = async {
        while setup.events.0.lock().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), heard)
        .await
        .expect("somebody hears of it");
    assert_eq!(
        setup.events.take(),
        [json!(["changed", PROJECT])],
        "and only of that file"
    );
    assert_eq!(
        manager.stop_script_for_path(project).as_deref(),
        Some("after")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn files_that_a_write_overtook_are_read_again_before_the_turn() {
    let setup = setup_with(STOPS);
    let (inner, project) = (&setup.manager.inner, &*setup.project);
    let ahead = inner.read_ahead(Some(project), false);
    let written = setup
        .manager
        .set_stop_script(project, Some("written meanwhile"));
    written.unwrap();
    let (text, _) = inner.turn_with(None, ahead, |turn| {
        let ahead = turn.ahead.as_ref().unwrap();
        assert!(!ahead.is_stale(&turn.state), "else the turn asks the disk");
        turn.text_at(&setup.file("team")).unwrap()
    });
    assert!(text.contains("written meanwhile"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_fails_leaves_the_text_of_the_file() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, &*setup.project);
    manager.attach(PROJECT, project, Arc::new(setup.events.clone()));
    setup.disk.is_full.store(true, Ordering::Relaxed);
    manager.set_stop_script(project, Some("lost")).unwrap_err();
    assert_eq!(
        manager.stop_script_for_path(project).as_deref(),
        Some("before")
    );
    assert_eq!(setup.read_both()[0].as_deref(), Some(STOPS));
    setup.disk.is_full.store(false, Ordering::Relaxed);
    manager.set_stop_script(project, Some("kept")).unwrap();
    assert_eq!(
        manager.stop_script_for_path(project).as_deref(),
        Some("kept")
    );
}

/// A file of two boards, or the one where the second took the place of the first.
fn two_boards(is_first_dropped: bool) -> String {
    let columns = |board: &str| {
        json!([
            { "id": format!("{board}-todo"), "name": "To Do", "role": "todo" },
            { "id": format!("{board}-build"), "name": "Build" },
            { "id": format!("{board}-review"), "name": "Review" },
            { "id": format!("{board}-done"), "name": "Done", "role": "done" },
        ])
    };
    let (home, bugs) = (json!({ "id": "home", "name": "Default" }), "Bugfix");
    let file = if is_first_dropped {
        json!({ "version": 7, "board": { "id": "bugs", "name": bugs }, "columns": columns("bugs"), "boards": [] })
    } else {
        let others = json!([{ "id": "bugs", "name": bugs, "columns": columns("bugs") }]);
        json!({ "version": 7, "board": home, "columns": columns("home"), "boards": others })
    };
    file.to_string()
}

const MINE: &str = r#"{ "columns": [{ "id": "home-build", "maxAgents": 2 }, { "id": "home-review", "maxAgents": 3 }] }"#;

/// Opening a project applies its file and writes it back in one go.
#[tokio::test(start_paused = true)]
async fn a_dropped_boards_settings_that_cannot_be_moved_stop_no_other_write() {
    let setup = setup_with(&two_boards(false));
    let (manager, project) = (&setup.manager, &*setup.project);
    std::fs::write(setup.file("local"), MINE).unwrap();
    manager.attach(PROJECT, project, Arc::new(setup.events.clone()));
    manager.reconcile().unwrap();
    setup.take_told();

    let pulled = two_boards(true);
    std::fs::write(setup.file("team"), &pulled).unwrap();
    manager.detach();
    manager.attach(PROJECT, project, Arc::new(setup.events.clone()));
    *setup.disk.fails_once.lock() = Some(LOCAL_FILE);
    let log = Log::listen();
    assert_eq!(manager.reconcile().unwrap(), [""; 0]);
    let told = setup.take_told();
    assert!(
        told.contains(&json!(["report", "local_dropped_board"])),
        "{told:?}"
    );
    log.assert_says(
        &["WARN", "[BOARD_CONFIG]", "dropped board's settings"],
        &["Write-back failed"],
    );
    let [team, local] = setup.read_both();
    assert_eq!(local.as_deref(), Some(MINE));
    assert!(team.unwrap().contains(MODIFIED_BY), "it was written");
}

/// The port keeps out of every folder but the test projects, so this write is refused before it begins.
#[tokio::test]
async fn a_dropped_boards_settings_that_may_not_be_moved_are_reported() {
    let setup = Setup::new(false, false);
    let outside = tempfile::tempdir().unwrap();
    let home = DroppedBoard {
        id: "home".to_owned(),
        column_ids: vec!["home-build".to_owned()],
    };
    setup.manager.inner.turn(|turn| {
        turn.keep_local_columns_of(
            &[home],
            PROJECT,
            outside.path(),
            serde_json::from_str(MINE).unwrap(),
        );
    });
    assert_eq!(
        setup.take_told(),
        [json!(["report", "local_dropped_board"])]
    );
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

/// The original writes at once. Here a second write can be asked for while the first is on its way, and it has the first
/// one's change in it. When the first one fails, what counts as applied has to stay what the second one wrote.
#[tokio::test(flavor = "multi_thread")]
async fn a_local_write_that_failed_leaves_the_newer_one_as_applied() {
    let setup = setup_with(&two_boards(false));
    let (manager, project) = (&setup.manager, setup.project.clone());
    std::fs::write(setup.file("local"), MINE).unwrap();
    manager.apply_config(PROJECT, &project).unwrap();
    let writes = setup.disk.writes.load(Ordering::Relaxed);
    let slow = setup.disk.slow.hold();
    let remove = |column: &str| {
        let (manager, project) = (manager.clone(), project.clone());
        let columns = vec![column.to_owned()];
        tokio::task::spawn_blocking(move || {
            manager.remove_local_columns(PROJECT, &project, columns);
        })
    };
    let first = remove("home-build");
    until_writing(&setup, writes + 1).await;
    *setup.disk.fails_once.lock() = Some(LOCAL_FILE);
    let second = remove("home-review");
    let local = setup.file("local");
    let is_second_planned = || {
        let text = manager.inner.turn(|turn| turn.text_at(&local).unwrap());
        !text.contains("home-review")
    };
    while !is_second_planned() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    drop(slow);
    first.await.unwrap();
    second.await.unwrap();
    let local = setup.read_both()[1].take().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&local).unwrap(),
        json!({ "columns": [] })
    );
    manager
        .assert_local_columns_copyable(PROJECT, &project)
        .unwrap();
}

/// Which priorities there are is asked of the project that gets the board.
#[tokio::test]
async fn a_new_board_is_filled_with_what_its_project_can_read() {
    let setup = Setup::new(false, false);
    run_sql(
        &setup,
        "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('copy', 'Copy', 1, 0, 't')",
    );
    let first_message = json!({ "message": "Hi", "filter": { "priorities": ["Bogus"] } });
    let columns = json!([
        { "name": "To Do", "role": "todo" },
        { "name": "Build", "automations": { "firstMessage": first_message } },
    ]);
    let columns: Vec<Values> = parsed(&columns);
    let notes = setup
        .manager
        .import_board_columns(PROJECT, "copy", &columns)
        .unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("Build"), "{notes:?}");
    let connection = setup.databases.project(PROJECT).unwrap();
    let columns = SwimlaneRepository::new(&connection, setup.databases.stamps());
    let names: Vec<String> = columns
        .list_for_board("copy")
        .unwrap()
        .into_iter()
        .map(|column| column.name)
        .collect();
    assert_eq!(names, ["To Do", "Build"]);
}

/// Two boards, of which the second still has to get into the file.
const WITH_A_SECOND_BOARD: &str = "UPDATE boards SET name = 'Default';
    INSERT INTO boards (id, name, position, is_home, created_at, needs_write) VALUES ('bugs', 'Bugfix', 1, 0, 't', 1);
    INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at) VALUES
    ('bugs-todo', 'bugs', 'To Do', 0, 'todo', '#6b7280', 't'), ('bugs-done', 'bugs', 'Done', 1, 'done', '#10b981', 't')";

fn run_sql(setup: &Setup, sql: &str) {
    let connection = setup.databases.project(PROJECT).unwrap();
    connection.execute_batch(sql).unwrap();
}

fn boards_not_written(setup: &Setup) -> Vec<String> {
    let connection = setup.databases.project(PROJECT).unwrap();
    let repository = BoardRepository::new(&connection, setup.databases.stamps());
    repository.ids_not_written().unwrap()
}

/// The original writes at once. Here a second write can be asked for while the disk is still busy with the first.
#[tokio::test(flavor = "multi_thread")]
async fn a_board_is_marked_until_its_file_is_on_the_disk() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, setup.project.clone());
    run_sql(&setup, WITH_A_SECOND_BOARD);
    let slow = setup.disk.slow.hold();
    let folder = project.clone();
    let first = manager.later(move |manager| manager.write_back_for_project(PROJECT, &folder));
    until_writing(&setup, 1).await;
    assert_eq!(manager.write_back_for_project(PROJECT, &project), None);
    assert_eq!(
        boards_not_written(&setup),
        ["bugs"],
        "the file is not there yet"
    );
    drop(slow);
    assert_eq!(first.await.unwrap(), None);
    assert_eq!(boards_not_written(&setup), [""; 0]);
    assert!(setup.read_both()[0].as_ref().unwrap().contains("Bugfix"));
}

/// An apply that runs while the text is on its way reads that text, and finds the board in it.
#[tokio::test(flavor = "multi_thread")]
async fn a_board_whose_write_failed_is_marked_again() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, setup.project.clone());
    run_sql(&setup, WITH_A_SECOND_BOARD);
    let slow = setup.disk.slow.hold();
    let folder = project.clone();
    let first = manager.later(move |manager| manager.write_back_for_project(PROJECT, &folder));
    until_writing(&setup, 1).await;
    manager.apply_config(PROJECT, &project).unwrap();
    assert_eq!(boards_not_written(&setup), [""; 0]);
    setup.disk.is_full.store(true, Ordering::Relaxed);
    drop(slow);
    assert!(first.await.unwrap().is_some());
    assert_eq!(boards_not_written(&setup), ["bugs"]);
    setup.disk.is_full.store(false, Ordering::Relaxed);
    assert_eq!(manager.write_back_for_project(PROJECT, &project), None);
    assert!(setup.read_both()[0].as_ref().unwrap().contains("Bugfix"));
}

/// The text on its way is older than the change, so the change is still to be written once it lands.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_during_a_write_keeps_its_board_marked() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, setup.project.clone());
    manager.attach(PROJECT, &project, Arc::new(setup.events.clone()));
    run_sql(&setup, WITH_A_SECOND_BOARD);
    let slow = setup.disk.slow.hold();
    let folder = project.clone();
    let first = manager.later(move |manager| manager.write_back_for_project(PROJECT, &folder));
    until_writing(&setup, 1).await;
    // As `write_back` leaves it, without the half second until it writes.
    manager.inner.state.lock().write_back = Some(u64::MAX);
    drop(slow);
    assert_eq!(first.await.unwrap(), None);
    assert!(setup.read_both()[0].as_ref().unwrap().contains("Bugfix"));
    assert_eq!(boards_not_written(&setup), ["bugs"]);
    manager.inner.state.lock().write_back = None;
    assert_eq!(manager.write_back_for_project(PROJECT, &project), None);
    assert_eq!(boards_not_written(&setup), [""; 0]);
}

/// A change that waits belongs to the open project. Nothing writes another project again to clear its marks.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_for_a_project_that_is_not_open_clears_its_marks() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, setup.project.clone());
    let other = project.with_file_name("two");
    std::fs::create_dir_all(&other).unwrap();
    manager.attach("two", &other, Arc::new(setup.events.clone()));
    run_sql(&setup, WITH_A_SECOND_BOARD);
    let slow = setup.disk.slow.hold();
    let folder = project.clone();
    let write = manager.later(move |manager| manager.write_back_for_project(PROJECT, &folder));
    until_writing(&setup, 1).await;
    manager.inner.state.lock().write_back = Some(u64::MAX);
    drop(slow);
    assert_eq!(write.await.unwrap(), None);
    assert_eq!(boards_not_written(&setup), [""; 0]);
}

/// A change that waited before the text was made is in the text, so nothing of it is left to write.
#[tokio::test]
async fn a_write_clears_the_marks_of_a_change_that_its_text_holds() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, setup.project.clone());
    manager.attach(PROJECT, &project, Arc::new(setup.events.clone()));
    run_sql(&setup, WITH_A_SECOND_BOARD);
    manager.inner.state.lock().write_back = Some(u64::MAX);
    assert_eq!(manager.write_back_for_project(PROJECT, &project), None);
    assert_eq!(boards_not_written(&setup), [""; 0]);
}

#[tokio::test]
async fn a_mark_that_cannot_be_cleared_stays_for_the_next_write() {
    let setup = setup_with(STOPS);
    run_sql(&setup, WITH_A_SECOND_BOARD);
    run_sql(
        &setup,
        "CREATE TRIGGER full BEFORE UPDATE ON boards BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
    );
    let log = Log::listen();
    let inner = &setup.manager.inner;
    // A project that was deleted while its file was written is none of its business.
    inner.note_boards_written("gone", &["bugs".to_owned()]);
    let write_back = || {
        setup
            .manager
            .write_back_for_project(PROJECT, &setup.project)
    };
    assert_eq!(write_back(), None);
    log.assert_says(&["WARN", "[BOARD_CONFIG]", "the disk is full"], &["gone"]);
    assert_eq!(boards_not_written(&setup), ["bugs"]);
    run_sql(&setup, "DROP TRIGGER full");
    assert_eq!(write_back(), None);
    assert_eq!(boards_not_written(&setup), [""; 0]);
}

/// The original does the work before another message can open a project.
#[tokio::test(flavor = "multi_thread")]
async fn work_for_later_is_for_the_project_that_was_open() {
    let setup = setup_with(STOPS);
    let other = setup.project.with_file_name("two");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join(TEAM_FILE), STOPS).unwrap();
    let manager = &setup.manager;
    manager.attach(PROJECT, &setup.project, Arc::new(setup.events.clone()));
    let slow = setup.disk.slow.hold();
    let first = manager.later(|manager| manager.set_default_base_branch("first"));
    until_writing(&setup, 1).await;
    let second = manager.later(|manager| {
        manager.set_shortcuts(&[], BoardFile::Local).unwrap();
        manager.set_default_base_branch("second").unwrap();
        manager.default_base_branch()
    });
    manager.attach("two", &other, Arc::new(setup.events.clone()));
    drop(slow);
    first.await.unwrap().unwrap();
    assert_eq!(second.await.unwrap().as_deref(), Some("second"));
    {
        let state = manager.inner.state.lock();
        assert!(
            !state.is_writing_back,
            "nothing of the open project was written"
        );
        assert_eq!((&state.team_hash, &state.local_hash), (&None, &None));
    }
    assert_eq!(
        std::fs::read_to_string(other.join(TEAM_FILE)).unwrap(),
        STOPS
    );
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 1);
    let [team, local] = setup.read_both();
    assert!(team.unwrap().contains(r#""defaultBaseBranch": "second""#));
    assert!(local.is_some());
    assert_eq!(
        manager.default_base_branch(),
        None,
        "of the project that is open now"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quit_waits_for_what_was_asked_for_later() {
    let setup = setup_with(STOPS);
    let (manager, project) = (&setup.manager, setup.project.clone());
    let slow = setup.disk.slow.hold();
    let folder = project.clone();
    drop(manager.later(|_| panic!("a mistake in one of them")));
    drop(manager.later(move |manager| manager.set_stop_script(&folder, Some("last"))));
    assert!(!manager.finish_and_detach(Duration::from_millis(50)));
    drop(slow);
    assert!(manager.finish_and_detach(Duration::from_secs(30)));
    let team = setup.read_both()[0].take().unwrap();
    assert!(team.contains(r#""stopScript": "last""#), "{team}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quit_waits_for_the_write_that_a_timer_began() {
    let setup = setup_with(STOPS);
    let manager = &setup.manager;
    manager.attach(PROJECT, &setup.project, Arc::new(setup.events.clone()));
    let slow = setup.disk.slow.hold();
    manager.write_back();
    until_writing(&setup, 1).await;
    assert!(!manager.finish_and_detach(Duration::from_millis(50)));
    drop(slow);
    assert!(manager.finish_and_detach(Duration::from_secs(30)));
    assert_ne!(setup.read_both()[0].as_deref(), Some(STOPS));
}

/// Keeps the work for later waiting until the answer is dropped.
fn hold_later_work(manager: &BoardConfigManager) -> std::sync::mpsc::Sender<()> {
    let (release, released) = std::sync::mpsc::channel::<()>();
    drop(manager.later(move |_| released.recv()));
    release
}

/// The original applies the files before another message can open a project.
#[tokio::test(flavor = "multi_thread")]
async fn an_opened_project_that_was_left_again_keeps_its_files() {
    let setup = setup_with(STOPS);
    let other = setup.project.with_file_name("two");
    std::fs::create_dir_all(&other).unwrap();
    let manager = &setup.manager;
    manager.attach(PROJECT, &setup.project, Arc::new(setup.events.clone()));
    let release = hold_later_work(manager);
    let reconciled = manager.later_but_first(BoardConfigManager::reconcile);
    manager.attach("two", &other, Arc::new(setup.events.clone()));
    drop(release);
    assert_eq!(reconciled.await.unwrap().unwrap(), [""; 0]);
    assert_eq!(setup.read_both(), [Some(STOPS.to_owned()), None]);
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
    assert_eq!(setup.take_told(), [Value::Null; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_message_waits_for_what_goes_before_it_alone() {
    let setup = setup_with(STOPS);
    let manager = &setup.manager;
    let a_moment = Duration::from_millis(50);
    let release = hold_later_work(manager);
    manager.before_next_message().await;
    let waits = tokio::time::timeout(a_moment, manager.caught_up()).await;
    waits.expect_err("some work is left");
    drop(manager.later_but_first(|_| panic!("a mistake in it")));
    let waits = tokio::time::timeout(a_moment, manager.before_next_message()).await;
    waits.expect_err("it is not done yet");
    drop(release);
    manager.before_next_message().await;
    manager.caught_up().await;
    let _release = hold_later_work(manager);
    manager.before_next_message().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_that_another_program_changed_are_read_again_before_the_turn() {
    let setup = setup_with(STOPS);
    let (inner, project) = (&setup.manager.inner, &*setup.project);
    setup
        .manager
        .attach(PROJECT, project, Arc::new(setup.events.clone()));
    setup.until_watched();
    setup.manager.apply_config_on_open().unwrap();
    setup.take_told();
    let ahead = inner.read_ahead(Some(project), false);
    std::fs::write(setup.file("team"), STOPS.replace("before", "after")).unwrap();
    let watches = setup.watches.0.lock().clone();
    for (_, on_change) in watches {
        on_change();
    }
    let heard = async {
        while setup.events.0.lock().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), heard)
        .await
        .unwrap();
    let (text, _) = inner.turn_with(None, ahead, |turn| {
        turn.text_at(&setup.file("team")).unwrap()
    });
    assert!(text.contains("after"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_a_newer_one_overtook_is_left_out() {
    let setup = setup_with(STOPS);
    let (inner, project) = (&setup.manager.inner, &*setup.project);
    let decided = |script: &str| {
        inner.turn(|turn| {
            turn.set_stop_script(project, Some(script)).unwrap();
            std::mem::take(&mut turn.writes)
        })
    };
    let (older, newer) = (decided("older"), decided("newer"));
    assert!(inner.write_out(newer).is_none());
    assert!(inner.write_out(older).is_none());
    let team = setup.read_both()[0].take().unwrap();
    assert!(team.contains(r#""stopScript": "newer""#), "{team}");
}

/// The column is gone by then, so the profiles that could not be written are only reported.
#[tokio::test]
async fn a_full_disk_leaves_the_profiles_and_the_shortcuts_as_they_were() {
    let content = json!({ "version": 1, "columns": [], "profiles": [{
        "id": "fast",
        "columns": { "gone": {} },
    }] })
    .to_string();
    let setup = setup_with(&content);
    let (manager, project) = (&setup.manager, &*setup.project);
    manager.attach(PROJECT, project, Arc::new(setup.events.clone()));
    setup.disk.is_full.store(true, Ordering::Relaxed);
    let gone = DeletedColumn::new("gone", "Gone", []);
    let pruned = manager.prune_deleted_columns(&[gone], Some(project));
    assert_eq!(
        (pruned.removed_entries, pruned.cleared_plan_exit_targets),
        (0, 0)
    );
    assert_eq!(setup.events.take(), [json!(["report", "profile_prune"])]);
    let shortcuts: Vec<ShortcutConfig> = parsed(&json!([{ "label": "Edit", "command": "code ." }]));
    // The original only logs a shortcut that was not written.
    manager.set_shortcuts(&shortcuts, BoardFile::Team).unwrap();
    assert_eq!(setup.read_both()[0].as_deref(), Some(&*content));

    // A file it cannot read is not written over, and the user hears why.
    setup.disk.is_full.store(false, Ordering::Relaxed);
    std::fs::write(setup.file("team"), "{ broken").unwrap();
    manager
        .set_shortcuts(&shortcuts, BoardFile::Team)
        .unwrap_err();
    assert_eq!(setup.read_both()[0].as_deref(), Some("{ broken"));
}

/// An agent reads English, whatever language the user has.
#[tokio::test]
async fn an_agent_that_applies_the_board_file_hears_what_was_wrong_with_it() {
    let setup = setup_with(
        r#"{ "version": 1, "columns": [{ "name": "Planning", "planExitTarget": "Nowhere" }] }"#,
    );
    let applied = setup
        .manager
        .apply_config_for_agent(PROJECT, &setup.project)
        .unwrap();
    assert!(applied.is_applied);
    let warning = r#"planExitTarget references unknown column "Nowhere". Cleared."#;
    assert!(
        applied.warnings.iter().any(|said| said == warning),
        "{:?}",
        applied.warnings
    );
}

#[tokio::test(start_paused = true)]
async fn a_read_of_a_project_that_was_left_applies_nothing_to_the_one_that_is_open() {
    let setup = Setup::new(true, false);
    setup.host.lock().text = Some(STOPS.to_owned());
    let other = setup.project.with_file_name("two");
    std::fs::create_dir_all(&other).unwrap();
    let manager = &setup.manager;
    manager.attach(PROJECT, &setup.project, Arc::new(setup.events.clone()));
    setup.until_watched();
    setup.wait(1).await;
    // The read of the first poll, two seconds on, gets no answer yet.
    setup.host.lock().held_reads += 1;
    setup.wait(2_000).await;
    assert_eq!(setup.host.lock().releases.len(), 1, "a read is under way");

    manager.attach("two", &other, Arc::new(setup.events.clone()));
    setup.take_told();
    for release in std::mem::take(&mut setup.host.lock().releases) {
        release.send(()).unwrap();
    }
    setup.wait(1).await;

    assert_eq!(setup.take_told(), [Value::Null; 0]);
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_host_is_not_polled_while_a_change_made_here_is_written() {
    let setup = Setup::new(true, false);
    setup.host.lock().text = Some(STOPS.to_owned());
    let manager = &setup.manager;
    manager.attach(PROJECT, &setup.project, Arc::new(setup.events.clone()));
    setup.until_watched();
    setup.wait(1).await;
    setup.host.lock().asked.clear();

    manager.inner.state.lock().is_writing_back = true;
    setup.wait(2_000).await;
    assert_eq!(setup.host.lock().asked, [Value::Null; 0]);

    manager.inner.state.lock().is_writing_back = false;
    setup.wait(2_000).await;
    let asked = std::mem::take(&mut setup.host.lock().asked);
    // Nobody applied the file yet, so the poll may go on to write it.
    let asked: Vec<_> = asked
        .into_iter()
        .filter(|entry| entry[0] == "read")
        .collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
}

/// A board file after a pull: with a column that the database has not seen.
const PULLED: &str =
    r#"{ "version": 1, "columns": [{ "id": "pulled-column", "name": "Pulled" }] }"#;

fn has_pulled_column(setup: &Setup) -> bool {
    let connection = setup.databases.project(PROJECT).unwrap();
    let sql = "SELECT COUNT(*) FROM swimlanes WHERE name = 'Pulled'";
    let count: u32 = connection.query_row(sql, [], |row| row.get(0)).unwrap();
    count == 1
}

async fn catch_up(setup: &Setup) -> Result<(), RepositoryError> {
    let manager = &setup.manager;
    manager.catch_up_with_files(PROJECT, &setup.project).await
}

#[tokio::test]
async fn what_a_pull_brought_to_a_project_that_is_not_open_is_taken_over() {
    let setup = setup_with(PULLED);
    catch_up(&setup).await.unwrap();
    assert!(has_pulled_column(&setup));
    let why = setup
        .manager
        .write_back_for_project(PROJECT, &setup.project);
    assert_eq!(why, None);
    assert!(setup.read_both()[0].as_ref().unwrap().contains("Pulled"));
}

/// Its watchers ask the user about a change, if they want to be asked.
#[tokio::test]
async fn the_open_project_does_not_take_over_its_file_for_an_agent() {
    let setup = setup_with(PULLED);
    let manager = &setup.manager;
    manager.attach(PROJECT, &setup.project, Arc::new(setup.events.clone()));
    setup.until_watched();
    catch_up(&setup).await.unwrap();
    assert!(!has_pulled_column(&setup));
}

#[tokio::test]
async fn an_app_that_keeps_nothing_takes_over_no_board_file() {
    let setup = Setup::new(false, true);
    std::fs::write(setup.file("team"), PULLED).unwrap();
    catch_up(&setup).await.unwrap();
    assert!(!has_pulled_column(&setup));
}

/// The write leaves such a file alone, and says why.
#[tokio::test]
async fn a_board_file_that_cannot_be_read_stops_no_agent() {
    let setup = setup_with("{ broken");
    catch_up(&setup).await.unwrap();
    let why = setup
        .manager
        .write_back_for_project(PROJECT, &setup.project);
    assert!(why.is_some());
    assert_eq!(setup.read_both()[0].as_deref(), Some("{ broken"));
}

#[tokio::test(start_paused = true)]
async fn a_pull_on_a_host_is_read_from_the_host() {
    let setup = Setup::new(true, false);
    setup.host.lock().text = Some(PULLED.to_owned());
    catch_up(&setup).await.unwrap();
    assert!(has_pulled_column(&setup));
    assert_eq!(setup.host.lock().asked.len(), 1);
}

/// Else no agent could change a board while its host is down. The edit goes to the host when it answers again.
#[tokio::test(start_paused = true)]
async fn a_host_that_does_not_answer_stops_no_agent() {
    let setup = Setup::new(true, false);
    {
        let mut host = setup.host.lock();
        host.text = Some(PULLED.to_owned());
        host.answers = "nothing".to_owned();
    }
    catch_up(&setup).await.unwrap();
    assert!(!has_pulled_column(&setup));
    assert_eq!(setup.host.lock().asked.len(), 1);
}

/// The host still has the text from before the edit, and that would undo it.
#[tokio::test(start_paused = true)]
async fn an_edit_that_did_not_reach_the_host_is_not_undone() {
    let setup = Setup::new(true, false);
    setup.host.lock().text = Some(PULLED.to_owned());
    let manager = &setup.manager;
    manager.remember_host_team_file(&setup.project, Some(PULLED.to_owned()));
    manager.inner.turn(|turn| {
        turn.host_file(&setup.project).unwrap().has_unsaved_edit = true;
    });
    catch_up(&setup).await.unwrap();
    assert!(!has_pulled_column(&setup));
}

#[tokio::test(start_paused = true)]
async fn a_project_that_is_opened_while_its_host_answers_is_left_alone() {
    let setup = Setup::new(true, false);
    {
        let mut host = setup.host.lock();
        host.text = Some(PULLED.to_owned());
        host.held_reads = 1;
    }
    let opens = async {
        while setup.host.lock().releases.is_empty() {
            setup.wait(1).await;
        }
        let window = Arc::new(setup.events.clone());
        setup.manager.attach(PROJECT, &setup.project, window);
        setup.until_watched();
        let release = setup.host.lock().releases.remove(0);
        release.send(()).unwrap();
    };
    let (caught_up, ()) = tokio::join!(catch_up(&setup), opens);
    caught_up.unwrap();
    assert!(!has_pulled_column(&setup));
}

/// Without an answer nobody knows what is in the file, and the change that follows would write over it.
#[tokio::test]
async fn a_look_at_the_board_file_that_broke_is_an_error() {
    let setup = setup_with(PULLED);
    setup.host.lock().answers = "breaks".to_owned();
    let why = catch_up(&setup).await.unwrap_err();
    assert!(matches!(why, RepositoryError::Failed(_)), "{why}");
    assert_eq!(setup.read_both()[0].as_deref(), Some(PULLED));
}

/// The write after the change would take away what the database did not take over.
#[tokio::test]
async fn a_database_that_fails_while_the_board_file_is_taken_over_is_an_error() {
    let setup = setup_with(PULLED);
    let full = "CREATE TRIGGER full BEFORE INSERT ON swimlanes \
                BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;";
    let connection = setup.databases.project(PROJECT).unwrap();
    connection.execute_batch(full).unwrap();
    drop(connection);
    let why = catch_up(&setup).await.unwrap_err();
    assert!(why.to_string().contains("the disk is full"), "{why}");
}

/// A project on a host would be taken for one on this computer, and its file there read by nobody.
#[tokio::test]
async fn a_project_of_which_nobody_can_say_where_it_is_is_not_changed() {
    let setup = setup_with(PULLED);
    setup.host.lock().answers = "no projects".to_owned();
    let why = catch_up(&setup).await.unwrap_err();
    assert_eq!(why.to_string(), "the database is locked");
    assert!(!has_pulled_column(&setup));
}
