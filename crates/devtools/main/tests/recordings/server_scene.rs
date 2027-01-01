//! An app and a window made of a script, for the routes of the inspection server. `fixtures/record-server.ts`
//! plays the same scenes for the original.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_browser_cdp::{
    CommandError, CpuSpeedLimit, DevTools, EventListener, FrameOptions, FrameReply, Host,
    HostGapMark, Machine, Page, PageDriver, PageEvent, Reply as PageReply, ShotFolder,
    Subscription, Surface, WindowState,
};
use kangentic_browser_sessions::cookies::{CookieJar, CookieJarError};
use kangentic_devtools::cookie_jars::{BrowserProfiles, CookieJars};
use kangentic_devtools::lag::host::{
    LagJournalHost, LagJournalHostParts, StartupTimeline, StartupTimelineSink,
};
use kangentic_devtools::lag::stall_profiler::{StallProfiler, StallProfilerParts};
use kangentic_devtools::reply::{Reply, Unexpected};
use kangentic_devtools::scroll_latency::{HostDiagnostics, HostError, ProcessorTimes};
use kangentic_devtools::server::app::{
    AppCommands, AppContext, CommandOutcome, InspectedApp, InspectedSessions, MainWindow,
    NativeMenu, NativeMenuKind, SessionDimensions, SessionPipelineStats,
};
use kangentic_devtools::server::{InspectionParts, Inspector, frame_rows};
use kangentic_devtools::terminal::trace::TerminalTraceEvent;
use kangentic_devtools::workflow_launch::{McpAddress, WorkflowAgentStart};
use kangentic_diagnostics::clock::MeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::lag::round_trip_probe::HostRoundTripReading;
use kangentic_diagnostics::logs::append_queue::{AppendFiles, AppendQueue};
use kangentic_pty_output::buffer::grid::{Grid, GridLine, GridModes, MouseTracking, Screen, Style};
use kangentic_pty_output::buffer::headless_frame::GridSize;
use kangentic_pty_output::buffer::mode_reset::TerminalCursor;
use kangentic_shared_types::{Number, ProcessMetrics, Workflow};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep, sleep_until};

use crate::artifact_picture::Boards;
use crate::fakes::{Shots, TestData, Virtual, memory};
use crate::memory::MemoryFiles;

/// How the window answers a command. The first rule that fits and has turns left wins. The rest get `{}`, and
/// an expression `{ result: {} }`, which is `undefined`.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rule {
    on: String,
    /// Text the parameters have to hold.
    #[serde(default)]
    holds: String,
    value: Option<Value>,
    refuse: Option<String>,
    #[serde(default)]
    never: bool,
    after_ms: Option<u64>,
    times: Option<usize>,
}

/// What the app says about its sessions.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Held {
    rows: Vec<SessionDimensions>,
    raw: BTreeMap<String, String>,
    /// `None` for one that cannot be read.
    frames: BTreeMap<String, Option<String>>,
    pipeline: Vec<SessionPipelineStats>,
    activity: IndexMap<String, Value>,
    /// Reads that fail.
    broken: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConsoleLine {
    after_ms: u64,
    message: Value,
}

/// Opens a native menu a time after the mouse does this, or before anything with `before`.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MenuPlan {
    on: String,
    after_ms: u64,
    kind: NativeMenuKind,
    labels: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Scene {
    ask: String,
    /// The text of the request's body.
    body: String,
    rules: Vec<Rule>,
    no_window: bool,
    is_unsafe: bool,
    sessions: Option<Held>,
    /// The ids of the projects the app knows. No context at all without it.
    projects: Option<Vec<String>>,
    project_id: Option<String>,
    root: Option<String>,
    /// Lines the page wrote, a time after the one before.
    console: Vec<ConsoleLine>,
    trace: Vec<TerminalTraceEvent>,
    menu: Option<MenuPlan>,
    files: BTreeMap<String, String>,
    /// What the workflow engine and the index worker answer: `"absent"` for neither, or what the worker
    /// counted. Without it the engine answers and the worker fails.
    engines: Option<Value>,
}

impl Scene {
    fn has_no_engines(&self) -> bool {
        self.engines
            .as_ref()
            .is_some_and(|engines| engines == "absent")
    }
}

