//! How the developer tools come up, follow the settings and end, against the original's order of calls. The
//! cases of `tests/unit/devtools-install-terminal-trace.test.ts` are here too.

use std::error::Error;
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_devtools::terminal::composed_width_sampler::{ComposedSampleDimensions, ComposedSampleSource};
use kangentic_devtools::terminal::trace::{
    TerminalTraceEvent, TerminalTraceListener, TerminalTraceProcess, TerminalTraceSource,
};
use kangentic_devtools_screens::install::{
    Bridge, Devtools, DevtoolsContext, Launch, Machinery, TerminalRecorders, TerminalTrace,
};
use kangentic_diagnostics::append_queue::AppendQueue;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::runtime::Handle;
use tokio::task::yield_now;
use tokio::time::sleep;

/// The app of the recording. A step changes the parts it names.
#[derive(Default)]
struct App {
    project_root: Option<String>,
    project_id: Option<String>,
    worktree_path: Option<String>,
    window: bool,
    server: bool,
    profiler: bool,
    port: Option<u16>,
}

impl App {
    fn change(&mut self, change: &Map<String, Value>) {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        for (name, value) in change {
            match &**name {
                "projectRoot" => self.project_root = text(value),
                "projectId" => self.project_id = text(value),
                "worktreePath" => self.worktree_path = text(value),
                "window" => self.window = value.as_bool().unwrap(),
                "server" => self.server = value.as_bool().unwrap(),
                "profiler" => self.profiler = value.as_bool().unwrap(),
                "port" => self.port = value.as_u64().map(|port| port.try_into().unwrap()),
                other => unreachable!("the app has no {other}"),
            }
        }
    }
}

/// The app, and parts that note what is done with them.
#[derive(Default)]
struct Scene {
    app: Mutex<App>,
    is_profiling: Mutex<bool>,
    calls: Mutex<Vec<Value>>,
}

impl Scene {
    fn note(&self, call: Value) {
        self.calls.lock().unwrap().push(call);
    }
}

impl DevtoolsContext for Scene {
    fn project_root(&self) -> Option<String> {
        self.app.lock().unwrap().project_root.clone()
    }

    fn project_id(&self) -> Option<String> {
        self.app.lock().unwrap().project_id.clone()
    }

    fn worktree_path(&self) -> Option<String> {
        self.app.lock().unwrap().worktree_path.clone()
    }

    fn is_inspection_server_enabled(&self) -> bool {
        self.app.lock().unwrap().server
    }

    fn is_stall_profiler_enabled(&self) -> bool {
        self.app.lock().unwrap().profiler
    }

    fn is_ephemeral_preview(&self) -> bool {
        true
    }

    fn developer_flags(&self) -> IndexMap<String, bool> {
        let app = self.app.lock().unwrap();
        IndexMap::from([
            ("stallProfiler".to_owned(), app.profiler),
            ("inspectionServer".to_owned(), app.server),
        ])
    }
}

impl Machinery for Scene {
    fn listen_to_terminals(&self) {
        self.note(json!(["listen", { "file": "/config/logs/terminal-trace.jsonl" }]));
        self.note(json!(["listen", "sampler"]));
    }

    fn stop_sampling(&self) {
        self.note(json!(["dispose-sampler"]));
    }

    fn start_journal(&self, is_ephemeral_preview: bool, developer_flags: IndexMap<String, bool>) {
        self.note(json!(["start-journal", is_ephemeral_preview, developer_flags]));
    }

    fn stop_journal(&self, reason: &str) {
        self.note(json!(["stop-journal", reason]));
    }

    fn is_profiling(&self) -> bool {
        *self.is_profiling.lock().unwrap()
    }

    fn start_profiler(&self) {
        *self.is_profiling.lock().unwrap() = true;
        self.note(json!(["start-profiler", "/userData/stall-profiles"]));
    }

    fn stop_profiler(&self) {
        *self.is_profiling.lock().unwrap() = false;
        self.note(json!(["stop-profiler"]));
    }

    fn start_server(&self) -> Option<u16> {
        self.note(json!(["start-server"]));
        self.app.lock().unwrap().port
    }

    fn stop_server(&self) {
        self.note(json!(["stop-server"]));
    }

    fn write_lockfile(&self, bridge: &Bridge) {
        let Bridge {
            project_root,
            port,
            worktree_path,
            project_id,
        } = bridge;
        self.note(json!([
            "write-lockfile",
            project_root,
            port,
            worktree_path,
            project_id
        ]));
    }

    fn remove_lockfile(&self, project_root: &str) {
        self.note(json!(["remove-lockfile", project_root]));
    }

