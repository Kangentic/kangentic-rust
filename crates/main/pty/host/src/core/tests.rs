//! The cases of the original's tests of its core, over made-up terminals. Everything goes in and comes out as the
//! JSON the app sees.
//!
//! What they leave out has no counterpart: the wait for a pid that comes late, the second start of a terminal
//! whose output never connected, an answer that fails, and a parser that throws.

mod app_nap;
mod backpressure;
mod development;
mod handle;
mod history_view;
mod in_process;
mod output;
mod ports;
mod questions;
mod reaps;
mod roots;
pub(crate) mod screen;
mod terminals;
mod windows;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_core_link::Terminals;
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::lag::round_trip_probe::RoundTripProbe;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::helper_server::PtyCore;
use kangentic_remote_link::link::{PortInput, PortListener, RendererPort};
use kangentic_remote_link::protocol::messages::{PortMessage, PtyCommand};
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use self::screen::ScreenGrid;
use super::agent::TerminalAgent;
use super::handle::PtyHostCore;
use super::terminal::{
    StartFailure, StartedTerminal, Terminal, TerminalExit, TerminalFeed, TerminalStart,
    TerminalStarter,
};
use super::{
    Core, CoreDeps, CoreParts, CreateAppNap, CreateReaper, ListAll, LoadOrphanApi, PromptDrafts,
    TraceTerminal, Transcripts,
};
use crate::handled_errors::{EmitEvent, HostHandledErrors};
use crate::lock;
use crate::protocol::{QueuedMethod, WriteOrigin};
use crate::spawn::service::LocalSpawnService;
use crate::spawn::testing::{FakeProcesses, settle, starter_over};

const WINDOW: u64 = 1;
/// The pid of the first terminal. Each later one has the next.
const ROOT_PID: u32 = 4242;
const START_MS: i64 = 1_900_000_000_000;

type Called = Rc<RefCell<Vec<String>>>;
type OnWrite = Box<dyn Fn(&str)>;

/// A terminal a test plays.
struct FakeTerminal {
    pid: u32,
    /// `write x`, `kill`, `resize 80x24` and `release`, in order.
    called: Called,
    has_ended: Cell<bool>,
    kill_error: RefCell<Option<RemoteError>>,
    /// Fails the next write, which it then does not note.
    write_error: Cell<Option<io::Error>>,
    output: RefCell<Option<mpsc::Sender<Vec<u8>>>>,
    exited: Cell<Option<oneshot::Sender<TerminalExit>>>,
    input_failed: Cell<Option<oneshot::Sender<io::Error>>>,
    /// Hears what is typed.
    on_write: RefCell<Option<OnWrite>>,
    asks_the_host: bool,
}

impl FakeTerminal {
    /// Prints at once, for a test that settles later.
    fn print(&self, text: &str) {
        let output = self.output.borrow();
        output
            .as_ref()
            .unwrap()
            .try_send(text.as_bytes().to_vec())
            .unwrap();
    }

    fn called(&self) -> Vec<String> {
        self.called.borrow().clone()
    }

    fn written(&self) -> Vec<String> {
        let called = self.called.borrow();
        let written = called.iter().filter_map(|call| call.strip_prefix("write "));
        written.map(str::to_owned).collect()
    }

    fn count(&self, call: &str) -> usize {
        self.called
            .borrow()
            .iter()
            .filter(|called| *called == call)
            .count()
    }
}

impl Terminal for FakeTerminal {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn write(&self, data: &str) -> io::Result<()> {
        if let Some(error) = self.write_error.take() {
            return Err(error);
        }
        self.called.borrow_mut().push(format!("write {data}"));
        if let Some(on_write) = &*self.on_write.borrow() {
            on_write(data);
        }
        Ok(())
    }

    fn is_open(&self) -> bool {
        true
    }

    fn resize(&self, columns: u32, rows: u32) -> io::Result<()> {
        if self.has_ended.get() {
            return Err(io::Error::other(
                "Cannot resize a pty that has already exited",
            ));
        }
        self.called
            .borrow_mut()
            .push(format!("resize {columns}x{rows}"));
        Ok(())
    }

    fn kill(&self) -> Result<(), RemoteError> {
        self.called.borrow_mut().push("kill".to_owned());
        self.kill_error.borrow_mut().take().map_or(Ok(()), Err)
    }

    fn release(&self) {
        self.called.borrow_mut().push("release".to_owned());
    }