/// The native menu that is open, or opens at a later time. The time decides, because two timers of one
/// millisecond go off in any order.
#[derive(Clone)]
struct MenuSpot {
    open: Arc<Mutex<Option<NativeMenu>>>,
    clock: Virtual,
}

impl MenuSpot {
    fn opens(&self, plan: &MenuPlan, after_ms: u64) {
        let after_ms = i64::try_from(after_ms).unwrap();
        *self.open.lock().unwrap() = Some(NativeMenu {
            kind: plan.kind,
            labels: plan.labels.clone(),
            opened_at: Clock::now_ms(&self.clock) + after_ms,
        });
    }

    fn open(&self) -> Option<NativeMenu> {
        let menu = self.open.lock().unwrap().clone();
        menu.filter(|menu| menu.opened_at <= Clock::now_ms(&self.clock))
    }
}

/// The page, which keeps every command it got.
pub struct ScenePage {
    rules: Mutex<Vec<Rule>>,
    commands: Mutex<Vec<Value>>,
    listener: Mutex<Option<EventListener>>,
    menu: Option<MenuPlan>,
    menu_spot: MenuSpot,
    pub is_minimized: AtomicBool,
    pub is_destroyed: AtomicBool,
}

impl ScenePage {
    /// What this command was sent with, each time.
    pub fn sent(&self, method: &str) -> Vec<Value> {
        let commands = self.commands.lock().unwrap();
        let sent = commands.iter().filter(|command| command[0] == method);
        sent.map(|command| command[1].clone()).collect()
    }

    fn says(&self, method: &str, params: Value) {
        let event = PageEvent::Message {
            session: String::new(),
            method: method.to_owned(),
            params,
        };
        self.listener.lock().unwrap().as_ref().unwrap()(event);
    }

    /// Takes a turn of the rule that answers this command.
    fn rule(&self, method: &str, params: &Value) -> Option<Rule> {
        let text = params.to_string();
        let mut rules = self.rules.lock().unwrap();
        let fits = |rule: &&mut Rule| {
            rule.times != Some(0) && rule.on == method && text.contains(&rule.holds)
        };
        let rule = rules.iter_mut().find(fits)?;
        rule.times = rule.times.map(|times| times - 1);
        Some(rule.clone())
    }
}

impl DevTools for ScenePage {
    fn send(&self, _: &str, method: &str, params: Option<Value>) -> PageReply {
        let params = params.unwrap_or_default();
        self.commands.lock().unwrap().push(json!([method, params]));
        let is_menu_due =
            |plan: &&MenuPlan| method == "Input.dispatchMouseEvent" && params["type"] == *plan.on;
        if let Some(plan) = self.menu.as_ref().filter(is_menu_due) {
            self.menu_spot.opens(plan, plan.after_ms);
        }
        let Some(rule) = self.rule(method, &params) else {
            let is_expression = method == "Runtime.evaluate";
            let answer = if is_expression {
                json!({ "result": {} })
            } else {
                json!({})
            };
            return Box::pin(async { Ok(answer) });
        };
        let due = rule
            .after_ms
            .map(|after_ms| Instant::now() + Duration::from_millis(after_ms));
        Box::pin(async move {
            if rule.never {
                std::future::pending::<()>().await;
            }
            if let Some(due) = due {
                sleep_until(due).await;
            }
            match rule.refuse {
                Some(refusal) => Err(CommandError::new(refusal)),
                None => Ok(rule.value.unwrap_or_else(|| json!({}))),
            }
        })
    }

    fn listen(&self, listener: EventListener) -> Result<Subscription, CommandError> {
        *self.listener.lock().unwrap() = Some(listener);
        Ok(Subscription::new(()))
    }
}

impl Surface for ScenePage {
    fn is_destroyed(&self) -> bool {
        self.is_destroyed.load(Ordering::SeqCst)
    }

    fn window(&self) -> Option<WindowState> {
        Some(WindowState {
            minimized: self.is_minimized.load(Ordering::SeqCst),
            visible: true,
        })
    }

    fn take_frame(&self, _: FrameOptions) -> FrameReply {
        Box::pin(async {})
    }
}

