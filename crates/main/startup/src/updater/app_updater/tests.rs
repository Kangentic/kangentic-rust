//! Plays runs of the app that were recorded from the original.

use super::*;
use crate::testing::{ManualClock, QueuedTasks};
use kangentic_agent_common::utility_process::off_main_exec::ExecFailure;
use kangentic_analytics::analytics::caught::Facts;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// With the names of each object in order.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let members: BTreeMap<String, Value> = members.into_iter().collect();
            let members = members
                .into_iter()
                .map(|(name, value)| (name, sorted(value)));
            Value::Object(members.collect())
        }
        Value::Array(values) => values.into_iter().map(sorted).collect(),
        other => other,
    }
}

fn caught(failure: &Value) -> Caught {
    let error: CaughtError = serde_json::from_value(failure.clone()).unwrap();
    let facts = Facts {
        error,
        ..Facts::default()
    };
    Caught::new(facts, None)
}

fn described(error: &Caught) -> Value {
    let error = error.error();
    // Only a stack the recording made up is the same everywhere.
    let stack = error
        .stack
        .as_ref()
        .filter(|stack| stack.contains("at recorded"));
    json!([error.name, error.message, error.code, stack])
}

type Settling<T> = RefCell<VecDeque<oneshot::Sender<T>>>;

/// Who hears of the agents, while somebody does.
type Listener = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// The engine, the computer and the agents.
struct World {
    files: BTreeMap<String, String>,
    /// The user may not write the folder the app is in.
    is_locked: bool,
    calls: RefCell<Vec<Value>>,
    checks: Settling<Result<(), String>>,
    downloads: Settling<Result<(), String>>,
    programs: Settling<Result<ExecOutput, ExecError>>,
    home: RefCell<Option<Home>>,
    /// The version that is unpacked.
    unpacks_now: RefCell<String>,
    unpacks: Settling<Result<Unpacked, Caught>>,
    installs_on_quit: Cell<bool>,
    web: RefCell<Value>,
    working: Cell<usize>,
    is_enabled: Cell<bool>,
    on_change: Listener,
}

fn waits<T: 'static>(pending: &Settling<T>) -> LocalBoxFuture<'static, T> {
    let (end, ended) = oneshot::channel();
    pending.borrow_mut().push_back(end);
    Box::pin(async {
        match ended.await {
            Ok(value) => value,
            Err(_) => std::future::pending().await,
        }
    })
}

fn end<T>(pending: &Settling<T>, value: T) {
    let end = pending.borrow_mut().pop_front().unwrap();
    assert!(end.send(value).is_ok());
}

impl UpdateEngine for World {
    fn check_for_updates(&self) -> LocalBoxFuture<'static, Result<(), String>> {
        self.calls.borrow_mut().push(json!("check"));
        waits(&self.checks)
    }

    fn download_update(&self) -> LocalBoxFuture<'static, Result<(), String>> {
        self.calls.borrow_mut().push(json!("download"));
        waits(&self.downloads)
    }

    fn set_installs_on_quit(&self, installs: bool) {
        self.installs_on_quit.set(installs);
    }

    fn quit_and_install(&self) {
        self.calls
            .borrow_mut()
            .push(json!(["install", [true, true]]));
    }

    fn download_for_home(&self, is_for_home: bool) {
        let package = if is_for_home { "deb" } else { "rpm" };
        self.calls.borrow_mut().push(json!(["package", package]));
    }

    fn start_again(&self) {
        self.calls.borrow_mut().push(json!("start-again"));
    }
}

/// What the recording tells of the versions in the home folder.
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Home {
    is_rpm: bool,
    unpacked: BTreeSet<String>,
    /// For the package manager.
    left: BTreeSet<String>,
}

impl World {
    fn home(&self) -> std::cell::RefMut<'_, Home> {
        std::cell::RefMut::map(self.home.borrow_mut(), |home| home.as_mut().unwrap())
    }
}

/// Keeps the versions in memory, as the recording does.
impl HomeUpdates for World {
    fn note_auto_update(&self, is_enabled: bool) {
        self.calls
            .borrow_mut()
            .push(json!(["auto-update", is_enabled]));
    }

    fn package_folder(&self) -> String {
        "/usr/lib/App/resources".to_owned()
    }