    fn asks_the_host(&self) -> bool {
        self.asks_the_host
    }
}

/// Starts a [`FakeTerminal`] each time.
#[derive(Clone, Default)]
struct FakeTerminals {
    /// The program and size of every start.
    starts: Rc<RefCell<Vec<Value>>>,
    started: Rc<RefCell<Vec<Rc<FakeTerminal>>>>,
    failure: Rc<RefCell<Option<StartFailure>>>,
    /// Of the terminals from now on.
    ask_the_host: Rc<Cell<bool>>,
}

impl TerminalStarter for FakeTerminals {
    fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
        let TerminalStart {
            file,
            args,
            cwd,
            columns,
            rows,
            name,
            ..
        } = start;
        self.starts
            .borrow_mut()
            .push(json!([file, args, cwd, columns, rows, name]));
        if let Some(failure) = self.failure.borrow_mut().take() {
            return Err(failure);
        }
        let mut started = self.started.borrow_mut();
        let pid = ROOT_PID + u32::try_from(started.len()).unwrap();
        let (output, chunks) = mpsc::channel(4_096);
        let (exited, exit) = oneshot::channel();
        let (input_failed, failure) = oneshot::channel();
        let terminal = Rc::new(FakeTerminal {
            pid,
            called: Rc::default(),
            has_ended: Cell::default(),
            kill_error: RefCell::default(),
            write_error: Cell::default(),
            output: RefCell::new(Some(output)),
            exited: Cell::new(Some(exited)),
            input_failed: Cell::new(Some(input_failed)),
            on_write: RefCell::default(),
            asks_the_host: self.ask_the_host.get(),
        });
        started.push(Rc::clone(&terminal));
        Ok(StartedTerminal {
            terminal,
            feed: TerminalFeed {
                output: chunks,
                exited: exit,
                input_failed: failure,
            },
        })
    }
}

type Events = Arc<Mutex<Vec<Value>>>;

/// The port of one window. A clone is the end in the window.
#[derive(Clone, Default)]
struct FakePort {
    received: Events,
    /// Also gets what the port gets, so a test sees the order among all that leaves the core.
    all: Option<Events>,
    listener: Arc<Mutex<Option<PortListener>>>,
    /// Lives as long as the end in the host.
    end: Arc<Mutex<Option<std::sync::Weak<()>>>>,
}

struct HostEnd {
    port: FakePort,
    _alive: Arc<()>,
}

impl RendererPort for HostEnd {
    fn post_message(&self, message: PortMessage) {
        let message = Value::Object(message.0);
        if let Some(all) = &self.port.all {
            lock(all).push(message.clone());
        }
        lock(&self.port.received).push(message);
    }

    fn listen(&self, listener: PortListener) {
        *lock(&self.port.listener) = Some(listener);
    }
}

impl FakePort {
    fn host_end(&self) -> Arc<dyn RendererPort> {
        let alive = Arc::new(());
        *lock(&self.end) = Some(Arc::downgrade(&alive));
        Arc::new(HostEnd {
            port: self.clone(),
            _alive: alive,
        })
    }

    fn is_closed(&self) -> bool {
        let end = lock(&self.end);
        end.as_ref().is_none_or(|end| end.strong_count() == 0)
    }

    async fn send(&self, message: Value) {
        let Value::Object(message) = message else {
            panic!("a port carries objects");
        };
        self.tell(PortInput::Message(PortMessage(message))).await;
    }

    async fn types(&self, session_id: &str, data: &str) {
        self.send(json!({ "type": "write", "sessionId": session_id, "data": data }))
            .await;
    }

    async fn acknowledges(&self, bytes: usize) {
        self.send(json!({ "type": "ack", "sessionId": "session-1", "bytes": bytes }))
            .await;
    }

    async fn disconnects(&self) {
        self.tell(PortInput::Closed).await;
    }

    async fn tell(&self, input: PortInput) {
        if let Some(listener) = &*lock(&self.listener) {
            listener(input);
        }
        settle().await;
    }

    fn received(&self) -> Vec<Value> {
        lock(&self.received).clone()
    }
}

/// `PromptDraftLedger`, as far as the cases use it.
#[derive(Default)]
pub(crate) struct Drafts(HashMap<String, String>);