impl Page for ScenePage {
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

/// The computer, with the clock of the test and the screenshots of the project in memory.
struct SceneMachine {
    clock: Virtual,
    files: Arc<MemoryFiles>,
}

impl Machine for SceneMachine {
    fn now(&self) -> Timestamp {
        Timestamp::from_millisecond(Clock::now_ms(&self.clock)).unwrap()
    }

    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        CpuSpeedLimit::None
    }

    fn host_gap_mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }

    fn shot_folder(&self) -> Option<ShotFolder> {
        let files = Arc::new(Shots(Arc::clone(&self.files)));
        Some(ShotFolder::new(Path::new("/repo"), files))
    }
}

/// The sessions, which keep what they were given.
#[derive(Default)]
struct Sessions {
    held: Held,
    written: Mutex<Vec<Value>>,
    ingested: Mutex<Vec<Value>>,
}

impl Sessions {
    fn read<T>(&self, name: &str, value: T) -> Result<T, Unexpected> {
        match self.held.broken.iter().any(|broken| broken == name) {
            true => Err(Unexpected("pty host restarting".to_owned())),
            false => Ok(value),
        }
    }
}

#[async_trait]
impl InspectedSessions for Sessions {
    fn session_ids(&self) -> Vec<String> {
        self.held.activity.keys().cloned().collect()
    }

    async fn terminal_dimensions(&self) -> Result<Vec<SessionDimensions>, Unexpected> {
        self.read("dimensions", self.held.rows.clone())
    }

    async fn raw_scrollback(&self, session_id: &str) -> Result<String, Unexpected> {
        self.read(
            "raw",
            self.held.raw.get(session_id).cloned().unwrap_or_default(),
        )
    }

    async fn serialized_frame(&self, session_id: &str) -> Result<String, Unexpected> {
        let frame = self.held.frames.get(session_id).cloned().flatten();
        let frame = frame.ok_or_else(|| Unexpected(format!("no frame of {session_id}")))?;
        // The original's emulator reads a frame on a timer, which is the same millisecond later there.
        sleep(Duration::from_millis(1)).await;
        Ok(frame)
    }

    async fn pipeline_stats(&self) -> Result<Vec<SessionPipelineStats>, Unexpected> {
        self.read("pipeline", self.held.pipeline.clone())
    }

    fn activity_stats(&self, session_id: &str) -> Value {
        self.held
            .activity
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }

    fn ingest_event(&self, session_id: &str, event: Value) -> Result<(), Unexpected> {
        self.ingested
            .lock()
            .unwrap()
            .push(json!([session_id, [event]]));
        Ok(())
    }

    fn write(&self, session_id: &str, data: &str) {
        self.written.lock().unwrap().push(json!([session_id, data]));
    }
}

#[async_trait]
impl HostDiagnostics for Sessions {
    async fn lag_report(&self) -> Result<Value, HostError> {
        Ok(json!({ "recentSpikes": [] }))
    }

    async fn arm_round_trip_probe(&self, _: Number) -> Result<(), HostError> {
        Err(HostError("no probe here".to_owned()))
    }

    async fn read_round_trip_probe(&self) -> Result<HostRoundTripReading, HostError> {
        Err(HostError("no probe here".to_owned()))
    }

    async fn cpu_profile(&self, _: Number, _: Duration) -> Result<String, HostError> {
        Err(HostError("no profiler here".to_owned()))
    }
}

struct NoTimes;

impl ProcessorTimes for NoTimes {
    fn read(&self) -> IndexMap<String, f64> {
        IndexMap::new()
    }
}

/// The commands agents call: `echo` answers with what it was given, and `fail` throws.
struct Commands {
    projects: Vec<String>,
}

#[async_trait]
impl AppCommands for Commands {
    async fn run(&self, project_id: &str, command: &str, params: Value) -> CommandOutcome {
        if !self.projects.iter().any(|known| known == project_id) {
            return CommandOutcome::UnknownProject;
        }
        match command {
            "echo" => {
                CommandOutcome::Answered(Some(json!({ "project": project_id, "params": params })))
            }
            "nothing" => CommandOutcome::Answered(None),
            "fail" => CommandOutcome::Failed("database is locked".to_owned()),
            _ => CommandOutcome::UnknownCommand,
        }
    }
}

struct NoWorkflows;

impl WorkflowAgentStart for NoWorkflows {
    fn mcp_server(&self, _: &str, _: &str) -> Option<McpAddress> {
        None
    }