    fn is_rpm(&self) -> bool {
        self.home().is_rpm
    }

    fn can_install(&self, version: &str) -> bool {
        !self.home().left.contains(version)
    }

    fn has_version_for_package_manager(&self) -> bool {
        !self.home().left.is_empty()
    }

    fn is_installed(&self, version: &str) -> bool {
        let home = self.home();
        home.unpacked.contains(version) && !home.left.contains(version)
    }

    fn install(
        &self,
        version: &str,
        deb: &str,
    ) -> LocalBoxFuture<'static, Result<Unpacked, Caught>> {
        self.calls
            .borrow_mut()
            .push(json!(["unpack", version, deb]));
        self.unpacks_now.replace(version.to_owned());
        waits(&self.unpacks)
    }

    fn leave_to_package_manager(&self, version: &str) {
        self.calls.borrow_mut().push(json!(["leave", version]));
        self.home().left.insert(version.to_owned());
    }

    fn select(&self, version: &str) {
        self.calls.borrow_mut().push(json!(["select", version]));
    }
}

/// How an unpack ended, from a step of the recording.
fn unpack_end(world: &World, value: &Value) -> Result<Unpacked, Caught> {
    if let Some(failure) = value.get("fails") {
        let facts = Facts {
            killed: value["killed"].as_bool(),
            signal: value["signal"].as_str().map(str::to_owned),
            ..caught(failure).facts().clone()
        };
        return Err(Caught::new(facts, None));
    }
    Ok(match value.as_str().unwrap() {
        "ready" => {
            let version = world.unpacks_now.borrow().clone();
            world.home().unpacked.insert(version);
            Unpacked::Ready
        }
        "needs_base" => Unpacked::NeedsPackage,
        "unsupported_system" => Unpacked::UnsupportedSystem,
        other => panic!("the recording has an end {other}"),
    })
}

impl World {
    fn path(path: &str) -> String {
        path.replace('\\', "/")
    }
}

impl UpdaterOutside for World {
    fn fetch_json(&self, url: &str) -> LocalBoxFuture<'static, Result<JsonAnswer, Caught>> {
        self.calls
            .borrow_mut()
            .push(json!(["fetch", url, RELEASE_HISTORY_HEADERS]));
        let web = self.web.borrow();
        let answer = if let Some(failure) = web.get("fails") {
            Err(caught(failure))
        } else if let Some(status) = web.get("status") {
            Ok(JsonAnswer::Status(
                u16::try_from(status.as_u64().unwrap()).unwrap(),
            ))
        } else {
            Ok(JsonAnswer::Json(web["json"].clone()))
        };
        Box::pin(std::future::ready(answer))
    }

    fn run_program(
        &self,
        file: &'static str,
        arguments: Vec<String>,
        options: ExecOptions,
    ) -> LocalBoxFuture<'static, Result<ExecOutput, ExecError>> {
        let timeout = u64::try_from(options.timeout.unwrap().as_millis()).unwrap();
        self.calls
            .borrow_mut()
            .push(json!(["run", file, arguments, timeout]));
        waits(&self.programs)
    }

    fn exists(&self, path: &str) -> bool {
        self.is_file(path)
    }

    fn is_file(&self, path: &str) -> bool {
        self.files.contains_key(&Self::path(path))
    }

    fn folder_entries(&self, path: &str) -> Option<Vec<String>> {
        let folder = format!("{}/", Self::path(path));
        let below = self
            .files
            .keys()
            .filter_map(|file| file.strip_prefix(&folder));
        let mut entries: Vec<String> = below
            .filter_map(|file| file.split('/').next())
            .map(str::to_owned)
            .collect();
        entries.dedup();
        (!entries.is_empty()).then_some(entries)
    }

    fn read_text(&self, path: &str) -> Option<String> {
        self.files.get(&Self::path(path)).cloned()
    }

    fn can_write(&self, folder: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(std::future::ready(
            !self.is_locked && self.folder_entries(folder).is_some(),
        ))
    }
}

impl InstallRecord for World {
    fn patch(&self, change: &UpdateInstallRecord) -> bool {
        let mut told = serde_json::Map::new();
        if let Some(version) = &change.downloaded_version {
            told.insert("downloadedVersion".to_owned(), json!(version));
        }
        if let Some(trigger) = &change.trigger {
            told.insert("trigger".to_owned(), sorted(json!(trigger)));
        }
        self.calls.borrow_mut().push(json!(["record", told]));
        true
    }
}

