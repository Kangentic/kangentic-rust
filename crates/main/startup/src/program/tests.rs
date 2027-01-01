//! Whole runs of the program that were recorded from the original, and the branches that only a build for developers has.

use std::cell::Cell;
use std::sync::Mutex;

use futures_util::FutureExt as _;
use futures_util::future::ready;
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::ReportDetails;
use kangentic_analytics::analytics::run_uptime::{PreviousRun, QuitBy, RecordedExit, RunExit};
use kangentic_analytics::js::iso_time;
use kangentic_config::databases::OpenStep;
use kangentic_database::DatabaseKind;
use kangentic_devtools::server::app::NativeMenuKind;
use kangentic_diagnostics::crashes::crash_capture::MainFailure;
use kangentic_diagnostics::gpu::gpu_health::{
    FeatureStatus, GpuEscalationRecord, read_pending_gpu_escalation,
};
use kangentic_pop_out::{MessageTarget, Rect, SavedBounds};
use kangentic_port_fixtures::load;
use kangentic_shared_types::{CrashNoticeKind, Project};
use serde::Deserialize;

use super::*;
use crate::quit::routes::QuitAnswer;
use crate::shell_env::ShellEnv;
use crate::testing::{ManualClock, QueuedTasks, recorded_outputs};
use crate::windows::MessageBox;

/// 2026-12-23T09:08:07.654Z, after every record of a graphics card but the one of the year 2999.
const NOW: i64 = 1_798_016_887_654;

/// How the app around the program is, as the recorder describes it.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct World {
    throws: Vec<String>,
    config: Values,
    last_opened: Option<Value>,
    bounds: Option<Value>,
    packaged: bool,
    tools: String,
    database: Option<String>,
    gpu: Option<Value>,
    uptime: Values,
    first_run: bool,
    counts: Option<Value>,
    previous_run: Option<Value>,
    engaged: bool,
    refuses_save: bool,
    kills: usize,
    test: bool,
    gpu_info_hangs: bool,
    reports_errors: bool,
    never_registers: bool,
    fires_while_made: bool,
    dialog_fails: bool,
    no_project: bool,
}

/// What the program did, in order.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<Value>>>);

impl Notes {
    fn add(&self, note: Value) {
        self.0.lock().unwrap().push(note);
    }

    fn take(&self) -> Vec<Value> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl UsageEvents for Notes {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        self.add(json!(["trackEvent", name, props]));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl ErrorReports for Notes {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let message = error.to_string();
        self.add(json!([
            "reportHandledError",
            message,
            details.tags,
            details.contexts,
            details.fingerprint
        ]));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn project(path: &str) -> Project {
    Project {
        id: "p".to_owned(),
        name: String::new(),
        path: path.to_owned(),
        github_url: None,
        default_agent: String::new(),
        default_model: None,
        default_effort: None,
        group_id: None,
        position: Number::from(0_u32),
        remote: None,
        last_opened: String::new(),
        created_at: String::new(),
    }
}

/// What the recorder's stand-in for a project has.
fn as_recorded(value: &Value) -> Value {
    match value.get("path") {
        Some(path) => json!({ "id": value["id"], "path": path }),
        None => value.clone(),
    }
}

struct FakeWindow {
    id: u32,
    notes: Notes,
    fails_to_load: Cell<bool>,
    destroyed: Cell<bool>,
    minimized: Cell<bool>,
    maximized: Cell<bool>,
    visible: Cell<bool>,
}

impl FakeWindow {
    fn set(&self, changes: &Value) {
        for (name, state) in [
            ("destroyed", &self.destroyed),
            ("minimized", &self.minimized),
            ("maximized", &self.maximized),
            ("visible", &self.visible),
        ] {
            if let Some(value) = changes[name].as_bool() {
                state.set(value);
            }
        }
    }
}

impl MessageTarget for FakeWindow {
    fn is_destroyed(&self) -> bool {
        self.destroyed.get()
    }

    fn send(&self, channel: &str, args: &[Value]) {
        let mut note = vec![json!("send"), json!(self.id), json!(channel)];
        note.extend(args.iter().map(as_recorded));
        self.notes.add(Value::Array(note));
    }
}

impl MainWindow for FakeWindow {
    fn web_contents_id(&self) -> u32 {
        self.id
    }
    fn is_minimized(&self) -> bool {
        self.minimized.get()
    }
    fn is_maximized(&self) -> bool {
        self.maximized.get()
    }
    fn is_visible(&self) -> bool {
        self.visible.get()
    }
    fn bounds(&self) -> Rect {
        Rect {
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
        }
    }
    fn set_icon(&self) {
        self.notes.add(json!("setIcon"));
    }
    fn set_title(&self, title: &str) {
        self.notes.add(json!(["setTitle", title]));
    }
    fn show(&self) {
        self.visible.set(true);
        self.notes.add(json!("show"));
    }
    fn show_minimized_inactive(&self) {
        self.minimized.set(true);
        self.notes.add(json!("showMinimizedInactive"));
    }
    fn focus(&self) {
        self.notes.add(json!("focus"));
    }
    fn restore(&self) {
        self.notes.add(json!("restore"));
    }
    fn maximize(&self) {
        self.notes.add(json!("maximize"));
    }
    fn toggle_dev_tools(&self) {
        self.notes.add(json!("toggleDevTools"));
    }
    fn load_page(&self) -> Result<(), StepError> {
        self.notes.add(json!("loadPage"));
        if self.fails_to_load.get() {
            return Err("loadPage failed".into());
        }
        Ok(())
    }
}

struct FakeApp {
    world: World,
    platform: Platform,
    notes: Notes,
    registered: Cell<bool>,
    /// The one that was made last, also when it is gone.
    window: RefCell<Option<(Rc<FakeWindow>, WindowEvents)>>,
    open_windows: Cell<usize>,
    made_windows: Cell<u32>,
    failsafe: RefCell<Option<Box<dyn FnOnce()>>>,
    pop_outs: RefCell<Option<PopOutHooks>>,
    /// What the clean-up ends.
    kills: Cell<usize>,
    /// Work that goes on until its sender ends it. Any other is over at once.
    held: RefCell<Option<(Work, oneshot::Receiver<()>)>>,
    made_clones: Cell<usize>,
    is_the_second: Cell<bool>,
    crash_notice: Cell<bool>,
}

impl FakeApp {
    fn new(world: World, platform: Platform) -> Rc<Self> {
        Rc::new(Self {
            kills: Cell::new(world.kills),
            world,
            platform,
            notes: Notes::default(),
            registered: Cell::default(),
            window: RefCell::default(),
            open_windows: Cell::default(),
            made_windows: Cell::default(),
            failsafe: RefCell::default(),
            pop_outs: RefCell::default(),
            held: RefCell::default(),
            made_clones: Cell::default(),
            is_the_second: Cell::default(),
            crash_notice: Cell::new(true),
        })
    }

    fn does(&self, name: &str, note: Value) -> Result<(), StepError> {
        self.notes.add(note);
        if self.world.throws.iter().any(|failing| failing == name) {
            return Err(format!("{name} failed").into());
        }
        Ok(())
    }

    fn step(&self, name: &str) -> Result<(), StepError> {
        self.does(name, json!(name))
    }

    /// Two notes of one call of the program.
    fn note_all(&self, notes: impl IntoIterator<Item = Value>) {
        for note in notes {
            self.notes.add(note);
        }
    }
}

fn soon<T: 'static>(answer: Result<T, StepError>) -> Later<T> {
    Box::pin(ready(answer))
}

impl ProgramApp for FakeApp {
    fn run(&self, _: &Rc<Program>, step: Step) -> Result<(), StepError> {
        let name = step.name();
        match step {
            // The recorder does not note these.
            Step::SetAppId => Ok(()),
            Step::InitLanguage => {
                let language = self.world.config.get("displayLanguage");
                self.does(name, json!([name, language]))
            }
            Step::SetToolRelay => {
                let server = json!({ "baseUrl": "http://127.0.0.1:1", "token": "token" });
                let server = (self.world.tools != "fails").then_some(server);
                self.does(name, json!([name, server]))
            }
            Step::CheckForUpdatesAfterWake => self.does(name, json!([name, "wake"])),
            _ => self.step(name),
        }
    }

    fn run_with_window(
        &self,
        _: &Rc<Program>,
        step: WindowStep,
        _: &Rc<dyn MainWindow>,
    ) -> Result<(), StepError> {
        match step {
            WindowStep::MirrorConsole | WindowStep::ApplyDevTaskbarIdentity => Ok(()),
            WindowStep::RegisterMessages => {
                self.step(step.name())?;
                self.registered.set(!self.world.never_registers);
                Ok(())
            }
            _ => self.step(step.name()),
        }
    }

    fn begin(&self, _: &Rc<Program>, work: Work) -> LocalBoxFuture<'static, Result<(), Caught>> {
        let done = self.step(work.name());
        if let Some((_, ends)) = self.held.borrow_mut().take_if(|(held, _)| *held == work) {
            let notes = self.notes.clone();
            return Box::pin(async move {
                let _ = ends.await;
                notes.add(json!(["ended", work.name()]));
                Ok(())
            });
        }
        Box::pin(ready(
            done.map_err(|error| Caught::named("Error", &error.to_string())),
        ))
    }

    fn settings(&self) -> Arc<Values> {
        Arc::new(self.world.config.clone())
    }

    fn save_settings(&self, changes: &Values) -> bool {
        self.notes.add(json!(["config.save", changes]));
        !self.world.refuses_save
    }

    fn peek_previous_run(&self) -> Option<PreviousRun> {
        self.notes.add(json!("peekPreviousRun"));
        previous_run(&self.world)
    }

    fn init_error_reporting(&self, _: Option<&PreviousRun>) {
        self.notes.add(json!("initErrorReporting"));
    }

    fn append_switch(&self, name: &str) {
        self.notes.add(json!(["appendSwitch", name]));
    }

    fn set_browser_data_folder(&self, folder: &str) {
        self.notes.add(json!(["setPath", "userData", folder]));
    }

    fn request_single_instance_lock(&self) -> bool {
        self.notes.add(json!("requestSingleInstanceLock"));
        !self.is_the_second.get()
    }

    fn restore_shell_env(&self) -> Later<ShellEnv> {
        soon(self.step("restoreShellEnv").map(|()| ShellEnv::default()))
    }

    fn adopt_shell_env(&self, _: ShellEnv) -> Result<(), StepError> {
        self.step("adoptShellHomeVariables")
    }

    fn ensure_global_database_readable(&self) -> Later<()> {
        self.notes.add(json!("ensureGlobalDbReadable"));
        soon(match self.world.database {
            Some(_) => Err("file is not a database".into()),
            None => Ok(()),
        })
    }

    fn start_tool_server(&self, _: &Rc<Program>, address: ToolServerAddress) -> Later<()> {
        let mut noted = json!({ "bindAddress": address.bind_address });
        if let Some(host) = address.callback_host {
            noted["callbackHost"] = json!(host);
        }
        self.notes.add(json!(["startMcpHttpServer", noted]));
        soon(if self.world.tools == "fails" {
            Err("listen EADDRINUSE".into())
        } else {
            Ok(())
        })
    }

    fn tool_server_failed(&self, error: &StepError) {
        let message = error.to_string();
        self.note_all([
            json!(["recordMcpServerStartFailure", message]),
            json!(["report", "mcp_server_start", message]),
        ]);
    }

    fn track_update_outcome(&self, version: &str, global_database_existed: bool) {
        self.notes.add(json!([
            "trackUpdateOutcome",
            version,
            { "globalDbExistedAtLaunch": global_database_existed }
        ]));
    }

    fn resolve_client_id(&self) -> Later<String> {
        soon(self.step("resolveClientId").map(|()| "client".to_owned()))
    }

    fn keep_client_id(&self, client_id: &str) {
        self.note_all([
            json!(["setAnalyticsClientId", client_id]),
            json!(["setErrorReportingUser", client_id]),
        ]);
    }

    fn operating_system_props(&self) -> LocalBoxFuture<'static, UmamiProps> {
        let props = UmamiProps::from([("os".to_owned(), PropValue::from("test"))]);
        Box::pin(ready(props))
    }