impl PromptDrafts for Drafts {
    fn record(&mut self, session_id: &str, data: &str, origin: WriteOrigin) {
        let draft = self.0.entry(session_id.to_owned()).or_default();
        let is_command = data.starts_with('\x1b') && data != "\x1b\r";
        for character in data.chars().filter(|_| !is_command) {
            match character {
                '\r' | '\n' | '\x03' => draft.clear(),
                '\x7f' | '\x08' => drop(draft.pop()),
                '\0'..='\x1f' => {}
                _ if origin == WriteOrigin::User => draft.push(character),
                _ => {}
            }
        }
    }

    fn get(&self, session_id: &str) -> Option<String> {
        self.0
            .get(session_id)
            .filter(|draft| !draft.is_empty())
            .cloned()
    }

    fn clear(&mut self, session_id: &str) {
        self.0.remove(session_id);
    }
}

/// Keeps the transcripts, and lets go of a project when the test says so.
#[derive(Default)]
struct KeptTranscripts {
    kept: RefCell<Vec<(String, String, String)>>,
    closing: RefCell<Vec<(String, oneshot::Sender<()>)>>,
}

impl KeptTranscripts {
    fn text(&self) -> String {
        self.kept
            .borrow()
            .iter()
            .map(|(_, _, text)| text.as_str())
            .collect()
    }
}

impl Transcripts for KeptTranscripts {
    fn append(&self, project_id: &str, session_id: &str, text: &str) {
        let kept = (
            project_id.to_owned(),
            session_id.to_owned(),
            text.to_owned(),
        );
        self.kept.borrow_mut().push(kept);
    }

    fn close_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()> {
        let (closed, is_closed) = oneshot::channel();
        self.closing
            .borrow_mut()
            .push((project_id.to_owned(), closed));
        is_closed.map(|_| ()).boxed_local()
    }

    fn drain(&self) -> LocalBoxFuture<'static, ()> {
        async {}.boxed_local()
    }
}

/// The time of day. It goes on with tokio's clock, and a test can set it.
struct SetClock {
    started: Instant,
    start_ms: AtomicI64,
}

impl SetClock {
    fn elapsed_ms(&self) -> i64 {
        i64::try_from(self.started.elapsed().as_millis()).unwrap()
    }

    fn set(&self, now_ms: i64) {
        self.start_ms
            .store(now_ms - self.elapsed_ms(), Ordering::Relaxed);
    }
}

impl Clock for SetClock {
    fn now_ms(&self) -> i64 {
        self.start_ms.load(Ordering::Relaxed) + self.elapsed_ms()
    }
}

/// What a test wants other than usual.
struct Setup {
    platform: Platform,
    start_ms: i64,
    coalesce_ms: u64,
    agent: Option<Rc<dyn TerminalAgent>>,
    load_orphan_api: Option<LoadOrphanApi>,
    list_processes: ListAll,
    list_before_kill: Option<ListAll>,
    create_reaper: Option<CreateReaper>,
    create_app_nap: Option<CreateAppNap>,
    is_alive: Rc<dyn Fn(u32) -> bool>,
    /// Hears the events too.
    also_emit: Option<EmitEvent>,
    windows: Option<Arc<Terminals>>,
    trace: Option<TraceTerminal>,
}

fn no_processes() -> LocalBoxFuture<'static, Vec<ProcessInfo>> {
    async { Vec::new() }.boxed_local()
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            platform: Platform::Linux,
            start_ms: START_MS,
            coalesce_ms: 0,
            agent: None,
            load_orphan_api: None,
            list_processes: Box::new(no_processes),
            list_before_kill: None,
            create_reaper: None,
            create_app_nap: None,
            is_alive: Rc::new(|_| false),
            also_emit: None,
            windows: None,
            trace: None,
        }
    }
}

struct Rig {
    handle: PtyHostCore,
    core: Rc<Core<ScreenGrid>>,
    events: Events,
    terminals: FakeTerminals,
    transcripts: Rc<KeptTranscripts>,
    clock: Arc<SetClock>,
    port: FakePort,
    batches: Arc<Mutex<Vec<QueuedMethod>>>,
}

fn rig() -> Rig {
    rig_with(Setup::default())
}