struct Subscription(Listener);

impl Drop for Subscription {
    fn drop(&mut self) {
        self.0.take();
    }
}

impl AgentActivitySource for World {
    fn count_working(&self) -> usize {
        self.working.get()
    }

    fn subscribe(&self, on_change: Rc<dyn Fn()>) -> Box<dyn Any> {
        self.on_change.replace(Some(on_change));
        Box::new(Subscription(self.on_change.clone()))
    }
}

struct Window {
    name: &'static str,
    is_destroyed: Cell<bool>,
    sent: Rc<RefCell<Vec<Value>>>,
}

impl MessageTarget for Window {
    fn is_destroyed(&self) -> bool {
        self.is_destroyed.get()
    }

    fn send(&self, channel: &str, values: &[Value]) {
        let [value] = values else {
            panic!("a status is one value")
        };
        self.sent
            .borrow_mut()
            .push(json!([self.name, channel, sorted(value.clone())]));
    }
}

#[derive(Default)]
struct Told {
    is_ending: AtomicBool,
    tracked: Mutex<Vec<Value>>,
    reports: Mutex<Vec<Value>>,
}

fn taken(values: &Mutex<Vec<Value>>) -> Vec<Value> {
    std::mem::take(&mut *values.lock().unwrap())
}

impl UsageEvents for Told {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        self.tracked.lock().unwrap().push(json!([name, props]));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl ErrorReports for Told {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        assert!(details.contexts.is_empty());
        let tags = sorted(json!(details.tags));
        let level = match details.level {
            ReportLevel::Error => None,
            ReportLevel::Warning => Some("warning"),
        };
        let report = json!([described(error), tags, details.fingerprint, level]);
        self.reports.lock().unwrap().push(report);
        true
    }

    fn is_shutting_down(&self) -> bool {
        self.is_ending.load(Ordering::Relaxed)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    version: String,
    unpackaged: bool,
    no_deps: bool,
    auto_update: bool,
    locked: bool,
    home: Option<Home>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: "0.74.0".to_owned(),
            unpackaged: false,
            no_deps: false,
            auto_update: true,
            locked: false,
            home: None,
        }
    }
}

/// How a program ended, from a step of the recording.
fn program_end(value: &Value) -> Result<ExecOutput, ExecError> {
    let text = |name: &str| value[name].as_str().unwrap_or_default().to_owned();
    let Some(failure) = value.get("fails") else {
        return Ok(ExecOutput {
            stdout: text("stdout"),
            stderr: text("stderr"),
        });
    };
    Err(ExecError::Failed(Box::new(ExecFailure {
        message: failure["message"].as_str().unwrap().to_owned(),
        code: value["code"].as_str().map(str::to_owned),
        exit_code: value["code"].as_i64(),
        killed: value["killed"] == true,
        signal: value["signal"].as_str().map(str::to_owned),
        stdout: String::new(),
        stderr: text("stderr"),
        cmd: None,
    })))
}

fn event(name: &str, value: &Value) -> UpdateEvent {
    let text = |name: &str| value[name].as_str().map(str::to_owned);
    match name {
        "checking-for-update" => UpdateEvent::Checking,
        "update-not-available" => UpdateEvent::NotAvailable,
        "update-available" => UpdateEvent::Available {
            version: text("version").unwrap(),
            release_notes: serde_json::from_value(value["releaseNotes"].clone()).unwrap(),
            release_date: text("releaseDate"),
        },
        "update-downloaded" => UpdateEvent::Downloaded {
            version: text("version").unwrap(),
            file: text("downloadedFile"),
            release_notes: serde_json::from_value(value["releaseNotes"].clone()).unwrap(),
            release_date: text("releaseDate"),
        },
        "unpacked" => UpdateEvent::Unpacked,
        "error" => UpdateEvent::Error(caught(value)),
        other => panic!("the recording has a step {other}"),
    }
}

/// `2026-08-01T10:00:00.000Z`
const NOW_MS: i64 = 1_785_578_400_000;