    fn previous_run_props(&self) -> UmamiProps {
        let props = self.world.uptime.iter();
        props
            .map(|(name, value)| (name.clone(), PropValue::from(value.as_str().unwrap())))
            .collect()
    }

    fn previous_run_last_alive_at(&self) -> Option<String> {
        previous_run(&self.world)?.last_alive_at
    }

    fn previous_run_log_line(&self) -> String {
        self.notes.add(json!("previousRunLogLine"));
        String::new()
    }

    fn record_exit(&self, exit: RecordedExit) {
        let word = match exit {
            RecordedExit::Clean => "clean",
            RecordedExit::Failsafe => "failsafe",
        };
        self.notes.add(json!(["recordRunExit", word]));
    }

    fn pending_gpu_escalation(&self) -> Option<GpuEscalationRecord> {
        self.step("readPendingGpuEscalation").ok()?;
        escalation(&self.world)
    }

    fn clear_gpu_escalation(&self, last_at: &str) {
        self.notes
            .add(json!(["clearGpuEscalation", { "onlyIfLastAt": last_at }]));
    }

    fn gpu_feature_status(&self) -> FeatureStatus {
        FeatureStatus::from_iter([("webgl".to_owned(), json!("enabled"))])
    }

    fn gpu_info(&self) -> LocalBoxFuture<'static, Option<Value>> {
        let answer = self.step("getGPUInfo").ok();
        if self.world.gpu_info_hangs {
            return Box::pin(std::future::pending());
        }
        Box::pin(ready(answer.map(|()| json!({ "gpuDevice": [] }))))
    }

    fn locale_argument(&self) -> String {
        "--locale".to_owned()
    }

    fn is_error_reporting_active(&self) -> bool {
        self.world.reports_errors
    }

    fn saved_window_bounds(&self) -> Option<SavedBounds> {
        let saved = self.world.bounds.as_ref()?;
        let side = |name: &str| saved[name].as_f64().unwrap();
        Some(SavedBounds {
            bounds: Rect {
                x: side("x"),
                y: side("y"),
                width: side("width"),
                height: side("height"),
            },
            maximized: saved["maximized"].as_bool().unwrap(),
        })
    }

    fn window_background_color(&self) -> String {
        "#123456".to_owned()
    }

    fn create_window(
        &self,
        window: NewMainWindow,
        events: WindowEvents,
    ) -> Result<Rc<dyn MainWindow>, StepError> {
        let number = |value: f64| json!(Number::new(value));
        let mut shape = json!({
            "width": number(window.size.0),
            "height": number(window.size.1),
            "minWidth": number(window.min_size.0),
            "minHeight": number(window.min_size.1),
            "backgroundColor": window.background_color,
            "show": false,
            "titleBarStyle": "hidden",
        });
        if let Some((x, y)) = window.position {
            shape["x"] = number(x);
            shape["y"] = number(y);
        }
        if let Some((x, y)) = window.traffic_light_position {
            shape["trafficLightPosition"] = json!({ "x": number(x), "y": number(y) });
        }
        if self.world.fires_while_made {
            events.clone().send(WindowEvent::ReadyToShow);
        }
        self.does("window", json!(["window", shape, window.page_arguments]))?;
        // The recorder gives each window the same number.
        let made = Rc::new(FakeWindow {
            id: 1,
            notes: self.notes.clone(),
            fails_to_load: Cell::new(self.world.throws.iter().any(|name| name == "loadPage")),
            destroyed: Cell::default(),
            minimized: Cell::default(),
            maximized: Cell::default(),
            visible: Cell::default(),
        });
        self.made_windows.set(self.made_windows.get() + 1);
        self.open_windows.set(self.open_windows.get() + 1);
        *self.window.borrow_mut() = Some((made.clone(), events));
        Ok(made)
    }

    fn open_window_count(&self) -> usize {
        self.open_windows.get()
    }

    fn hide_all_windows(&self) {
        self.notes.add(json!("hide"));
    }

    fn configure_pop_outs(&self, hooks: PopOutHooks) -> Result<(), StepError> {
        *self.pop_outs.borrow_mut() = Some(hooks);
        self.step("popOut.configure")
    }

    fn show_context_menu(&self, _: &Rc<dyn MainWindow>, kind: NativeMenuKind, _: &Value) {
        self.notes.add(match kind {
            NativeMenuKind::Image => json!(["showNativeContextMenu", "image"]),
            NativeMenuKind::Edit => json!("showTextContextMenu"),
        });
    }

    fn show_message(&self, _: Option<&Rc<dyn MainWindow>>, message: MessageBox) -> Later<usize> {
        self.notes.add(json!(["showMessageBox", message]));
        soon(if self.world.dialog_fails {
            Err("no window to show it in".into())
        } else {
            Ok(0)
        })
    }

    fn is_registered(&self) -> bool {
        self.registered.get()
    }

    fn last_opened_project(&self) -> Option<Project> {
        if self.step("getLastOpenedProject").is_err() {
            let tags = json!({ "stage": "soft_read", "source": "db", "error_name": "Error" });
            self.notes.add(json!([
                "reportHandledError",
                "Handled db failure: Error",
                tags,
                {},
                null
            ]));
            return None;
        }
        let last = self.world.last_opened.as_ref()?;
        Some(project(last["path"].as_str().unwrap()))
    }

    fn open_project(&self, path: &str) -> Later<Option<Project>> {
        let opened = self.does("openProjectByPath", json!(["openProjectByPath", path]));
        if self.world.no_project {
            return soon(opened.map(|()| None));
        }
        soon(if self.world.throws.iter().any(|name| name == "missing") {
            Err(format!("PROJECT_PATH_MISSING:{path}").into())
        } else {
            opened.map(|()| Some(project(path)))
        })
    }

    fn start_retrieval(&self, _: &Project) -> Result<(), StepError> {
        self.step("retrieval.startForProject")
    }

    fn worktree_task_number(&self, folder: &str) -> Option<i64> {
        (folder == "/repo/.kangentic/worktrees/spare_0a1b2c3d").then_some(7)
    }

    fn own_folders(&self) -> [String; 2] {
        ["/current".to_owned(), "/app".to_owned()]
    }

    fn preview_task_label(&self, folder: &str) -> Option<String> {
        self.notes.add(json!(["resolvePreviewTaskLabel", folder]));
        (folder == "/current").then(|| "Fix it".to_owned())
    }

    fn register_preview_tools(&self, folder: &str) -> Result<(), StepError> {
        self.does(
            "registerPreviewTools",
            json!(["registerPreviewTools", folder]),
        )
    }

    fn create_preview_clone(&self, folder: &str) -> Later<String> {
        let made = self.does("createPreviewClone", json!(["createPreviewClone", folder]));
        self.made_clones.set(self.made_clones.get() + 1);
        let number = self.made_clones.get();
        soon(made.map(|()| format!("/clone-{number}")))
    }

    fn fill_preview_clone(&self, path: &str) -> Later<()> {
        soon(self.does("fillPreviewClone", json!(["fillPreviewClone", path])))
    }

    fn session_totals(&self) -> SessionTotals {
        let counts = json!({ "active": 1, "suspended": 2, "total": 4 });
        let counts = self.world.counts.as_ref().unwrap_or(&counts);
        let count = |name: &str| usize::try_from(counts[name].as_u64().unwrap()).unwrap();
        SessionTotals {
            active: count("active"),
            suspended: count("suspended"),
            queued: 3,
            total: count("total"),
        }
    }

    fn note_cpu_speed_limit(&self, limit: f64) {
        self.notes
            .add(json!(["noteCpuSpeedLimit", Number::new(limit)]));
    }

    fn resume_phone_sessions(&self, reason: &str) {
        self.notes
            .add(json!(["mobileBridge.resumeAllSessions", reason]));
    }

    fn probe_phones(&self, reason: &str) {
        self.notes
            .add(json!(["mobileBridge.probeAllPresence", reason]));
    }

    fn release_worktree(&self, path: &str) {
        self.note_all([
            json!(["diffWatcher.releaseUnder", path]),
            json!(["mobileBridge.releaseDiffHandlesUnder", path]),
        ]);
    }

    fn last_memory_sample(&self) -> Option<HostMemorySample> {
        None
    }

    fn keep_memory_context(&self, _: &HostMemorySample) {
        self.notes.add(json!("setHostMemoryContext"));
    }

    fn tell_workflow_memory_gate(&self, _: &HostMemorySample) -> Result<(), StepError> {
        self.step("workflowMemoryGate.onSample")
    }

    fn take_crash_notice(&self) -> Option<CrashNotice> {
        self.crash_notice.take().then_some(CrashNotice {
            kind: CrashNoticeKind::App,
            crashed_at: None,
        })
    }

    fn system_languages(&self) -> Vec<String> {
        vec!["en-US".to_owned()]
    }

    fn relaunch(&self, context: RelaunchContext<'_>) -> Result<(), StepError> {
        self.does(
            "relaunchApp",
            json!(["relaunchApp", {
                "devRestartFile": context.dev_restart_file,
                "devRestartInBackground": context.dev_restart_in_background,
                "isTest": context.is_test,
            }]),
        )
    }

    fn quit(&self) {
        self.notes.add(json!("quit"));
    }

    fn exit_app(&self) {
        self.notes.add(json!(["exit", 0]));
    }

    fn exit_process(&self) {
        self.notes.add(json!(["process.exit", 0]));
    }

    fn start_failsafe(&self, on_fired: Box<dyn FnOnce()>) {
        self.notes.add(json!("startHardShutdownFailsafe"));
        *self.failsafe.borrow_mut() = Some(on_fired);
    }

    fn clean_up(&self, program: &Rc<Program>, allow_grace: bool) -> PtyKillReport {
        self.note_all([
            json!(["syncShutdownCleanup", { "allowGrace": allow_grace, "isEphemeral": false }]),
            json!("config.flush"),
        ]);
        program.clear_pending_timers().unwrap();
        PtyKillReport {
            killed_count: self.kills.get(),
            ..PtyKillReport::default()
        }
    }

    fn drain_pty_exits(&self, _: PtyKillReport) -> LocalBoxFuture<'static, ()> {
        self.notes.add(json!("drainPtyExitCallbacks"));
        Box::pin(ready(()))
    }
}