    fn attach_page(&self) {
        if self.app.lock().unwrap().window {
            self.note(json!(["attach-page"]));
        }
    }

    fn detach_page(&self) {
        if self.app.lock().unwrap().window {
            self.note(json!(["detach-page"]));
        }
    }
}

#[derive(Deserialize)]
struct Step {
    #[serde(rename = "do")]
    what: String,
    #[serde(default)]
    app: Map<String, Value>,
}

/// The recorded calls without what has no counterpart: the tracer of processes is not something to install, and
/// the facts of the journal are put together in `SystemMachinery`.
fn comparable(calls: &Value) -> Vec<Value> {
    let calls = calls.as_array().unwrap().iter();
    calls
        .filter(|call| call[0] != "trace-spawns")
        .map(|call| match call[0].as_str() {
            Some("start-journal") => {
                json!([
                    "start-journal",
                    call[2]["ephemeralPreview"],
                    call[2]["diagnostics"]
                ])
            }
            _ => call.clone(),
        })
        .collect()
}

#[tokio::test]
async fn the_tools_come_up_follow_the_settings_and_end_in_the_order_of_the_original() {
    let recording = load(env!("CARGO_MANIFEST_DIR"), "install-and-refresh");
    let [case] = &recording[..] else {
        unreachable!("one long run")
    };
    let recorded: Vec<Value> = serde_json::from_str(include_str!("../../fixtures/install-and-refresh.json"))
        .map(|file: Value| file["cases"][0]["output"].as_array().unwrap().clone())
        .unwrap();
    let scene = Arc::new(Scene::default());
    let mut devtools: Option<Devtools> = None;
    for (index, (step, expected)) in case
        .argument::<Vec<Step>>(0)
        .into_iter()
        .zip(recorded)
        .enumerate()
    {
        scene.app.lock().unwrap().change(&step.app);
        scene.calls.lock().unwrap().clear();
        match &*step.what {
            // The app installs them once, and has nothing to refresh before.
            "install" if devtools.is_none() => {
                let context = Arc::clone(&scene) as Arc<dyn DevtoolsContext>;
                let machinery = Arc::clone(&scene) as Arc<dyn Machinery>;
                devtools = Some(Devtools::install(context, machinery, &Handle::current()));
            }
            "install" => {}
            "turn" => {
                for _ in 0..5 {
                    yield_now().await;
                }
            }
            "refresh" => devtools.iter().for_each(Devtools::refresh),
            "refresh-twice" => {
                devtools.iter().for_each(Devtools::refresh);
                devtools.iter().for_each(Devtools::refresh);
            }
            "quit" => devtools.iter().for_each(Devtools::quit),
            other => unreachable!("no step does {other}"),
        }
        let calls = scene.calls.lock().unwrap().clone();
        assert_eq!(calls, comparable(&expected), "step {index}, {}", step.what);
    }
}

#[tokio::test]
async fn an_app_that_quits_at_once_starts_no_journal() {
    let scene = Arc::new(Scene::default());
    let context = Arc::clone(&scene) as Arc<dyn DevtoolsContext>;
    let machinery = Arc::clone(&scene) as Arc<dyn Machinery>;
    let devtools = Devtools::install(context, machinery, &Handle::current());
    devtools.quit();
    for _ in 0..5 {
        yield_now().await;
    }
    let calls = scene.calls.lock().unwrap();
    assert!(calls.iter().all(|call| call[0] != "start-journal"), "{calls:?}");
}

const SESSION: &str = "session-window";

/// A session, what happened to it, and the detail.
type Entry = (String, String, Map<String, Value>);

/// The trace, which keeps who listens and what is put in.
#[derive(Default)]
struct Trace {
    listeners: Mutex<Vec<TerminalTraceListener>>,
    recorded: Mutex<Vec<Entry>>,
}

impl TerminalTrace for Trace {
    fn add_listener(&self, listener: TerminalTraceListener) {
        self.listeners.lock().unwrap().push(listener);
    }

    fn record(&self, session_id: &str, event: &str, detail: Map<String, Value>, at_ms: i64) {
        assert!(at_ms > 0);
        let entry = (session_id.to_owned(), event.to_owned(), detail);
        self.recorded.lock().unwrap().push(entry);
    }
}

/// An agent that draws rows of 210 columns in a grid of 210.
#[derive(Default)]
struct Sessions {
    asked: Mutex<usize>,
}

#[async_trait]
impl ComposedSampleSource for Sessions {
    async fn terminal_dimensions(
        &self,
    ) -> Result<Vec<ComposedSampleDimensions>, Box<dyn Error + Send + Sync>> {
        *self.asked.lock().unwrap() += 1;
        Ok(vec![ComposedSampleDimensions {
            session_id: SESSION.to_owned(),
            pty_cols: Some(210),
            pty_rows: Some(48),
            last_cols: Some(210),
            last_rows: Some(48),
            in_alt_screen: true,
        }])
    }

