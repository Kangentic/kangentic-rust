//! A host a test plays, and the app around the transport.

use std::cell::RefCell;
use std::fmt;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use indexmap::IndexMap;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::telemetry::HandledError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::memory::descriptor_table::{Descriptors, TableReading};
use kangentic_shared_types::DescriptorKind;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::super::*;
use crate::client::transport::HostAnswer;
use crate::processes::testing::TokioClock;
use crate::report::{PTY_HOST_STALL_AT_QUIT_FILE_NAME, ReportParts};
use crate::spawn::testing::FakeProcesses;
pub(super) use crate::spawn::testing::settle;

pub const EARLIER: &str = "an earlier line";
pub const HELD: &str = "[pty-host] event loop held 5 s in pty:headless-parse";
pub const NOT_SCHEDULED: &str = "[pty-host] process not scheduled for 6 s";

thread_local! {
    static LOGGED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Keeps what each thread logs. A test here runs on one thread.
struct Log;

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for Log {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        LOGGED.with_borrow_mut(|logged| logged.push(message.0));
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// Whether this thread logged a line with this in it.
pub fn has_logged(part: &str) -> bool {
    LOGGED.with_borrow(|logged| logged.iter().any(|line| line.contains(part)))
}

/// A clock that moves with the timers, and that can jump without them as it does over a sleep.
pub struct JumpingClock {
    steady: TokioClock,
    jumped_ms: AtomicI64,
}

impl JumpingClock {
    pub fn jump(&self, by_ms: i64) {
        self.jumped_ms.fetch_add(by_ms, Ordering::SeqCst);
    }
}

impl Clock for JumpingClock {
    fn now_ms(&self) -> i64 {
        self.steady.now_ms() + self.jumped_ms.load(Ordering::SeqCst)
    }
}

pub struct FakeHost {
    pid: u32,
    stderr: StderrTail,
    hear: HearHost,
    posted: Mutex<Vec<ToHost>>,
    pub takes_messages: AtomicBool,
    pub was_killed: AtomicBool,
}

impl HostProcess for FakeHost {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    fn post(&self, message: ToHost) -> io::Result<()> {
        if !self.takes_messages.load(Ordering::SeqCst) {
            return Err(io::Error::other("the channel is closed"));
        }
        lock(&self.posted).push(message);
        Ok(())
    }

    fn kill(&self) {
        self.was_killed.store(true, Ordering::SeqCst);
    }
}

impl FakeHost {
    pub fn says(&self, message: FromHost) {
        (self.hear)(HostNews::Message(message));
    }

    pub fn event(&self, event: HostEvent) {
        self.says(FromHost::Event(event));
    }

    pub fn answers(&self, id: u64, answer: Value) {
        let answer = Ok(Some(answer));
        self.says(FromHost::Reply { id, answer });
    }

    pub fn refuses(&self, id: u64, error: RemoteError) {
        let answer = Err(error);
        self.says(FromHost::Reply { id, answer });
    }

    pub fn exits(&self, code: i64) {
        (self.hear)(HostNews::Exited(Some(code)));
    }

    pub fn writes(&self, line: &str) {
        self.stderr.append_text(&format!("{line}\n"));
    }

    /// Its stderr ends when [`StderrTail::mark_stream_ended`] says so.
    pub fn keeps_stderr_open(&self) -> StderrTail {
        self.stderr.mark_stream_open();
        self.stderr.clone()
    }

    pub fn stderr_text(&self) -> String {
        self.stderr.snapshot()
    }

    pub fn first_message(&self) -> ToHost {
        lock(&self.posted)[0].clone()
    }

    /// What it was sent, each by its name.
    pub fn posted(&self) -> Vec<String> {
        let posted = lock(&self.posted);
        let name = |message: &ToHost| match message {
            ToHost::Init(_) => "init".to_owned(),
            ToHost::Command(command) => serde_json::to_value(command).unwrap()["type"]
                .as_str()
                .unwrap()
                .to_owned(),
            ToHost::Request { request, .. } => request.method().to_string(),
        };
        posted.iter().map(name).collect()
    }

    pub fn last_request(&self) -> u64 {
        let posted = lock(&self.posted);
        let id = |message: &ToHost| match message {
            ToHost::Request { id, .. } => Some(*id),
            _ => None,
        };
        posted.iter().rev().find_map(id).unwrap()
    }
}

#[derive(Default)]
pub struct Launcher {
    hosts: Mutex<Vec<Arc<FakeHost>>>,
    pub fails_next: AtomicBool,
}

impl HostLauncher for Launcher {
    fn start(&self, stderr: &StderrTail, hear: HearHost) -> io::Result<Arc<dyn HostProcess>> {
        if self.fails_next.swap(false, Ordering::SeqCst) {
            return Err(io::Error::other("spawn ENOENT"));
        }
        let mut hosts = lock(&self.hosts);
        let host = Arc::new(FakeHost {
            pid: 1000 + u32::try_from(hosts.len()).unwrap(),
            stderr: stderr.clone(),
            hear,
            posted: Mutex::default(),
            takes_messages: AtomicBool::new(true),
            was_killed: AtomicBool::new(false),
        });
        hosts.push(Arc::clone(&host));
        Ok(host)
    }
}

/// The reports about a heartbeat.
#[derive(Default)]
struct Sent(Mutex<Vec<ReportDetails>>);

impl ErrorReports for Sent {
    fn report_handled_error(&self, _error: &Caught, details: ReportDetails) -> bool {
        lock(&self.0).push(details);
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// The reports about a crash.
#[derive(Default)]
pub struct Crashes(pub Mutex<Vec<HandledError>>);

impl Telemetry for Crashes {
    fn track_event(&self, _name: &str, _properties: Map<String, Value>) {}

    fn report_handled_error(&self, report: HandledError) {
        lock(&self.0).push(report);
    }

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

struct NoDescriptors;

impl Descriptors for NoDescriptors {
    fn platform(&self) -> Platform {
        Platform::Linux
    }

    fn uptime_seconds(&self) -> f64 {
        0.0
    }

    fn lowest_free(&self) -> TableReading {
        TableReading::Unknown
    }

    fn listed(&self) -> Option<Vec<String>> {
        None
    }

    fn link_target(&self, _name: &str) -> Option<String> {
        None
    }

    fn stat_kind(&self, _name: &str) -> Option<DescriptorKind> {
        None
    }
}

#[derive(Default)]
pub struct Lifecycle {
    pub downs: Mutex<usize>,
    /// Whether each start was a restart.
    pub ups: Mutex<Vec<bool>>,
}

impl HostLifecycle for Lifecycle {
    fn host_down(&self, losses: u64) {
        let mut downs = lock(&self.downs);
        *downs += 1;
        assert_eq!(losses, *downs as u64);
    }

    fn host_up(&self, is_restart: bool) {
        lock(&self.ups).push(is_restart);
    }
}

/// The terminals inside the app itself.
#[derive(Default)]
pub struct Fallback {
    pub posted: Mutex<Vec<HostCommand>>,
    pub has_listener: AtomicBool,
    pub was_shut_down: AtomicBool,
}

impl HostTransport for Fallback {
    fn post(&self, command: HostCommand) {
        lock(&self.posted).push(command);
    }

    fn request(&self, _request: HostRequest, _options: RequestOptions, take: TakeAnswer) {
        tokio::spawn(async move { take(Ok(Some(json!("pong")))) });
    }

    fn set_event_listener(&self, _listener: HearEvent) {
        self.has_listener.store(true, Ordering::SeqCst);
    }

    fn host_pid(&self) -> Option<u32> {
        None
    }

    fn shut_down(&self, _exit_wait: Option<Duration>) {
        self.was_shut_down.store(true, Ordering::SeqCst);
    }
}

pub type AgentWorking = Box<dyn Fn() -> bool + Send + Sync>;

/// What a test has different from an app in the background with App Nap held off.
pub struct Setup {
    pub app_nap: &'static str,
    pub is_focused: bool,
    pub agent_working: Option<AgentWorking>,
    pub has_fallback: bool,
    /// The fallback is there and does not start.
    pub fallback_fails: bool,
    /// Whether the app has set what hears of events and of the hosts yet.
    pub listens: bool,
    pub is_packaged: bool,
    /// Where the stall at quit goes below the test's folder. Empty for an app that names no file.
    pub stall_file: &'static str,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            app_nap: "held",
            is_focused: false,
            agent_working: None,
            has_fallback: false,
            fallback_fails: false,
            listens: true,
            is_packaged: false,
            stall_file: PTY_HOST_STALL_AT_QUIT_FILE_NAME,
        }
    }
}

pub struct Rig {
    pub transport: Arc<UtilityHostTransport>,
    pub launcher: Arc<Launcher>,
    pub clock: Arc<JumpingClock>,
    pub crashes: Arc<Crashes>,
    pub events: Arc<Mutex<Vec<HostEvent>>>,
    pub lifecycle: Arc<Lifecycle>,
    pub fallback: Arc<Fallback>,
    pub monitor: Arc<LagMonitor>,
    pub ping_failures: Arc<Mutex<Vec<RemoteError>>>,
    pub folder: TempDir,
    pub processes: Arc<FakeProcesses>,
    reports: Arc<PtyHostReports>,
    sent: Arc<Sent>,
    stall_file: PathBuf,
}

/// What became of a request.
#[derive(Clone, Default)]
pub struct Asked {
    answer: Arc<Mutex<Option<HostAnswer>>>,
    late: Arc<Mutex<Vec<LateEnd>>>,
}

impl Asked {
    pub fn is_settled(&self) -> bool {
        lock(&self.answer).is_some()
    }

    pub fn answer(&self) -> Value {
        lock(&self.answer).clone().unwrap().unwrap().unwrap()
    }

    pub fn error(&self) -> HostRequestError {
        lock(&self.answer).clone().unwrap().unwrap_err()
    }

    /// The facts of a request that got no answer in time.
    pub fn timeout(&self) -> Arc<TimeoutFacts> {
        match self.error() {
            HostRequestError::Timeout { facts, .. } => facts.unwrap(),
            other => panic!("no timeout: {other}"),
        }
    }

    pub fn has_exited(&self) -> bool {
        matches!(self.error(), HostRequestError::Exited(_))
    }

    /// What came after the timeout, each as a word or the answer itself.
    pub fn late(&self) -> Vec<Value> {
        let late = lock(&self.late);
        let told = |end: &LateEnd| match end {
            LateEnd::Answered(answer) => answer.clone().unwrap_or_default(),
            LateEnd::Failed => json!("failed"),
            LateEnd::Lost => json!("lost"),
        };
        late.iter().map(told).collect()
    }
}

impl Rig {
    /// Has to be made on the runtime of the test.
    pub fn with(setup: Setup) -> Self {
        static LISTENS: Once = Once::new();
        LISTENS.call_once(|| tracing::subscriber::set_global_default(Log).unwrap());
        LOGGED.with_borrow_mut(Vec::clear);

        let folder = tempfile::tempdir().unwrap();
        let stall_file = folder.path().join(setup.stall_file);
        let clock = Arc::new(JumpingClock {
            steady: TokioClock::from(1_900_000_000_000),
            jumped_ms: AtomicI64::new(0),
        });
        let sent = Arc::new(Sent::default());
        let focused = if setup.is_focused { "yes" } else { "no" };
        let run_state = IndexMap::from(
            [
                ("app_focused", focused),
                ("app_nap_activity", setup.app_nap),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
        );
        let reports = Arc::new(PtyHostReports::new(ReportParts {
            reports: sent.clone(),
            run_state_tags: Box::new(move || run_state.clone()),
            note_app_nap_process_failure: Box::new(|| {}),
            redact_event_text: Box::new(str::to_owned),
            atomic_write_json: Box::new(|file, value| std::fs::write(file, value.to_string())),
            files: Arc::new(SystemFiles),
        }));
        let launcher = Arc::new(Launcher::default());
        let crashes = Arc::new(Crashes::default());
        let fallback = Arc::new(Fallback::default());
        let monitor = Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default())));
        let ping_failures = Arc::<Mutex<Vec<RemoteError>>>::default();
        let fails = setup.fallback_fails;
        let start_fallback = setup.has_fallback.then(|| {
            let fallback = Arc::clone(&fallback);
            let start = move || {
                if fails {
                    return Err(io::Error::other("no thread left"));
                }
                Ok(Arc::clone(&fallback) as Arc<dyn HostTransport>)
            };
            Box::new(start) as StartFallback
        });
        let failures = Arc::clone(&ping_failures);
        let processes = Arc::new(FakeProcesses::default());
        let parts = TransportParts {
            launcher: launcher.clone(),
            init: HostInit {
                projects_dir: "/mock/projects".to_owned(),
                main_executable: Some("/mock/kangentic".to_owned()),
            },
            clock: clock.clone(),
            reports: Arc::clone(&reports),
            monitor: Arc::clone(&monitor),
            descriptors: Arc::new(DescriptorTable::new(Arc::new(NoDescriptors))),
            trees: ChildTrees::new(processes.clone(), Platform::Linux),
            telemetry: crashes.clone(),
            crash_run: Arc::default(),
            home_directory: "/home/dev".to_owned(),
            platform: Platform::Linux,
            is_packaged: setup.is_packaged,
            stall_at_quit_file: (!setup.stall_file.is_empty()).then(|| stall_file.clone()),
            is_agent_working: setup.agent_working,
            start_fallback,
            report_ping_failure: Box::new(move |error| lock(&failures).push(error.clone())),
        };
        let transport = UtilityHostTransport::new(parts, Handle::current());
        let events = Arc::<Mutex<Vec<HostEvent>>>::default();
        let heard = Arc::clone(&events);
        let lifecycle = Arc::new(Lifecycle::default());
        if setup.listens {
            transport.set_event_listener(Arc::new(move |event| lock(&heard).push(event)));
            transport.set_lifecycle_listener(lifecycle.clone());
        }
        Self {
            transport,
            launcher,
            clock,
            crashes,
            events,
            lifecycle,
            fallback,
            monitor,
            ping_failures,
            folder,
            processes,
            reports,
            sent,
            stall_file,
        }
    }

    /// With the first host started.
    pub fn started() -> Self {
        let rig = Self::with(Setup::default());
        rig.transport.start();
        rig
    }

    /// With a host that is ready, and that wrote a line of no meaning.
    pub fn ready(setup: Setup) -> Self {
        let rig = Self::with(setup);
        rig.transport.start();
        rig.host().writes(EARLIER);
        rig.host().says(FromHost::Ready);
        rig
    }

    pub fn starts(&self) -> usize {
        lock(&self.launcher.hosts).len()
    }

    /// The newest host.
    pub fn host(&self) -> Arc<FakeHost> {
        lock(&self.launcher.hosts).last().unwrap().clone()
    }

    pub fn ask(&self, request: HostRequest, timeout: Duration) -> Asked {
        let asked = Asked::default();
        let (answer, late) = (Arc::clone(&asked.answer), Arc::clone(&asked.late));
        let options = RequestOptions {
            on_late: Some(Box::new(move |end| lock(&late).push(end))),
            ..RequestOptions::within(timeout)
        };
        let take = move |given| *lock(&answer) = Some(given);
        self.transport.request(request, options, Box::new(take));
        asked
    }

    /// Lets the host exit as often as it takes to give up on it.
    pub async fn exhaust(&self) {
        for _ in 0..MAX_CRASHES {
            self.host().exits(1);
            pass(16_000).await;
        }
    }

    /// The reports of a stall.
    pub fn stalls(&self) -> Vec<ReportDetails> {
        lock(&self.sent.0).clone()
    }

    /// The outcome of the only reported stall, and what is told about it.
    pub fn only_stall(&self) -> (String, IndexMap<String, Value>) {
        let stalls = self.stalls();
        assert_eq!(stalls.len(), 1);
        assert_eq!(stalls[0].tags["code"], "heartbeat_stall");
        (
            stalls[0].tags["outcome"].clone(),
            stalls[0].contexts["pty_host"].clone(),
        )
    }

    /// What was written for the next start of the app.
    pub fn stall_at_quit(&self) -> Option<Value> {
        let written = std::fs::read_to_string(&self.stall_file).ok()?;
        Some(serde_json::from_str(&written).unwrap())
    }

    pub fn read_stall_of_last_run(&self) {
        let file = self.stall_file.to_str().unwrap();
        self.reports.stall_from_last_run(file).unwrap();
    }
}

/// Lets this much time go by, and all run that is due then.
pub async fn pass(milliseconds: u64) {
    tokio::time::sleep(Duration::from_millis(milliseconds)).await;
    settle().await;
}

pub fn tapped() -> HostCommand {
    HostCommand::SetTapped {
        session_ids: vec!["a".to_owned()],
    }
}

pub fn output_seen() -> HostEvent {
    HostEvent::OutputSeen {
        session_id: "s".to_owned(),
        chunks: 3,
    }
}

pub fn request(method: &str, params: Value) -> HostRequest {
    HostRequest::read(method, params).unwrap()
}

pub fn peek() -> HostRequest {
    request("getOutputPeek", json!({ "sessionId": "s" }))
}

pub fn reap() -> HostRequest {
    request(
        "reapTaggedProcesses",
        json!({ "tasks": [], "mainPid": 1, "stop": true }),
    )
}

pub fn stop() -> HostRequest {
    let params = json!({ "pid": 4242, "startKey": "start-4242", "mainPid": 1 });
    request("stopReportedProcess", params)
}

pub fn exec() -> HostRequest {
    let params = json!({ "kind": "execFile", "file": "git", "args": [], "options": {} });
    request("exec", params)
}