fn previous_run(world: &World) -> Option<PreviousRun> {
    let run = world.previous_run.as_ref()?;
    Some(PreviousRun {
        uptime_seconds: Number::from(1_u32),
        exit: match run["exit"].as_str().unwrap() {
            "clean" => RunExit::Clean,
            _ => RunExit::Abrupt,
        },
        last_alive_at: run["lastAliveAt"].as_str().map(str::to_owned),
        quit_by: None,
    })
}

/// The record as the app reads it from its file.
fn escalation(world: &World) -> Option<GpuEscalationRecord> {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("gpu.json");
    std::fs::write(&file, world.gpu.as_ref()?.to_string()).unwrap();
    let record = read_pending_gpu_escalation(&SystemFiles, file.to_str().unwrap());
    assert!(record.is_some(), "the record cannot be read");
    record
}

struct Runs {
    app: Rc<FakeApp>,
    program: Rc<Program>,
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    tasks: Rc<QueuedTasks>,
    shutdown: Arc<ShutdownFlag>,
    gate: Arc<StartupGate>,
    quit_cause: Arc<QuitCause>,
    boot_settle: Rc<BootSettle>,
}

fn facts(world: &World, platform: Platform) -> ProgramFacts {
    ProgramFacts {
        platform,
        arch: "x64".to_owned(),
        version: "0.74.0".to_owned(),
        is_packaged: world.packaged,
        is_dev: false,
        is_test: world.test,
        launch: LaunchArguments::default(),
        settings_file_existed: !world.first_run,
        global_database_existed: false,
        started_at: Timestamp::from_millisecond(NOW).unwrap(),
    }
}

impl Runs {
    fn new(app: Rc<FakeApp>, facts: ProgramFacts) -> Self {
        let clock = ManualClock::at(NOW);
        let timers = Rc::new(Timers::new(clock.clone()));
        let tasks = Rc::new(QueuedTasks::default());
        let notes = Arc::new(app.notes.clone());
        let shutdown = Arc::new(ShutdownFlag::default());
        let gate = Arc::new(StartupGate::default());
        let quit_cause = Arc::new(QuitCause::default());
        let boot_settle = BootSettle::new(timers.clone());
        let webgl =
            WebglAvailabilityGate::new(|| Some("enabled".to_owned()), Duration::from_secs(3));
        webgl.note_gpu_report();
        let program = Program::new(ProgramParts {
            app: app.clone(),
            facts,
            timers: timers.clone(),
            tasks: tasks.clone(),
            usage: notes.clone(),
            reports: notes.clone(),
            shutdown: shutdown.clone(),
            crashes: Arc::new(|_, _| {}),
            quit_cause: quit_cause.clone(),
            gate: gate.clone(),
            startup_timer: Arc::new(StartupTimer::new(true, 0.0, Box::new(|| 0.0))),
            boot_settle: boot_settle.clone(),
            webgl: Rc::new(webgl),
            pull_request_reports: Rc::new(ChokepointReporter::new("pr", notes)),
        });
        Self {
            app,
            program,
            clock,
            timers,
            tasks,
            shutdown,
            gate,
            quit_cause,
            boot_settle,
        }
    }

    /// As a build for developers, started with these arguments.
    fn for_developers(app: Rc<FakeApp>, arguments: &[&str]) -> Self {
        let arguments: Vec<String> = arguments.iter().map(ToString::to_string).collect();
        let facts = ProgramFacts {
            is_dev: true,
            launch: LaunchArguments::parse(&arguments),
            ..facts(&app.world, app.platform)
        };
        Self::new(app, facts)
    }

    fn start(&self) {
        self.tasks.spawn(self.program.start());
        self.tasks.run();
    }

    fn pass(&self, time_ms: u64) {
        self.clock.pass(&self.timers, time_ms);
        self.tasks.run();
    }

    fn window(&self) -> Option<(Rc<FakeWindow>, WindowEvents)> {
        self.app.window.borrow().clone()
    }

    fn send(&self, event: WindowEvent) {
        if let Some((_, events)) = self.window() {
            events.send(event);
        }
        self.tasks.run();
    }

    /// What was done since the last look.
    fn done(&self) -> Vec<Value> {
        self.app.notes.take()
    }

    fn names(&self) -> Vec<String> {
        let done = self.done();
        done.iter().map(|note| name_of(note).to_owned()).collect()
    }