#[derive(Clone)]
struct Run {
    world: Rc<World>,
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    tasks: Rc<QueuedTasks>,
    told: Arc<Told>,
    updater: Rc<Updater>,
    setting: Rc<AutoUpdateSetting>,
    first: Rc<Window>,
    sent: Rc<RefCell<Vec<Value>>>,
    answers: Rc<RefCell<Vec<Value>>>,
}

impl Run {
    fn answers_with(&self, answer: impl Future<Output = Value> + 'static) {
        let answers = self.answers.clone();
        self.tasks.spawn(Box::pin(async move {
            let answer = answer.await;
            answers.borrow_mut().push(answer);
        }));
    }

    fn answers_null(&self) {
        self.answers.borrow_mut().push(Value::Null);
    }

    fn step(&self, action: &str, value: &Value) {
        let Self { world, updater, .. } = self;
        let ended = || match value.get("fails") {
            None => Ok(()),
            Some(failure) => Err(failure["message"].as_str().unwrap().to_owned()),
        };
        let check = |reason| {
            let check = updater.request_check(reason);
            self.answers_with(check.map(|()| Value::Null));
        };
        match action {
            "init" => updater.init(self.first.clone(), &self.setting),
            "rebuild" => updater.update_window(Rc::new(Window {
                name: "second",
                is_destroyed: Cell::new(false),
                sent: self.sent.clone(),
            })),
            "destroy" => self.first.is_destroyed.set(true),
            "stop" => updater.stop_timers(),
            "ask" => check(CheckReason::from_page(value)),
            "wake" => check(CheckReason::Wake),
            "install" => {
                let answer = updater.request_restart();
                self.answers.borrow_mut().push(json!(answer));
            }
            "quit" => {
                let code = i32::try_from(value.as_i64().unwrap()).unwrap();
                updater.note_install_on_quit(code);
            }
            "ending" => self.told.is_ending.store(value == true, Ordering::Relaxed),
            "cancel" => {
                updater.cancel_restart();
                self.answers_null();
            }
            "history" => {
                let history = updater.release_history();
                self.answers_with(history.map(|history| sorted(json!(history))));
            }
            "pending" => {
                let installs = updater.quit_and_install_if_pending();
                self.answers.borrow_mut().push(json!(installs));
            }
            "setting" => {
                world.is_enabled.set(value == true);
                self.setting.apply(value == true);
            }
            "web" => {
                world.web.replace(value.clone());
            }
            "working" => {
                world
                    .working
                    .set(serde_json::from_value(value.clone()).unwrap());
                let on_change = world.on_change.borrow().clone();
                if let Some(on_change) = on_change {
                    on_change();
                }
            }
            "check-ends" => end(&world.checks, ended()),
            "download-ends" => end(&world.downloads, ended()),
            "unpack-ends" => end(&world.unpacks, unpack_end(world, value)),
            "program-ends" => end(&world.programs, program_end(value)),
            "pass" => {
                let mut left = value.as_u64().unwrap();
                loop {
                    let part = left.min(5000);
                    self.tasks.run();
                    self.clock.pass(&self.timers, part);
                    self.tasks.run();
                    left -= part;
                    if left == 0 {
                        break;
                    }
                }
            }
            other => updater.on_event(event(other, value)),
        }
        self.tasks.run();
    }
}