    fn agent_prompt(&self) -> Option<String> {
        None
    }

    fn first_message(&self, _: &str, _: &Workflow, _: &str) -> Result<String, Unexpected> {
        Err(Unexpected("no workflow here".to_owned()))
    }
}

struct NoProfiles;

impl BrowserProfiles for NoProfiles {
    fn open(&self, _: &str) -> Result<Arc<dyn CookieJar>, CookieJarError> {
        Err(CookieJarError("no jar here".to_owned()))
    }
}

struct NoTimeline;

impl StartupTimeline for NoTimeline {
    fn set_sink(&self, _: Option<StartupTimelineSink>) {}
}

impl MeasuringClock for Virtual {
    fn now_ms(&self) -> i64 {
        Clock::now_ms(self)
    }

    fn elapsed_ms(&self) -> f64 {
        f64::from(i32::try_from(self.since_start()).unwrap())
    }
}

struct Cell(char, usize);

#[derive(Default)]
struct Row(Vec<Cell>);

impl GridLine for &Row {
    fn cell_count(&self) -> usize {
        self.0.len()
    }

    fn is_wrapped(&self) -> bool {
        false
    }

    fn width(&self, column: usize) -> usize {
        self.0[column].1
    }

    fn style(&self, _: usize) -> Style {
        Style::default()
    }

    fn push_text(&self, column: usize, text: &mut String) {
        text.push(self.0[column].0);
    }

    fn has_text(&self, _: usize) -> bool {
        true
    }
}

/// Reads plain text and nothing else: an emoji is two columns wide, and a full line goes on in the next. The
/// app's own grid is another crate's to prove.
struct PlainGrid {
    size: GridSize,
    lines: Vec<Row>,
}

impl PlainGrid {
    const fn new(size: GridSize) -> Self {
        Self {
            size,
            lines: Vec::new(),
        }
    }
}

impl Grid for PlainGrid {
    type Line<'a> = &'a Row;

    fn write(&mut self, text: &str) {
        for line in text.split("\r\n") {
            let (mut row, mut columns) = (Row::default(), 0);
            for character in line.chars() {
                let width = if character > '\u{ffff}' { 2 } else { 1 };
                if columns + width > self.size.columns {
                    self.lines.push(std::mem::take(&mut row));
                    columns = 0;
                }
                row.0.push(Cell(character, width));
                if width == 2 {
                    row.0.push(Cell(' ', 0));
                }
                columns += width;
            }
            self.lines.push(row);
        }
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        (self.size.columns, self.size.rows) = (columns, rows);
    }

    fn cut_alternate_lines(&mut self) {}

    fn columns(&self) -> usize {
        self.size.columns
    }

    fn rows(&self) -> usize {
        self.size.rows
    }

    fn active(&self) -> Screen {
        Screen::Normal
    }

    fn line_count(&self, _: Screen) -> usize {
        self.lines.len()
    }

    fn line(&self, _: Screen, index: usize) -> Option<&Row> {
        self.lines.get(index)
    }

    fn base(&self, _: Screen) -> usize {
        self.lines.len().saturating_sub(self.size.rows)
    }

    fn cursor(&self, _: Screen) -> TerminalCursor {
        TerminalCursor { row: 0, col: 0 }
    }

    fn margins(&self) -> (usize, usize) {
        (0, self.size.rows - 1)
    }

    fn style(&self) -> Style {
        Style::default()
    }

    fn modes(&self) -> GridModes {
        GridModes {
            application_cursor_keys: false,
            application_keypad: false,
            bracketed_paste: false,
            insert: false,
            origin: false,
            reverse_wraparound: false,
            send_focus: false,
            wraparound: true,
            mouse_tracking: MouseTracking::None,
            show_cursor: true,
        }
    }
}

/// The app of a scene.
pub struct SceneApp {
    scene: Scene,
    window: MainWindow,
    sessions: Option<Arc<Sessions>>,
    context: Option<AppContext>,
    menu_spot: MenuSpot,
    pub times_quit: AtomicUsize,
    /// How often the context was asked for.
    pub times_context_asked: AtomicUsize,
}

#[async_trait]
impl InspectedApp for SceneApp {
    fn main_window(&self) -> Option<MainWindow> {
        (!self.scene.no_window).then(|| self.window.clone())
    }