    fn act(&self, action: &[Value]) {
        let text = |index: usize| {
            action
                .get(index)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        let value = |index: usize| action.get(index).cloned().unwrap_or_default();
        let program = &self.program;
        match (text(0), text(1)) {
            ("start", _) => self.start(),
            ("pass", _) => self.pass(action[1].as_u64().unwrap()),
            ("app", "activate") => program.activate(),
            ("app", "second-instance") => program.second_instance(),
            ("app", "window-all-closed") => program.window_all_closed(),
            ("app", "browser-window-blur") => program.focus_changed(false),
            ("app", "browser-window-focus") => program.focus_changed(true),
            ("app", "before-quit") => self.note_hold(program.before_quit()),
            ("power", "shutdown") => {
                let answer = program.system_shuts_down();
                self.note_hold(answer);
            }
            ("power", event) => program.power_event(match event {
                "suspend" => PowerEvent::Suspend,
                "resume" => PowerEvent::Resume,
                "unlock-screen" => PowerEvent::UnlockScreen,
                "speed-limit-change" => PowerEvent::SpeedLimit(value(2)["limit"].as_f64().unwrap()),
                other => panic!("no power event {other}"),
            }),
            ("window", event) => self.send(match event {
                "ready-to-show" => WindowEvent::ReadyToShow,
                "move" => WindowEvent::Moved,
                "resize" => WindowEvent::Resized,
                "close" => WindowEvent::Closes,
                "blur" => WindowEvent::Blurred,
                "session-end" => WindowEvent::SessionEnds,
                other => panic!("no window event {other}"),
            }),
            ("page", event) => self.send(match event {
                "did-finish-load" => WindowEvent::FinishedLoading,
                "before-input-event" => WindowEvent::Key(serde_json::from_value(value(2)).unwrap()),
                "context-menu" => WindowEvent::ContextMenu(value(2)),
                "render-process-gone" => WindowEvent::RendererGone {
                    reason: value(2)["reason"].as_str().unwrap().to_owned(),
                    exit_code: Number::new(value(2)["exitCode"].as_f64().unwrap()),
                },
                other => panic!("no page event {other}"),
            }),
            ("process", "uncaughtException") => self.uncaught(UncaughtSource::Exception, text(2)),
            ("process", "unhandledRejection") => self.uncaught(UncaughtSource::Rejection, text(2)),
            ("process", _) => program.signal(),
            ("set", _) => self.window().unwrap().0.set(&action[1]),
            ("end", _) => {
                self.window().unwrap().0.destroyed.set(true);
                self.app.open_windows.set(self.app.open_windows.get() - 1);
                self.send(WindowEvent::Closed);
            }
            ("sample", _) => program.memory_sampled(&memory_sample()),
            ("low", _) => program.memory_is_low(),
            ("removing", _) => program.worktree_removing("/w"),
            ("failsafe", _) => (self.app.failsafe.take().unwrap())(),
            ("ask", channel) => {
                let sender = if text(2) == "window" { 1 } else { 2 };
                self.ask(channel, sender, action.get(3));
            }
            other => panic!("no action {other:?}"),
        }
        self.tasks.run();
    }

    fn note_hold(&self, answer: QuitAnswer) {
        if answer == QuitAnswer::Hold {
            self.app.notes.add(json!("preventDefault"));
        }
    }

    fn uncaught(&self, source: UncaughtSource, message: &str) {
        let error: StepError = if message == "EPIPE" {
            Box::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe, message))
        } else {
            message.into()
        };
        self.program
            .uncaught_errors()
            .report(source, &*error, false);
    }

    fn ask(&self, channel: &str, sender: u32, given: Option<&Value>) {
        let program = &self.program;
        let answer = match channel {
            ipc::GPU_HEALTH_STATUS => {
                let status = program.gpu_status(sender).now_or_never().unwrap();
                json!({ "softwareRendering": status.software_rendering, "notice": status.notice_pending })
            }
            ipc::CRASH_NOTICE_TAKE => json!(program.take_crash_notice(sender).map(|_| "notice")),
            ipc::GPU_HEALTH_SET_ACCELERATION => match program
                .set_acceleration_and_restart(given.unwrap())
            {
                Ok(()) => Value::Null,
                Err(refusal) => return self.app.notes.add(json!(["refused", refusal.to_string()])),
            },
            other => panic!("no message {other}"),
        };
        self.app.notes.add(json!(["answer", answer]));
    }
}

fn memory_sample() -> HostMemorySample {
    serde_json::from_value(json!({
        "ts": "2026-12-23T09:08:07.654Z",
        "platform": "win32",
        "commitLimitBytes": null,
        "commitRemainingBytes": null,
        "physicalTotalBytes": 1,
        "physicalFreeBytes": 1,
        "physicalAvailableBytes": null,
    }))
    .unwrap()
}

fn name_of(note: &Value) -> &str {
    note.as_str().or_else(|| note[0].as_str()).unwrap()
}

/// What is done by real parts of the port in the tests, so nothing notes it, and what the port leaves out.
const SILENT: [&str; 9] = [
    "finishStartupTimer",
    "beginBoot",
    "trackBootWork",
    "noteWindowLoaded",
    "disposeBootSettle",
    "noteQuitBy",
    // In the recorder the app never gets calm. A test of its own is below.
    "runAppNapSelfChecks",
    // The port has no React.
    "loadReactDevTools",
    // Compared by itself: here the answer comes after the call.
    "preventDefault",
];

/// The opening of the first project runs beside the rest of the start, so how the two are mixed says nothing.
const BESIDE_THE_START: [&str; 2] = ["retrieval.startForProject", "send"];

fn recorded_notes(notes: &[Value]) -> Vec<Value> {
    let mut expected: Vec<Value> = Vec::new();
    for note in notes {
        match name_of(note) {
            name if SILENT.contains(&name) => {}
            // The port has one keeper of the settings, and the original two.
            "config.flush" if expected.last() == Some(note) => {}
            // What an event throws ends as an uncaught error.
            "threw" => expected.push(json!([
                "trackEvent",
                "app_error",
                { "source": "uncaughtException", "message": note[1] }
            ])),
            "window" => {
                let mut note = note.clone();
                // It is no option of a window. The original gives everything that was saved.
                note[1].as_object_mut().unwrap().shift_remove("maximized");
                expected.push(note);
            }
            _ => expected.push(note.clone()),
        }
    }
    expected
}

/// The notes of the start itself, and those of the first project's opening.
fn lanes(notes: Vec<Value>) -> (Vec<Value>, Vec<Value>) {
    let mut asked = 0;
    notes.into_iter().partition(|note| {
        let name = name_of(note);
        // The second time it asks for the project whose folder is missing.
        asked += usize::from(name == "getLastOpenedProject");
        let is_asked_again = name == "getLastOpenedProject" && asked > 1;
        !is_asked_again && !BESIDE_THE_START.contains(&name)
    })
}

const HOUR_MS: u64 = 3_600_000;

/// These cannot fail in the port.
const CANNOT_FAIL: [&str; 3] = ["config", "config.save", "clearGpuEscalation"];

/// Runs what was recorded on one platform.
async fn compare_runs(platform: Platform) {
    let recording = format!("program-runs-{platform}");
    let outputs = recorded_outputs(&recording);
    for (index, case) in load(env!("CARGO_MANIFEST_DIR"), &recording)
        .iter()
        .enumerate()
    {
        let world: World = case.argument(0);
        if world
            .throws
            .iter()
            .any(|name| CANNOT_FAIL.contains(&name.as_str()))
        {
            continue;
        }
        let actions: Vec<Vec<Value>> = case.argument(1);
        let app = FakeApp::new(world.clone(), platform);
        let facts = facts(&world, platform);
        let runs = Runs::new(app, facts);
        // The recorder's windows may load again once.
        for _ in 1..kangentic_diagnostics::crashes::renderer_recovery::RENDERER_RELOAD_MAX {
            assert!(runs.program.reload_gate.try_reload(NOW));
        }
        runs.program.graphics.set(GraphicsMode {
            software: world.engaged,
            engaged_now: world.engaged,
        });
        let mut quit_by = QuitBy::User;
        let steps = outputs[index].as_array().unwrap();
        assert_eq!(steps.len(), actions.len());
        for (action, recorded) in actions.iter().zip(steps) {
            let at = format!("{platform} case {index}, {action:?}, {world:?}");
            let notes = recorded[0].as_array().unwrap();
            runs.act(action);
            let done = runs.done();
            let has = |notes: &[Value], name: &str| notes.iter().any(|note| name_of(note) == name);
            assert_eq!(
                has(&done, "preventDefault"),
                has(notes, "preventDefault"),
                "{at}"
            );
            if let Some(noted) = notes.iter().find(|note| name_of(note) == "noteQuitBy") {
                quit_by = QuitBy::from_text(noted[1].as_str().unwrap()).unwrap();
            }
            assert_eq!(runs.quit_cause.noted(), quit_by, "{at}");
            let (mut done, mut expected) = (recorded_notes(&done), recorded_notes(notes));
            if action[0] == "pass" && action[1].as_u64() > Some(HOUR_MS) {
                // Two timers end in the same millisecond now and then, and nothing says which one is first.
                for notes in [&mut done, &mut expected] {
                    notes.sort_by_key(|note| name_of(note).to_owned());
                }
            }
            if action[0] == "start" {
                assert_eq!(lanes(done), lanes(expected), "{at}");
            } else {
                assert_eq!(done, expected, "{at}");
            }
            assert_eq!(
                runs.gate.is_complete(),
                recorded[1] == true,
                "{at}: the start is complete"
            );
            assert_eq!(
                runs.shutdown.is_set(),
                recorded[2] == true,
                "{at}: it quits"
            );
        }
    }
}

#[tokio::test]
async fn windows_runs_as_the_original() {
    compare_runs(Platform::Windows).await;
}

#[tokio::test]
async fn macos_runs_as_the_original() {
    compare_runs(Platform::MacOs).await;
}

#[tokio::test]
async fn linux_runs_as_the_original() {
    compare_runs(Platform::Linux).await;
}

#[test]
fn draws_as_the_original() {
    for case in &load(env!("CARGO_MANIFEST_DIR"), "graphics-mode") {
        let world: World = case.argument(0);
        let pending = || {
            let fails = world
                .throws
                .iter()
                .any(|name| name == "readPendingGpuEscalation");
            escalation(&world).filter(|_| !fails)
        };
        let mode =
            resolve_graphics_mode(false, &world.config, pending, previous_run(&world).as_ref());
        case.assert_returns(&mode);
    }
}