fn rig_with(mut setup: Setup) -> Rig {
    let events = Events::default();
    let all = Arc::clone(&events);
    let also_emit = setup.also_emit.take();
    let emit: EmitEvent = Arc::new(move |event| {
        lock(&all).push(serde_json::to_value(&event).unwrap());
        if let Some(emit) = &also_emit {
            emit(event);
        }
    });
    let clock = Arc::new(SetClock {
        started: Instant::now(),
        start_ms: AtomicI64::new(setup.start_ms),
    });
    let terminals = FakeTerminals::default();
    let transcripts = Rc::<KeptTranscripts>::default();
    let batches = Arc::<Mutex<Vec<QueuedMethod>>>::default();
    let starts = Box::new(terminals.clone());
    let kept = Rc::clone(&transcripts) as Rc<dyn Transcripts>;
    let clock_of_day = Arc::clone(&clock) as Arc<dyn Clock>;
    let parts = parts_of(setup, emit, clock_of_day, starts, kept, &batches);
    let (handle, core) = PtyHostCore::start_here(parts);
    let port = FakePort {
        all: Some(Arc::clone(&events)),
        ..FakePort::default()
    };
    handle.attach_renderer_port(WINDOW, port.host_end());
    Rig {
        handle,
        core,
        events,
        terminals,
        transcripts,
        clock,
        port,
        batches,
    }
}

/// The parts of a core with a real clock, for the tests of the host around it.
pub(crate) fn parts_with(
    emit: EmitEvent,
    windows: Option<Arc<Terminals>>,
    terminals: Box<dyn TerminalStarter>,
) -> CoreParts<ScreenGrid> {
    let setup = Setup {
        windows,
        ..Setup::default()
    };
    let clock = Arc::new(kangentic_agent_common::clock::SystemClock);
    let transcripts = Rc::<KeptTranscripts>::default();
    parts_of(setup, emit, clock, terminals, transcripts, &Arc::default())
}

fn parts_of(
    setup: Setup,
    emit: EmitEvent,
    clock: Arc<dyn Clock>,
    terminals: Box<dyn TerminalStarter>,
    transcripts: Rc<dyn Transcripts>,
    batches: &Arc<Mutex<Vec<QueuedMethod>>>,
) -> CoreParts<ScreenGrid> {
    let starter = starter_over(&Arc::<FakeProcesses>::default(), setup.platform);
    let measuring = Arc::new(SystemMeasuringClock::default());
    let agent = setup.agent;
    let started = Arc::clone(batches);
    let deps = CoreDeps {
        platform: setup.platform,
        clock,
        errors: Arc::new(HostHandledErrors::new(Arc::clone(&emit))),
        emit: Arc::clone(&emit),
        resolve_agent: Box::new(move |_, _| agent.clone()),
        transcripts: Some(transcripts),
        coalesce: Duration::from_millis(setup.coalesce_ms),
        terminals,
        windows: setup.windows,
        own: Arc::clone(&starter.own),
        monitor: Arc::clone(&starter.monitor),
        programs: Rc::new(LocalSpawnService::new(emit, Arc::new(|_| None), starter)),
        load_orphan_api: setup.load_orphan_api,
        list_processes: setup.list_processes,
        list_before_kill: setup.list_before_kill,
        create_reaper: setup.create_reaper,
        batch_started: Arc::new(move |method| lock(&started).push(method)),
        is_alive: setup.is_alive,
        own_pids: vec![900, 901],
        // A development build has the trace and the probe, and a build for users neither.
        probe: Arc::new(RoundTripProbe::new(
            Arc::clone(&measuring) as Arc<_>,
            setup.trace.is_some(),
        )),
        probe_clock: measuring,
        trace: setup.trace,
    };
    CoreParts {
        new_grid: Box::new(ScreenGrid::new),
        drafts: Box::new(Drafts::default()),
        create_app_nap: setup.create_app_nap,
        deps,
    }
}

fn merged(mut base: Value, changes: Value) -> Value {
    let (Value::Object(members), Value::Object(changes)) = (&mut base, changes) else {
        panic!("both are objects");
    };
    members.extend(changes);
    base
}

/// `spawnParams(overrides)`
fn spawn_params(changes: Value) -> Value {
    let usual = json!({
        "ptyId": 1, "sessionId": "session-1", "projectId": "project-1", "agentName": null,
        "transient": false, "file": "bash", "args": [], "cwd": "/mock/project", "env": {},
        "cols": 120, "rows": 30, "carryoverFromSessionId": null, "agentSessionIdKnown": false,
    });
    merged(usual, changes)
}

/// `rawSpawnParams(overrides)`
fn raw_spawn_params(changes: Value) -> Value {
    let usual = json!({
        "ptyId": 9, "file": "claude", "args": ["--safe-mode"], "cwd": "/mock/scratch", "env": {},
        "cols": 120, "rows": 40, "name": "xterm-256color",
    });
    merged(usual, changes)
}