/// An updater of a build with these settings, and the world around it.
fn updater_of(
    platform: Platform,
    resources: &str,
    executable: &str,
    settings: Settings,
    files: BTreeMap<String, String>,
) -> (Run, Arc<Told>, Arc<QuitCause>) {
    let world = Rc::new(World {
        files,
        is_locked: settings.locked,
        calls: RefCell::default(),
        checks: RefCell::default(),
        downloads: RefCell::default(),
        programs: RefCell::default(),
        home: RefCell::new(settings.home.clone()),
        unpacks_now: RefCell::default(),
        unpacks: RefCell::default(),
        installs_on_quit: Cell::new(true),
        web: RefCell::new(json!({ "status": 500 })),
        working: Cell::default(),
        is_enabled: Cell::new(settings.auto_update),
        on_change: Rc::default(),
    });
    let clock = ManualClock::at(NOW_MS);
    let timers = Rc::new(Timers::new(clock.clone()));
    let tasks = Rc::new(QueuedTasks::default());
    let told = Arc::new(Told::default());
    let quit_cause = Arc::new(QuitCause::default());
    let is_enabled = {
        let world = world.clone();
        move || world.is_enabled.get()
    };
    let deps = UpdaterDeps {
        is_auto_update_enabled: Box::new(is_enabled),
        agents: world.clone(),
    };
    let parts = UpdaterParts {
        settings: UpdaterSettings {
            is_packaged: !settings.unpackaged,
            version: settings.version,
            platform,
            resources_path: resources.to_owned(),
            executable: executable.to_owned(),
            apple_team: "AF8KY83RAF",
        },
        engine: world.clone(),
        outside: world.clone(),
        record: world.clone(),
        home: settings.home.map(|_| world.clone() as Rc<dyn HomeUpdates>),
        timers: timers.clone(),
        tasks: tasks.clone(),
        quit_cause: quit_cause.clone(),
        usage: told.clone(),
        reports: told.clone(),
    };
    let sent = Rc::new(RefCell::default());
    let run = Run {
        updater: Updater::new(parts, (!settings.no_deps).then_some(deps)),
        first: Rc::new(Window {
            name: "first",
            is_destroyed: Cell::new(false),
            sent: Rc::clone(&sent),
        }),
        world,
        told: told.clone(),
        clock,
        timers,
        tasks,
        setting: Rc::default(),
        sent,
        answers: Rc::default(),
    };
    (run, told, quit_cause)
}

fn play(platform: Platform, recording: &str) {
    let (resources, executable) = match platform {
        Platform::Windows => (r"C:\App\resources", r"C:\App\App.exe"),
        Platform::MacOs => (
            "/Applications/App.app/Contents/Resources",
            "/Applications/App.app/Contents/MacOS/App",
        ),
        _ => ("/opt/App/resources", "/opt/App/app"),
    };
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let settings: Settings = case.argument(0);
        let (run, told, quit_cause) = updater_of(
            platform,
            resources,
            executable,
            settings,
            case.files().clone(),
        );
        let mut seen = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(1) {
            let nothing = Value::Null;
            run.step(step[0].as_str().unwrap(), step.get(1).unwrap_or(&nothing));
            seen.push(json!({
                "calls": run.world.calls.take(),
                "sent": run.sent.take(),
                "tracked": taken(&told.tracked),
                "reports": taken(&told.reports),
                "answers": run.answers.take(),
                "status": sorted(json!(run.updater.status())),
                "installsOnQuit": run.world.installs_on_quit.get(),
                "quitBy": quit_cause.noted().as_str(),
            }));
        }
        case.assert_returns(&seen);
    }
}

/// What the desktop app does since it installs an update only while it is closed, while it opens, or at a click.
#[test]
fn does_on_windows_what_the_original_does() {
    play(Platform::Windows, "newer/updater-win32");
}

#[test]
fn does_on_macos_what_the_original_does() {
    play(Platform::MacOs, "newer/updater-darwin");
}

#[test]
fn does_on_linux_what_the_original_does() {
    play(Platform::Linux, "newer/updater-linux");
}

/// The package can start versions from the home folder. Each opening through the package is one call here.
#[test]
fn does_with_a_home_folder_what_the_original_does() {
    play(Platform::Linux, "newer/updater-linux-home");
}

#[test]
fn reads_the_list_of_pacman_as_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "pacman-files") {
        case.assert_returns(&pacman_files_list_directory(
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        ));
    }
}

#[test]
fn each_reason_of_a_check_has_the_word_of_the_original() {
    for (reason, word) in [
        (CheckReason::Schedule, "schedule"),
        (CheckReason::Wake, "wake"),
        (CheckReason::Network, "network"),
        (CheckReason::Manual, "manual"),
    ] {
        assert_eq!(reason.as_str(), word);
    }
}

/// A build that does not update itself has no install to plan for the quit.
#[test]
fn the_setting_changes_nothing_in_a_build_that_does_not_update() {
    let settings = Settings {
        unpackaged: true,
        ..Settings::default()
    };
    let (run, _, _) = updater_of(
        Platform::Windows,
        r"C:\App\resources",
        r"C:\App\App.exe",
        settings,
        Default::default(),
    );
    run.updater.init(run.first.clone(), &run.setting);
    run.updater.follow_auto_update_setting(false);
    assert!(run.world.installs_on_quit.get());
}