/// The core goes on without its browser, so it decides and reports at once.
#[tokio::test(start_paused = true)]
async fn a_browser_that_died_of_the_graphics_card_turns_it_off() {
    let record = |deaths: usize, before_ms: i64| {
        let at = iso_time(NOW - before_ms);
        let death = json!({ "reason": "crashed", "exitCode": -1, "at": at });
        json!({
            "reason": "crashed", "exitCode": -1, "count": deaths, "firstAt": at, "lastAt": at,
            "appVersion": "0.74.0", "deaths": vec![death; deaths],
        })
    };
    let off = json!({ "graphicsAccelerationEnabled": false });
    for (gpu, config, turns_off) in [
        (Some(record(3, 1_000)), json!({}), true),
        (Some(record(2, 1_000)), json!({}), false),
        (Some(record(3, 600_000)), json!({}), false),
        (Some(record(3, 1_000)), off, false),
        (None, json!({}), false),
    ] {
        let world = World {
            gpu,
            config: config.as_object().unwrap().clone(),
            ..World::default()
        };
        let app = FakeApp::new(world.clone(), Platform::Windows);
        let runs = Runs::new(app, facts(&world, Platform::Windows));
        runs.program
            .graphics
            .set(resolve_graphics_mode(false, &world.config, || None, None));
        runs.program.browser_ended();
        runs.tasks.run();
        let saved = [
            json!(["config.save", { "graphicsAccelerationEnabled": false, "graphicsAccelerationOffBy": "app" }]),
        ];
        let done = runs.done();
        assert_eq!(
            done.iter().any(|note| saved.contains(note)),
            turns_off,
            "{world:?} {done:?}"
        );
        let reports: Vec<_> = done
            .iter()
            .filter(|note| name_of(note) == "reportHandledError")
            .collect();
        assert_eq!(reports.len(), usize::from(turns_off), "{done:?}");
        for report in reports {
            assert_eq!(report[2]["source"], "gpu_process");
            let facts = &report[3]["gpu_process"];
            assert_eq!(facts["previousRunExit"], "abrupt", "{facts}");
        }
        let cleared = done
            .iter()
            .any(|note| name_of(note) == "clearGpuEscalation");
        assert_eq!(cleared, turns_off);
        assert_eq!(runs.program.gpu_notice_waits.get(), turns_off);
        assert_eq!(runs.program.graphics.get().engaged_now, turns_off);
    }
}

#[test]
fn prepares_as_the_original() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    assert_eq!(runs.program.prepare().unwrap(), Prepared::GoOn);
    let recorded = &recorded_outputs("program-loads")[0];
    assert_eq!(runs.done(), recorded_notes(recorded.as_array().unwrap()));
}

#[test]
fn prepares_for_software_and_for_other_starts() {
    let world = World {
        config: json!({ "graphicsAccelerationEnabled": false })
            .as_object()
            .unwrap()
            .clone(),
        ..World::default()
    };
    let app = FakeApp::new(world, Platform::Windows);
    let runs = Runs::for_developers(app.clone(), &["--ephemeral", "--user-data-dir=/browser"]);
    assert_eq!(runs.program.prepare().unwrap(), Prepared::GoOn);
    let done = runs.done();
    let names: Vec<&str> = done.iter().map(name_of).collect();
    assert_eq!(
        names,
        [
            "startEventLoopLagMonitor",
            "dropInheritedAccountHomes",
            "installIpcHandlerReporting",
            "installDiagnostics",
            "installDevtools",
            "initAnalytics",
            "peekPreviousRun",
            "initErrorReporting",
            "setPath",
            "disableHardwareAcceleration",
            "appendSwitch",
            "appendSwitch",
            "skipConsoleListHelper",
            "setApplicationMenu",
        ]
    );
    assert!(done.contains(&json!(["setPath", "userData", "/browser"])));
    assert!(done.contains(&json!(["appendSwitch", "in-process-gpu"])));

    let app = FakeApp::new(World::default(), Platform::Windows);
    app.is_the_second.set(true);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    assert_eq!(runs.program.prepare().unwrap(), Prepared::RunsAlready);
    assert_eq!(runs.done().last(), Some(&json!(["exit", 0])));
}

#[test]
fn reads_its_arguments() {
    let parse = |arguments: &[&str]| {
        let arguments: Vec<String> = arguments.iter().map(ToString::to_string).collect();
        LaunchArguments::parse(&arguments)
    };
    assert_eq!(parse(&["app.exe", "/folder"]), LaunchArguments::default());
    let given = parse(&[
        "app.exe",
        "--cwd=/a",
        "--cwd=/b",
        "--ephemeral",
        "--user-data-dir=/c",
    ]);
    assert_eq!(given.named_folder(), Some("/a"));
    assert_eq!(given.browser_data_folder.as_deref(), Some("/c"));
    assert!(given.is_ephemeral && !given.in_background);
    let empty = parse(&["--cwd="]);
    assert_eq!(
        (empty.folder.as_deref(), empty.named_folder()),
        (Some(""), None)
    );
    assert!(parse(&[crate::start::BACKGROUND_LAUNCH_ARG]).in_background);
}

#[test]
fn a_packaged_app_opens_the_folder_it_was_started_for() {
    let app = FakeApp::new(World::default(), Platform::Linux);
    let arguments = ["app".to_owned(), "--cwd=/repo".to_owned()];
    let facts = ProgramFacts {
        is_packaged: true,
        launch: LaunchArguments::parse(&arguments),
        ..facts(&app.world, app.platform)
    };
    let runs = Runs::new(app, facts);
    runs.start();
    let done = runs.done();
    assert!(done.contains(&json!(["openProjectByPath", "/repo"])));
    assert!(!done.contains(&json!("getLastOpenedProject")));
}

#[test]
fn the_developer_tools_hear_of_each_attempt_to_quit_first() {
    let new_app = || FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::for_developers(new_app(), &[]);
    for _ in 0..2 {
        runs.program.before_quit();
        assert_eq!(
            runs.names().first().map(String::as_str),
            Some("quitDevtools")
        );
    }
    let app = new_app();
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.program.before_quit();
    assert!(!runs.names().contains(&"quitDevtools".to_owned()));
}

#[test]
fn a_developer_flag_is_the_stored_one_before_the_default() {
    let mut facts = facts(&World::default(), Platform::Windows);
    let settings = |stored: Value| {
        json!({ "developer": { "previewEvalEnabled": stored } })
            .as_object()
            .unwrap()
            .clone()
    };
    let key = DeveloperFlagKey::PreviewEvalEnabled;
    for is_dev in [false, true] {
        for is_ephemeral in [false, true] {
            facts.is_dev = is_dev;
            facts.launch.is_ephemeral = is_ephemeral;
            assert_eq!(
                facts.developer_flag(&Values::new(), key),
                crate::start::default_developer_flag(key, is_dev, is_ephemeral)
            );
            assert!(facts.developer_flag(&settings(json!(true)), key));
            assert!(!facts.developer_flag(&settings(json!(false)), key));
            assert!(!facts.developer_flag(&settings(json!("true")), key));
        }
    }
}

#[test]
fn a_background_start_stays_behind() {
    let runs = Runs::for_developers(
        FakeApp::new(World::default(), Platform::Windows),
        &[crate::start::BACKGROUND_LAUNCH_ARG],
    );
    runs.start();
    let names = runs.names();
    let at = |name: &str| names.iter().position(|done| done == name).unwrap();
    assert!(at("popOut.configure") < at("installBackgroundPreviewCheck"));
    assert!(at("installBackgroundPreviewCheck") < at("registerAllIpc"));
    runs.send(WindowEvent::ReadyToShow);
    assert_eq!(runs.names(), ["showMinimizedInactive"]);
    let hooks = runs.app.pop_outs.take().unwrap();
    let stays = hooks.stay_in_background.unwrap();
    assert!(stays() && runs.program.is_window_minimized());
    runs.window().unwrap().0.minimized.set(false);
    assert!(!stays());
}

#[test]
fn the_other_windows_ask_the_main_one() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.start();
    runs.done();
    let hooks = app.pop_outs.take().unwrap();
    assert!(hooks.stay_in_background.is_none());
    (hooks.on_open_set_changed)(vec!["stats".to_owned()]);
    assert_eq!(
        runs.done(),
        [json!(["send", 1, ipc::POPOUT_CHANGED, ["stats"]])]
    );
    assert!((hooks.can_prewarm)());
    runs.window().unwrap().0.destroyed.set(true);
    assert!(!(hooks.can_prewarm)());
    (hooks.on_open_set_changed)(Vec::new());
    assert!(runs.done().is_empty());
}