    fn allows_unsafe_operations(&self) -> bool {
        self.scene.is_unsafe
    }

    fn sessions(&self) -> Option<Arc<dyn InspectedSessions>> {
        self.sessions
            .clone()
            .map(|sessions| sessions as Arc<dyn InspectedSessions>)
    }

    fn project_root(&self) -> Option<String> {
        self.scene.root.clone()
    }

    fn project_id(&self) -> Option<String> {
        self.scene.project_id.clone()
    }

    fn context(&self) -> Option<AppContext> {
        self.times_context_asked.fetch_add(1, Ordering::SeqCst);
        self.context.clone()
    }

    fn version(&self) -> String {
        "0.0.0".to_owned()
    }

    fn quit(&self) {
        self.times_quit.fetch_add(1, Ordering::SeqCst);
    }

    fn run_on_main(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }

    fn process_metrics(&self) -> ProcessMetrics {
        let descriptors = json!({ "now": null, "latest": null, "peak": null, "kinds": null });
        let metrics = json!({
            "ts": "2026-01-01T00:00:00.000Z", "uptimeSec": 5, "platform": "linux", "arch": "x64",
            "versions": { "kangentic": "0.0.0", "electron": "", "node": "", "chrome": "" },
            "main": {
                "rssBytes": 1, "heapTotalBytes": 0, "heapUsedBytes": 0, "externalBytes": 0,
                "arrayBuffersBytes": 0, "descriptorTable": descriptors,
            },
            "processes": [],
        });
        serde_json::from_value(metrics).unwrap()
    }

    fn native_menu(&self) -> Option<NativeMenu> {
        self.menu_spot.open()
    }

    fn close_native_menu(&self) -> bool {
        self.menu_spot.open.lock().unwrap().take().is_some()
    }

    fn detail_owners(&self) -> Value {
        json!({ "owners": [] })
    }

    fn workflow_engine_stats(&self) -> Option<Map<String, Value>> {
        let ticks = json!({ "ticks": 3 });
        ticks
            .as_object()
            .cloned()
            .filter(|_| !self.scene.has_no_engines())
    }

    async fn retrieval_sync_work(&self) -> Option<Result<Value, Unexpected>> {
        match &self.scene.engines {
            None => Some(Err(Unexpected("the worker is busy".to_owned()))),
            Some(_) if self.scene.has_no_engines() => None,
            Some(work) => Some(Ok(work.clone())),
        }
    }

    fn terminal_trace(&self, session_id: Option<&str>) -> Vec<TerminalTraceEvent> {
        let is_asked =
            |entry: &&TerminalTraceEvent| session_id.is_none_or(|id| entry.session_id == id);
        self.scene.trace.iter().filter(is_asked).cloned().collect()
    }
}

/// A scene that is set up and ready to be asked.
pub struct Stage {
    pub app: Arc<SceneApp>,
    pub page: Arc<ScenePage>,
    pub parts: InspectionParts,
    pub files: Arc<MemoryFiles>,
    pub queue: AppendQueue,
    clock: Virtual,
    _data: Option<TestData>,
}

impl Stage {
    /// A scene in the words of the recording.
    pub async fn of(scene: Value) -> Self {
        Self::open(serde_json::from_value(scene).unwrap()).await
    }