/// For a test that runs many cases, each with a time of its own.
fn paused_runtime() -> tokio::runtime::Runtime {
    let mut builder = tokio::runtime::Builder::new_current_thread();
    builder.enable_all().start_paused(true).build().unwrap()
}

/// Waits this long and lets everything that came due run.
async fn after(milliseconds: u64) {
    settle().await;
    tokio::time::sleep(Duration::from_millis(milliseconds)).await;
    settle().await;
}

/// Long enough for the 16 ms in which output is gathered.
async fn flush() {
    after(20).await;
}

impl Rig {
    async fn command(&self, command: Value) {
        let Value::Object(command) = command else {
            panic!("a command is an object");
        };
        self.handle.handle_command(PtyCommand(command));
        settle().await;
    }

    async fn ask(&self, method: &str, params: Value) -> Result<Value, RemoteError> {
        let answer = self.handle.handle_request(method, params).await;
        answer.map(Option::unwrap_or_default)
    }

    /// Asks, and answers with the value and never an error.
    async fn answer(&self, method: &str, params: Value) -> Value {
        self.ask(method, params).await.unwrap()
    }

    /// Starts the usual session, with changes, and answers its terminal.
    async fn spawn(&self, changes: Value) -> Rc<FakeTerminal> {
        let answer = self.answer("spawn", spawn_params(changes)).await;
        assert_eq!(answer["ok"], true, "{answer}");
        self.newest()
    }

    async fn spawn_raw(&self, changes: Value) -> Rc<FakeTerminal> {
        let answer = self.answer("spawnRaw", raw_spawn_params(changes)).await;
        assert_eq!(answer["ok"], true, "{answer}");
        self.newest()
    }

    fn newest(&self) -> Rc<FakeTerminal> {
        Rc::clone(self.terminals.started.borrow().last().unwrap())
    }

    async fn show(&self, session_ids: &[&str]) {
        let show =
            json!({ "type": "setRendererFocus", "rendererId": WINDOW, "sessionIds": session_ids });
        self.command(show).await;
    }

    async fn feed(&self, terminal: &FakeTerminal, text: &str) {
        terminal.print(text);
        settle().await;
    }

    /// Ends a terminal. On Windows that is told a second later.
    async fn exit(&self, terminal: &FakeTerminal, code: i64) {
        self.exit_with(terminal, code, None).await;
    }

    async fn exit_with(&self, terminal: &FakeTerminal, code: i64, signal: Option<i64>) {
        terminal.has_ended.set(true);
        // A Windows console stays open, so its output has no end.
        if !self.core.on_windows() {
            terminal.output.borrow_mut().take();
        }
        let exited = terminal.exited.take().unwrap();
        exited.send(TerminalExit { code, signal }).unwrap();
        settle().await;
    }

    fn all(&self) -> Vec<Value> {
        lock(&self.events).clone()
    }

    fn of(&self, kind: &str) -> Vec<Value> {
        let events = lock(&self.events);
        events
            .iter()
            .filter(|event| event["type"] == kind)
            .cloned()
            .collect()
    }

    fn kinds(&self) -> Vec<String> {
        let events = lock(&self.events);
        events.iter().map(|event| text(&event["type"])).collect()
    }

    fn forget_events(&self) {
        lock(&self.events).clear();
        lock(&self.port.received).clear();
    }

    /// Everything the windows were shown.
    fn shown(&self) -> String {
        self.of("data")
            .iter()
            .map(|event| text(&event["data"]))
            .collect()
    }

    /// The numbers of the pipeline of a session.
    async fn pipeline(&self, session_id: &str) -> Value {
        let diagnostics = self.answer("getDiagnostics", json!({})).await;
        let pipeline = diagnostics["pipeline"].as_array().unwrap();
        let of_session = |entry: &&Value| entry["sessionId"] == session_id;
        pipeline
            .iter()
            .find(of_session)
            .cloned()
            .unwrap_or_default()
    }

    async fn raw_scrollback(&self, session_id: &str) -> String {
        text(
            &self
                .answer("getRawScrollback", json!({ "sessionId": session_id }))
                .await,
        )
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn units(value: &Value) -> usize {
    usize::try_from(value.as_u64().unwrap()).unwrap()
}

fn object(value: Value) -> Map<String, Value> {
    let Value::Object(members) = value else {
        panic!("{value} is no object");
    };
    members
}