#[test]
fn a_preview_opens_two_clones_and_never_its_own_folder() {
    let runs = Runs::for_developers(
        FakeApp::new(World::default(), Platform::Windows),
        &["--ephemeral", "--cwd=/repo/.kangentic/worktrees/7"],
    );
    runs.start();
    let done = runs.done();
    let window = done.iter().find(|note| name_of(note) == "window").unwrap();
    assert_eq!(
        window[2],
        json!([
            "--locale",
            "--kangentic-ephemeral",
            "--kangentic-preview-task-title=Rml4IGl0"
        ])
    );
    let about_clones: Vec<&Value> = done
        .iter()
        .filter(|note| name_of(note).contains("review") || name_of(note) == "openProjectByPath")
        .collect();
    assert_eq!(
        about_clones,
        [
            &json!(["resolvePreviewTaskLabel", "/repo/.kangentic/worktrees/7"]),
            &json!(["resolvePreviewTaskLabel", "/current"]),
            &json!(["registerPreviewTools", "/repo/.kangentic/worktrees/7"]),
            &json!(["createPreviewClone", "/repo/.kangentic/worktrees/7"]),
            &json!(["createPreviewClone", "/repo/.kangentic/worktrees/7"]),
            &json!(["openProjectByPath", "/clone-1"]),
            // Last, and after the start: it logs how the run before ended.
            &json!(["fillPreviewClone", "/clone-1"]),
            &json!(["fillPreviewClone", "/clone-2"]),
        ]
    );
    // It leaves what other runs left.
    let names: Vec<&str> = done.iter().map(name_of).collect();
    for sweep in [
        "reapWorktreeElectronZombies",
        "pruneStaleWorktreeProjects",
        "sweepOrphanedBrowserPartitions",
    ] {
        assert!(!names.contains(&sweep), "{sweep}");
    }
    runs.send(WindowEvent::FinishedLoading);
    let title = runs.done()[0][1].as_str().unwrap().to_owned();
    assert_eq!(title, "Fix it");
}

#[test]
fn a_preview_whose_clone_fails_opens_nothing() {
    let world = World {
        throws: vec!["createPreviewClone".to_owned()],
        ..World::default()
    };
    let runs = Runs::for_developers(
        FakeApp::new(world, Platform::Windows),
        &["--ephemeral", "--cwd=/repo/.kangentic/worktrees/7"],
    );
    runs.start();
    assert!(!runs.names().contains(&"openProjectByPath".to_owned()));
    runs.send(WindowEvent::FinishedLoading);
    assert!(!runs.names().contains(&"send".to_owned()));
}

#[test]
fn a_build_for_developers_searches_old_processes_for_two_seconds_at_most() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let (end_search, ends) = oneshot::channel();
    app.held.replace(Some((Work::ReapZombies, ends)));
    let runs = Runs::for_developers(app, &[]);
    runs.start();
    let names = runs.names();
    assert!(names.contains(&"reapWorktreeElectronZombies".to_owned()));
    assert!(!names.contains(&"pruneStaleWorktreeProjects".to_owned()));
    assert!(names.contains(&"previousRunLogLine".to_owned()));
    runs.pass(1999);
    assert!(runs.done().is_empty());
    runs.pass(1);
    assert_eq!(
        runs.names(),
        [
            "pruneStaleWorktreeProjects",
            "sweepOrphanedBrowserPartitions"
        ]
    );
    // The search was not cut off when the start went on.
    end_search.send(()).unwrap();
    runs.pass(0);
    assert_eq!(
        runs.done(),
        [json!(["ended", "reapWorktreeElectronZombies"])]
    );
}

#[test]
fn a_build_for_developers_restarts_through_its_file_and_writes_its_logs() {
    let arguments = ["--dev-restart-file=/restart"];
    let runs = Runs::for_developers(FakeApp::new(World::default(), Platform::Linux), &arguments);
    runs.start();
    runs.done();
    for is_minimized in [false, true] {
        runs.window().unwrap().0.minimized.set(is_minimized);
        runs.program.restart().unwrap();
        let expected = json!({ "devRestartFile": "/restart", "devRestartInBackground": is_minimized, "isTest": false });
        assert_eq!(runs.done(), [json!(["relaunchApp", expected])]);
    }
    runs.program.signal();
    let names = runs.names();
    assert_eq!(
        names[names.len() - 2..],
        ["drainQueuedAppendsSync", "process.exit"]
    );
}

#[test]
fn a_quit_that_ended_terminals_waits_for_them() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    app.kills.set(1);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.start();
    runs.done();
    assert_eq!(runs.program.before_quit(), QuitAnswer::Hold);
    let names = runs.names();
    assert_eq!(names[names.len() - 2..], ["hide", "drainPtyExitCallbacks"]);
    runs.tasks.run();
    assert_eq!(runs.names(), ["quit"]);
    assert_eq!(runs.program.before_quit(), QuitAnswer::GoOn);
    assert!(runs.done().is_empty());
}

#[test]
fn the_app_is_calm_once_every_project_is_open() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    runs.pass(4999);
    assert!(!runs.boot_settle.is_settled());
    runs.pass(60_000);
    assert!(runs.boot_settle.is_settled());
}

/// The original waits 5 s after the window for them. Here that is only the longest they wait.
#[test]
fn the_other_projects_open_once_the_first_one_has_its_agents() {
    let opens = "activateAllProjects".to_owned();
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.boot_settle.begin();
    let first = runs.boot_settle.track_work();
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    runs.pass(1000);
    assert!(!runs.names().contains(&opens));
    drop(first);
    runs.pass(0);
    assert_eq!(
        runs.names().iter().filter(|name| **name == opens).count(),
        1
    );
    runs.pass(60_000);
    assert!(!runs.names().contains(&opens), "only once");
    assert!(runs.boot_settle.is_settled());
}

#[test]
fn a_first_project_that_is_slow_keeps_the_others_for_five_seconds() {
    let opens = "activateAllProjects".to_owned();
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.boot_settle.begin();
    let first = runs.boot_settle.track_work();
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    runs.pass(4999);
    assert!(!runs.names().contains(&opens));
    runs.pass(1);
    assert!(runs.names().contains(&opens));
    drop(first);
    runs.pass(60_000);
    assert!(!runs.names().contains(&opens), "only once");
}

#[test]
fn the_other_projects_stay_closed_when_the_app_quits_before_the_first_is_open() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.boot_settle.begin();
    let first = runs.boot_settle.track_work();
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    assert_eq!(runs.program.before_quit(), QuitAnswer::GoOn);
    drop(first);
    runs.pass(60_000);
    assert!(!runs.names().contains(&"activateAllProjects".to_owned()));
}

#[test]
fn the_app_is_not_calm_while_a_project_still_opens() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let (all_open, ends) = oneshot::channel();
    app.held.replace(Some((Work::ActivateAllProjects, ends)));
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    runs.pass(5000);
    runs.pass(60_000);
    assert!(!runs.boot_settle.is_settled());
    all_open.send(()).unwrap();
    runs.pass(0);
    runs.pass(10_000);
    assert!(runs.boot_settle.is_settled());
}

#[test]
fn macos_checks_its_nap_once_the_app_is_calm() {
    let app = FakeApp::new(World::default(), Platform::MacOs);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    let checked = "runAppNapSelfChecks".to_owned();
    assert!(!runs.names().contains(&checked));
    runs.pass(60_000);
    assert!(runs.names().contains(&checked));
}

#[test]
fn a_quit_before_the_projects_open_is_no_calm() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    let settled = Rc::new(Cell::new(false));
    let (when, settles) = (runs.boot_settle.when_settled(), settled.clone());
    runs.tasks.spawn(Box::pin(async move {
        when.await;
        settles.set(true);
    }));
    assert_eq!(runs.program.before_quit(), QuitAnswer::GoOn);
    runs.pass(600_000);
    assert!(!settled.get());
    assert!(!runs.names().contains(&"activateAllProjects".to_owned()));
}

#[test]
fn a_crash_notice_goes_to_the_window_until_the_app_quits() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.program.crash_notice_waits();
    assert!(runs.done().is_empty());
    runs.start();
    runs.done();
    runs.program.crash_notice_waits();
    assert_eq!(runs.done(), [json!(["send", 1, ipc::CRASH_NOTICE_READY])]);
    runs.shutdown.set();
    runs.program.crash_notice_waits();
    assert!(runs.done().is_empty());
}

#[test]
fn a_language_is_saved_and_the_app_restarts() {
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.program
        .set_language_and_restart(Some(&json!("ja")))
        .unwrap();
    assert_eq!(runs.names(), ["config.save", "relaunchApp"]);
    runs.program
        .set_language_and_restart(Some(&json!("tlh")))
        .unwrap_err();
    assert!(runs.done().is_empty());
}

/// The page then says that the restart failed, and the next start uses what was saved.
#[test]
fn a_restart_that_fails_after_the_save_is_told() {
    let world = World {
        throws: vec!["relaunchApp".to_owned()],
        ..World::default()
    };
    let app = FakeApp::new(world, Platform::Windows);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    let answer = runs.program.set_acceleration_and_restart(&json!(false));
    assert!(
        matches!(answer, Err(ProgramError::Restart(_))),
        "{answer:?}"
    );
    assert_eq!(runs.names(), ["config.save", "relaunchApp"]);
}

#[test]
fn a_write_to_a_closed_console_is_no_error() {
    let notes = Notes::default();
    let shutdown = Arc::new(ShutdownFlag::default());
    let errors = UncaughtErrors::new(
        Arc::new(notes.clone()),
        shutdown.clone(),
        Arc::new(|_, _| {}),
    );
    let closed = std::io::Error::from(std::io::ErrorKind::BrokenPipe);
    errors.report(UncaughtSource::Exception, &closed, true);
    assert!(notes.take().is_empty());
    errors.report(UncaughtSource::Exception, &closed, false);
    assert_eq!(notes.take().len(), 1);
    shutdown.set();
    errors.report(UncaughtSource::Exception, &closed, false);
    assert!(notes.take().is_empty());
}