    async fn raw_scrollback(&self, _: &str) -> Result<String, Box<dyn Error + Send + Sync>> {
        let row = format!("{}\r\n", "\u{2500}".repeat(210));
        Ok(format!("\u{1b}[?1049h{}", row.repeat(6)))
    }
}

struct Terminals {
    folder: TempDir,
    trace: Arc<Trace>,
    sessions: Arc<Sessions>,
    queue: AppendQueue,
    recorders: TerminalRecorders,
}

impl Terminals {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let trace = Arc::new(Trace::default());
        let sessions = Arc::new(Sessions::default());
        let queue = AppendQueue::new(Arc::new(SystemFiles), Handle::current());
        let launch = Launch {
            config_dir: folder.path().to_string_lossy().into_owned(),
            platform: Platform::current(),
            started_at_ms: 0,
            pid: 1,
            version: "0.0.0-test".to_owned(),
            runs_on: IndexMap::new(),
        };
        let source = Arc::clone(&sessions);
        let recorders = TerminalRecorders::new(
            Arc::clone(&trace) as Arc<dyn TerminalTrace>,
            Arc::new(move || Some(Arc::clone(&source) as Arc<dyn ComposedSampleSource>)),
            queue.clone(),
            &launch,
            Arc::new(SystemClock),
            Handle::current(),
        );
        recorders.listen();
        Self {
            folder,
            trace,
            sessions,
            queue,
            recorders,
        }
    }

    /// What the trace does with an entry it keeps.
    fn emit(&self, process: TerminalTraceProcess, event: &str, detail: &Value) {
        let entry = TerminalTraceEvent {
            ts: 1_791_987_904_120,
            source: TerminalTraceSource::Main,
            process,
            session_id: SESSION.to_owned(),
            event: event.to_owned(),
            detail: detail.as_object().cloned(),
        };
        for listener in &*self.trace.listeners.lock().unwrap() {
            listener(&entry);
        }
    }

    fn resize(&self) {
        let detail = json!({ "fromCols": 306, "toCols": 210, "fromRows": 19, "toRows": 48 });
        self.emit(TerminalTraceProcess::PtyHost, "pty-resize", &detail);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_of_the_trace_is_one_line_below_the_config_folder() {
    let terminals = Terminals::new();
    assert_eq!(terminals.trace.listeners.lock().unwrap().len(), 2);
    let detail = json!({ "origin": "desktop", "cols": 210, "rows": 48 });
    terminals.emit(TerminalTraceProcess::Main, "resize-applied", &detail);
    terminals.queue.wait_until_written();
    let file = terminals.folder.path().join("logs").join("terminal-trace.jsonl");
    let lines: Vec<Value> = fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let expected = json!({
        "ts": "2026-10-14T14:25:04.120Z", "process": "main", "sessionId": SESSION, "event": "resize-applied",
        "detail": detail,
    });
    assert_eq!(lines, [expected]);
}

/// The samples there are once there is one, or once `wait` is over.
async fn samples(terminals: &Terminals, wait: Duration) -> Vec<Entry> {
    let step = Duration::from_millis(20);
    for _ in 0..wait.as_millis() / step.as_millis() {
        if !terminals.trace.recorded.lock().unwrap().is_empty() {
            break;
        }
        sleep(step).await;
    }
    terminals.trace.recorded.lock().unwrap().clone()
}

#[tokio::test]
async fn a_resize_is_sampled_a_second_later() {
    let terminals = Terminals::new();
    terminals.resize();
    assert!(samples(&terminals, Duration::from_millis(300)).await.is_empty());
    let samples = samples(&terminals, Duration::from_secs(20)).await;
    let [(session_id, event, detail)] = &samples[..] else {
        unreachable!("one sample, not {samples:?}")
    };
    assert_eq!((&**session_id, &**event), (SESSION, "composed-sample"));
    let widths = ["composedCols", "ptyCols", "hostCols", "matchesPty"].map(|name| detail[name].clone());
    assert_eq!(widths, [json!(210), json!(210), json!(210), json!(true)]);
}

#[tokio::test]
async fn a_sample_that_waits_is_dropped_as_the_app_ends() {
    let terminals = Terminals::new();
    terminals.resize();
    sleep(Duration::from_millis(100)).await;
    terminals.recorders.dispose();
    assert!(samples(&terminals, Duration::from_millis(1_500)).await.is_empty());
    assert_eq!(*terminals.sessions.asked.lock().unwrap(), 0);
}