    pub async fn open(scene: Scene) -> Self {
        let clock = Virtual::new();
        let files = memory(&scene.files);
        let menu_spot = MenuSpot {
            open: Arc::default(),
            clock,
        };
        let page = Arc::new(ScenePage {
            rules: Mutex::new(scene.rules.clone()),
            commands: Mutex::default(),
            listener: Mutex::default(),
            menu: scene.menu.clone(),
            menu_spot: menu_spot.clone(),
            is_minimized: AtomicBool::new(false),
            is_destroyed: AtomicBool::new(false),
        });
        let machine = Arc::new(SceneMachine {
            clock,
            files: Arc::clone(&files),
        });
        let driver = PageDriver::new(
            Arc::clone(&page) as Arc<dyn Page>,
            machine,
            Handle::current(),
        );
        assert!(driver.attach());
        page.commands.lock().unwrap().clear();
        for line in &scene.console {
            sleep(Duration::from_millis(line.after_ms)).await;
            page.says("Console.messageAdded", json!({ "message": line.message }));
        }
        if let Some(plan) = scene.menu.as_ref().filter(|plan| plan.on == "before") {
            menu_spot.opens(plan, 0);
            sleep(Duration::from_millis(plan.after_ms)).await;
        }

        let data = scene.projects.as_ref().map(|_| TestData::new());
        let context = data.as_ref().map(|test| AppContext {
            data: test.data.clone(),
            workflow_start: Arc::new(NoWorkflows),
            artifacts: Arc::new(Boards::default()),
            commands: Arc::new(Commands {
                projects: scene.projects.clone().unwrap_or_default(),
            }),
        });
        let sessions = scene.sessions.clone().map(|held| {
            Arc::new(Sessions {
                held,
                ..Sessions::default()
            })
        });
        let app = Arc::new(SceneApp {
            window: MainWindow {
                page: driver,
                surface: Arc::clone(&page) as Arc<dyn Surface>,
            },
            scene,
            sessions,
            context,
            menu_spot,
            times_quit: AtomicUsize::new(0),
            times_context_asked: AtomicUsize::new(0),
        });
        let queue = AppendQueue::new(
            Arc::clone(&files) as Arc<dyn AppendFiles>,
            Handle::current(),
        );
        Self {
            parts: parts(&files, clock, &queue),
            app,
            page,
            files,
            queue,
            clock,
            _data: data,
        }
    }

    pub fn inspected(&self) -> Arc<dyn InspectedApp> {
        Arc::clone(&self.app) as Arc<dyn InspectedApp>
    }

    pub async fn ask(&self, ask: &str, body: &str) -> Reply {
        let (method, target) = ask.split_once(' ').unwrap();
        let inspector = Inspector::new(self.inspected(), self.parts.clone(), 4321);
        inspector
            .answer(method, target, body.as_bytes().to_vec())
            .await
    }

    /// Asks what the scene asks, and says what the recording says about it.
    pub async fn play(&self) -> Value {
        let reply = self.ask(&self.app.scene.ask, &self.app.scene.body).await;
        let took = regex::Regex::new(r#""durationMs":[\d.e-]+"#).unwrap();
        let sessions = self.app.sessions.clone().unwrap_or_default();
        json!({
            "at": self.clock.since_start(),
            "status": reply.status,
            // How long a step took is this computer's own.
            "text": took.replace_all(&reply.text(), "\"durationMs\":0"),
            "commands": *self.page.commands.lock().unwrap(),
            "written": *sessions.written.lock().unwrap(),
            "ingested": *sessions.ingested.lock().unwrap(),
        })
    }
}

fn parts(files: &Arc<MemoryFiles>, clock: Virtual, queue: &AppendQueue) -> InspectionParts {
    let on_disk = || Arc::clone(files) as Arc<dyn Files>;
    let measuring = || Arc::new(clock) as Arc<dyn MeasuringClock>;
    let profile_directory = "/config/stall-profiles".to_owned();
    let monitor = Arc::new(LagMonitor::new(measuring()));
    let stall_profiler = Arc::new(StallProfiler::new(StallProfilerParts {
        profiles: None,
        monitor: Arc::clone(&monitor),
        clock: measuring(),
        files: on_disk(),
        platform: Platform::Linux,
        directory: profile_directory.clone(),
    }));
    let journal = LagJournalHost::new(LagJournalHostParts {
        monitor: Arc::clone(&monitor),
        stall_profiler: Arc::clone(&stall_profiler),
        startup: Arc::new(NoTimeline),
        page: Arc::new(|| None),
        queue: queue.clone(),
        files: on_disk(),
        clock: Arc::new(clock),
    });
    InspectionParts {
        cookie_jars: CookieJars {
            profiles: Arc::new(NoProfiles),
            files: on_disk(),
            clock: Arc::new(clock),
            platform: Platform::Linux,
            user_data: "/data".to_owned(),
        },
        monitor,
        stall_profiler,
        journal: Arc::new(journal),
        census: None,
        processor_times: Arc::new(NoTimes),
        frame_rows: Arc::new(|frame, columns, rows| {
            frame_rows(PlainGrid::new, frame, columns, rows)
        }),
        files: on_disk(),
        clock: Arc::new(clock),
        platform: Platform::Linux,
        profile_directory,
        page_behind: Arc::new(|| None),
    }
}