#[test]
fn an_error_nobody_caught_leaves_a_crash_record() {
    let written = Arc::new(Mutex::new(Vec::new()));
    let crashes = Arc::clone(&written);
    let errors = UncaughtErrors::new(
        Arc::new(Notes::default()),
        Arc::default(),
        Arc::new(move |failure, message: &str| {
            crashes.lock().unwrap().push((failure, message.to_owned()));
        }),
    );
    let failed = std::io::Error::other("no such column");
    errors.report(UncaughtSource::Exception, &failed, false);
    errors.report(UncaughtSource::Rejection, &failed, false);
    // The start says so in a window, and is over.
    errors.report(UncaughtSource::Startup, &failed, false);
    let closed = std::io::Error::from(std::io::ErrorKind::BrokenPipe);
    errors.report(UncaughtSource::Rejection, &closed, true);
    let expected = [
        MainFailure::UncaughtException,
        MainFailure::UnhandledRejection,
    ]
    .map(|failure| (failure, "no such column".to_owned()));
    assert_eq!(*written.lock().unwrap(), expected);
}

#[test]
fn a_database_that_fails_is_reported() {
    let notes = Notes::default();
    let failures = DatabaseFailures::new(Arc::new(notes.clone()));
    let defect = Caught::named("TypeError", "no such column");
    failures.open_failed(&defect, DatabaseKind::Project, OpenStep::Migrate);
    let done = notes.take();
    assert_eq!(done[0][2]["source"], "db_migration");
    assert_eq!(done[0][2]["database"], "project");
    assert_eq!(done[0][2]["stage"], "migrate");
    // A migration can also fail for a reason of the computer's.
    let full = json!({ "name": "SqliteError", "message": "database or disk is full", "code": "SQLITE_FULL" });
    let facts = Facts {
        error: serde_json::from_value(full).unwrap(),
        ..Facts::default()
    };
    failures.open_failed(
        &Caught::new(facts, None),
        DatabaseKind::Project,
        OpenStep::Migrate,
    );
    let done = notes.take();
    assert_eq!(done[0][2]["source"], "db_open");
    assert_eq!(done[0][2]["stage"], "migrate");
    // An error is reported once, however many hear of it.
    failures.open_failed(&defect, DatabaseKind::Global, OpenStep::Pragma);
    assert!(notes.take().is_empty());
    let unreadable = Caught::named("Error", "file is not a database");
    failures.open_failed(&unreadable, DatabaseKind::Global, OpenStep::Pragma);
    let done = notes.take();
    assert_eq!(done[0][2]["source"], "db_open");
    assert_eq!(done[0][2]["stage"], "pragma");
    let extension = Caught::named("Error", "no such module");
    failures.open_failed(&extension, DatabaseKind::Project, OpenStep::Initialize);
    let done = notes.take();
    assert_eq!(done[0][2]["source"], "db_open");
    assert_eq!(done[0][2]["stage"], "initialize");

    let unread = Caught::named("Error", "disk I/O error");
    failures.global_read_failed(&unread, "projects.list");
    let done = notes.take();
    let tags =
        json!({ "source": "global_db_read", "operation": "projects.list", "database": "global" });
    assert_eq!(done[0][2], tags);
    failures.global_read_failed(&unread, "projects.list");
    assert!(notes.take().is_empty());
}

#[test]
fn tools_are_served_unless_turned_off() {
    let settings = |value: Value| value.as_object().unwrap().clone();
    assert!(serves_tools(&Values::new()));
    assert!(serves_tools(&settings(
        json!({ "mcpServer": { "enabled": true } })
    )));
    assert!(!serves_tools(&settings(
        json!({ "mcpServer": { "enabled": false } })
    )));
}

/// A run whose app is told to fail at these, not yet started.
fn runs_with(world: World) -> Runs {
    let app = FakeApp::new(world, Platform::Windows);
    let facts = facts(&app.world, app.platform);
    Runs::new(app, facts)
}

fn failing(names: &[&str]) -> World {
    World {
        throws: names.iter().map(ToString::to_string).collect(),
        ..World::default()
    }
}

fn app_errors(done: &[Value]) -> Vec<Value> {
    let errors = done.iter().filter(|note| note[1] == "app_error");
    errors.map(|note| note[2].clone()).collect()
}

fn crashed(runs: &Runs) {
    runs.send(WindowEvent::RendererGone {
        reason: "crashed".to_owned(),
        exit_code: Number::from(1_u32),
    });
}

#[test]
fn only_a_preview_has_a_task_title() {
    let runs = runs_with(World::default());
    assert_eq!(runs.program.preview_task_title(), None);
    assert!(runs.done().is_empty());
    assert_eq!(runs.program.facts().version, "0.74.0");
}

#[test]
fn the_page_is_told_that_errors_are_reported() {
    let runs = runs_with(World {
        reports_errors: true,
        ..World::default()
    });
    runs.start();
    let done = runs.done();
    let window = done.iter().find(|note| name_of(note) == "window").unwrap();
    assert_eq!(
        window[2],
        json!(["--locale", "--kangentic-error-reporting"])
    );
}

#[test]
fn a_second_window_is_not_made_beside_a_live_one() {
    let runs = runs_with(World::default());
    runs.start();
    runs.done();
    runs.program.create_window().unwrap();
    assert_eq!(runs.app.made_windows.get(), 1);
    assert_eq!(
        app_errors(&runs.done()),
        [json!({
            "source": "duplicateCreateWindow",
            "message": "createWindow called while a live main window already existed",
        })]
    );
}

#[test]
fn a_window_made_before_the_tool_server_answered_is_counted() {
    let runs = runs_with(World::default());
    runs.program.create_window().unwrap();
    assert_eq!(
        app_errors(&runs.done()),
        [json!({
            "source": "createWindowBeforeMcpSettled",
            "message": "createWindow ran before startMcpHttpServer settled",
        })]
    );
}

#[test]
fn a_check_of_the_nap_that_fails_is_written_to_the_log() {
    let (_listening, lines) = crate::testing::listen();
    let app = FakeApp::new(failing(&["runAppNapSelfChecks"]), Platform::MacOs);
    let runs = Runs::new(app.clone(), facts(&app.world, app.platform));
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    runs.pass(60_000);
    let lines = lines.lock().unwrap();
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("[app-nap] The check failed: ")),
        "{lines:?}"
    );
}

#[test]
fn a_project_that_does_not_open_is_not_called_missing() {
    let world = World {
        last_opened: Some(json!({ "path": "/repo" })),
        ..failing(&["openProjectByPath"])
    };
    let runs = runs_with(world);
    runs.start();
    runs.send(WindowEvent::FinishedLoading);
    let done = runs.done();
    assert!(
        !done.iter().any(|note| note[2] == ipc::PROJECT_PATH_MISSING),
        "{done:?}"
    );
}

#[test]
fn a_preview_with_nothing_to_register_with_opens_no_project() {
    let world = World {
        never_registers: true,
        ..World::default()
    };
    let runs = Runs::for_developers(
        FakeApp::new(world, Platform::Windows),
        &["--ephemeral", "--cwd=/repo/.kangentic/worktrees/7"],
    );
    runs.start();
    let names = runs.names();
    assert!(!names.contains(&"createPreviewClone".to_owned()));
    assert!(!names.contains(&"openProjectByPath".to_owned()));
}

#[test]
fn a_preview_leaves_the_second_clone_empty_when_the_first_cannot_be_filled() {
    let runs = Runs::for_developers(
        FakeApp::new(failing(&["fillPreviewClone"]), Platform::Windows),
        &["--ephemeral", "--cwd=/repo/.kangentic/worktrees/7"],
    );
    runs.start();
    let done = runs.done();
    let filled: Vec<&Value> = done
        .iter()
        .filter(|note| name_of(note) == "fillPreviewClone")
        .collect();
    assert_eq!(filled, [&json!(["fillPreviewClone", "/clone-1"])]);
}

#[test]
fn a_preview_clone_that_is_no_project_starts_no_search() {
    let world = World {
        no_project: true,
        ..World::default()
    };
    let runs = Runs::for_developers(
        FakeApp::new(world, Platform::Windows),
        &["--ephemeral", "--cwd=/repo/.kangentic/worktrees/7"],
    );
    runs.start();
    assert!(
        !runs
            .names()
            .contains(&"retrieval.startForProject".to_owned())
    );
}

#[test]
fn a_window_that_cannot_be_made_again_is_told_to_no_part() {
    let runs = runs_with(failing(&["window"]));
    runs.program.rebuild_main_window().unwrap_err();
    assert_eq!(runs.names().last().map(String::as_str), Some("window"));
}

#[test]
fn an_event_of_a_window_that_is_still_being_made_does_nothing() {
    let runs = runs_with(World {
        fires_while_made: true,
        ..World::default()
    });
    runs.start();
    let names = runs.names();
    assert!(!names.contains(&"show".to_owned()), "{names:?}");
}

#[test]
fn a_window_is_shown_once() {
    let runs = runs_with(World::default());
    runs.start();
    runs.send(WindowEvent::ReadyToShow);
    assert!(runs.names().contains(&"show".to_owned()));
    runs.send(WindowEvent::ReadyToShow);
    assert!(runs.done().is_empty());
}

/// The original has both in one listener, so the first that throws skips the second.
#[test]
fn lanes_that_cannot_be_destroyed_keep_the_other_windows() {
    let runs = runs_with(failing(&["destroyAllLanes"]));
    runs.start();
    runs.done();
    runs.send(WindowEvent::Closed);
    let done = runs.done();
    assert!(!done.iter().any(|note| name_of(note) == "popOut.destroyAll"));
    assert_eq!(app_errors(&done).len(), 1, "{done:?}");
}

#[test]
fn a_page_that_cannot_be_loaded_again_is_reported() {
    let runs = runs_with(World::default());
    runs.start();
    runs.window().unwrap().0.fails_to_load.set(true);
    runs.done();
    crashed(&runs);
    let errors = app_errors(&runs.done());
    assert_eq!(errors.len(), 2, "the death, and the load: {errors:?}");
}

#[test]
fn a_dialog_about_a_dead_page_that_cannot_be_shown_is_written_to_the_log() {
    let (_listening, lines) = crate::testing::listen();
    let runs = runs_with(World {
        dialog_fails: true,
        ..World::default()
    });
    runs.start();
    for _ in 0..=kangentic_diagnostics::crashes::renderer_recovery::RENDERER_RELOAD_MAX {
        crashed(&runs);
    }
    let lines = lines.lock().unwrap();
    assert!(
        lines.iter().any(|line| line
            == "[APP] Failed to show the renderer-recovery-failed dialog: no window to show it in"),
        "{lines:?}"
    );
}

#[test]
fn a_late_load_of_a_closed_window_titles_nothing() {
    let runs = runs_with(World::default());
    runs.start();
    runs.send(WindowEvent::Closed);
    runs.done();
    runs.send(WindowEvent::FinishedLoading);
    assert!(!runs.names().contains(&"setTitle".to_owned()));
}

#[test]
fn a_window_of_a_task_worktree_has_the_number_of_the_task() {
    let app = FakeApp::new(World::default(), Platform::Linux);
    let arguments = [
        "app".to_owned(),
        "--cwd=/repo/.kangentic/worktrees/spare_0a1b2c3d".to_owned(),
    ];
    let facts = ProgramFacts {
        is_packaged: true,
        launch: LaunchArguments::parse(&arguments),
        ..facts(&app.world, app.platform)
    };
    let runs = Runs::new(app, facts);
    runs.start();
    runs.done();
    runs.send(WindowEvent::FinishedLoading);
    assert!(runs.done().contains(&json!(["setTitle", "Kangentic - #7"])));
}

#[test]
fn a_step_that_fails_in_an_event_is_reported() {
    let runs = runs_with(failing(&["noteAppFocus"]));
    runs.program.focus_changed(true);
    let errors = app_errors(&runs.done());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["source"], "uncaughtException");
}

#[test]
fn work_that_nobody_waits_for_is_reported_when_it_fails() {
    let runs = runs_with(failing(&["census.onSpellStart"]));
    runs.program.memory_is_low();
    runs.tasks.run();
    let errors = app_errors(&runs.done());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["source"], "unhandledRejection");
}

#[test]
fn a_quit_hears_no_more_of_the_memory() {
    let runs = runs_with(World::default());
    runs.shutdown.set();
    runs.program.memory_sampled(&memory_sample());
    runs.program.memory_is_low();
    assert!(runs.done().is_empty());
}

#[test]
fn the_power_of_the_computer_is_not_heard_before_the_start() {
    let runs = runs_with(World::default());
    runs.program.power_event(PowerEvent::Resume);
    assert!(runs.done().is_empty());
}

#[test]
fn a_developer_flag_is_read_from_the_settings_of_the_app() {
    let config = json!({ "developer": { "previewEvalEnabled": true } });
    let runs = runs_with(World {
        config: config.as_object().unwrap().clone(),
        ..World::default()
    });
    assert!(
        runs.program
            .developer_flag(DeveloperFlagKey::PreviewEvalEnabled)
    );
}

#[test]
fn a_start_after_the_card_killed_the_last_run_says_so_to_the_page() {
    let at = iso_time(NOW - 1_000);
    let death = json!({ "reason": "crashed", "exitCode": -1, "at": at });
    let runs = runs_with(World {
        gpu: Some(json!({
            "reason": "crashed", "exitCode": -1, "count": 3, "firstAt": at, "lastAt": at,
            "appVersion": "0.74.0", "deaths": vec![death; 3],
        })),
        previous_run: Some(json!({ "exit": "abrupt", "lastAliveAt": at })),
        ..World::default()
    });
    assert_eq!(runs.program.prepare().unwrap(), Prepared::GoOn);
    assert!(runs.program.gpu_notice_waits.get());
}

/// A run that ended with the card given up on, and no process of it seen to exit.
#[test]
fn a_fallback_with_no_exit_is_reported_as_one() {
    let at = iso_time(NOW - 1_000);
    let runs = runs_with(World {
        gpu: Some(json!({
            "reason": "gpu-fallback", "count": 0, "firstAt": at, "lastAt": at,
            "appVersion": "0.74.0", "deaths": [],
            "modeChanges": [{ "at": at, "compositing": "disabled_software", "webgl": "disabled" }],
        })),
        previous_run: Some(json!({ "exit": "abrupt", "lastAliveAt": at })),
        ..World::default()
    });
    let props = UmamiProps::from([("lastRunExit".to_owned(), PropValue::from("abrupt"))]);
    // The record counts as one of an earlier run, and this one began at `NOW`.
    runs.program
        .report_pending_gpu_escalation(&props)
        .now_or_never()
        .unwrap();
    let done = runs.done();
    let report = done
        .iter()
        .find(|note| name_of(note) == "reportHandledError")
        .unwrap();
    assert_eq!(
        report[1],
        "GPU left hardware acceleration with no GPU process exit reported"
    );
    assert_eq!(report[4], json!(["gpu-process", "no-exit-reported"]));
}

#[test]
fn a_search_for_old_processes_that_fails_is_written_to_the_log() {
    let (_listening, lines) = crate::testing::listen();
    let app = FakeApp::new(failing(&["reapWorktreeElectronZombies"]), Platform::Windows);
    let runs = Runs::for_developers(app, &[]);
    runs.start();
    let lines = lines.lock().unwrap();
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("[REAPER] scan failed: ")),
        "{lines:?}"
    );
}

/// Failures of a write of the settings, which these tests have none of.
struct NoWriteFailures;

impl kangentic_config::outside::ErrorReports for NoWriteFailures {
    fn report(
        &self,
        _: &'static str,
        _: &kangentic_error_reporting::handled_error_copy::CaughtError,
        _: kangentic_config::outside::ReportTags,
        _: kangentic_config::outside::ReportLevel,
    ) {
    }

    fn send(&self, _: kangentic_config::outside::HandledReport) {}
}

/// The settings of an app whose data is in this folder.
fn settings_in(folder: &std::path::Path) -> kangentic_config::config::ConfigManager {
    use kangentic_config::config::{
        AppPaths, ConfigManager, LaunchEnvironment, SettingsOutside, WriteFailureNotices,
    };
    let inside = |name: &str| folder.join(name).display().to_string();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(inside("data")),
        app_data: Some(inside("app-data")),
        home: inside("home"),
    })
    .unwrap();
    std::fs::create_dir_all(paths.config_dir()).unwrap();
    let stored = r#"{ "developer": { "previewInspectionServer": false, "stallProfiler": false } }"#;
    std::fs::write(paths.config_file(), stored).unwrap();
    let notices = Arc::new(WriteFailureNotices::new(Arc::new(NoWriteFailures)));
    let writer =
        crate::files::JsonFiles::new(Arc::new(crate::files::LocalJsonDisk), notices.clone());
    let reads =
        crate::files::OpenReads::new(Platform::current(), Arc::new(crate::files::LocalReads));
    ConfigManager::new(
        paths,
        SettingsOutside {
            disk: Arc::new(kangentic_config::disk::LocalDisk),
            writer: Arc::new(writer),
            open_reads: Arc::new(reads),
            notices,
            now: Arc::new(std::time::Instant::now),
            timer: Arc::new(|_, _| {}),
            platform: Platform::current().as_str(),
            runtime: tokio::runtime::Handle::current(),
        },
    )
}

#[tokio::test]
async fn the_developer_tools_of_the_app_read_its_settings_once_installed() {
    use crate::running::developer::ToolsForDevelopers;
    use crate::running::developer::tests::{Machine, Open};
    use crate::running::outside::DeveloperTools;

    let folder = tempfile::tempdir().unwrap();
    let app = FakeApp::new(World::default(), Platform::Windows);
    let runs = Runs::for_developers(app.clone(), &["--cwd=/worktree"]);
    let machine = Arc::new(Machine::default());
    let tools = ToolsForDevelopers::new(
        ProgramFacts {
            is_dev: true,
            launch: LaunchArguments::parse(&["--cwd=/worktree".to_owned()]),
            ..facts(&app.world, app.platform)
        },
        settings_in(folder.path()),
        machine.clone(),
        tokio::runtime::Handle::current(),
        Box::new(|_| Ok(())),
    );
    tools.install(&runs.program).unwrap();
    let installed = machine.done();
    assert!(!installed.is_empty(), "the tools have begun");
    // The stored settings turn the server off, so an open project gets none.
    tools.refresh(Some(&Open));
    let refreshed = machine.done();
    assert!(
        !refreshed.iter().any(|note| note.starts_with("lockfile")),
        "{refreshed:?}"
    );
}

/// A program for a test of a part that only takes one.
pub(crate) fn a_program() -> Rc<Program> {
    runs_with(World::default()).program
}
