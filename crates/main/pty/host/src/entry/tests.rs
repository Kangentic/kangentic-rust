//! A whole host in this process, with the real link and made-up terminals.

mod handover;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::test_log::Log;

use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::utility_process::stderr_tail::{StderrSource, StderrTail};
use kangentic_core_link::{JoinFrom, TerminalEvent, TerminalView, Window};
use kangentic_remote_link::process::{ProgramStart, RunningProgram};
use serde_json::json;
use tempfile::TempDir;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::*;
use crate::core::terminal::{
    StartFailure, StartedTerminal, Terminal, TerminalExit, TerminalFeed, TerminalStart,
    TerminalStarter,
};
use crate::core::tests::parts_with;
use crate::core::windows::TerminalSnapshot;
use crate::host_link::{LauncherParts, LinkLauncher};
use crate::host_transport::{HostLauncher as _, HostNews, HostProcess};
use crate::lock;
use crate::protocol::LogLevel;
use crate::spawn::testing::{FakeProcesses, starter_over};
use crate::spawn::worker_service::WorkerSpawnService;

const PATIENCE: Duration = Duration::from_secs(30);
/// How long a program of these tests keeps the thread of the terminals from going on.
const HANGS_FOR: Duration = Duration::from_secs(20);
const FLOOD_CHUNKS: u64 = 400;
const FLOOD_CHUNK_BYTES: usize = 64 * 1024;

pub(super) async fn soon<T>(what: impl Future<Output = T>) -> T {
    timeout(PATIENCE, what).await.expect("it took too long")
}

/// A program that prints what is typed in brackets, ends on `exit`, prints without a pause on `flood`, and takes nothing more
/// on `hang`.
struct Echo {
    flooded: Arc<AtomicU64>,
    output: RefCell<Option<mpsc::Sender<Vec<u8>>>>,
    exited: Cell<Option<oneshot::Sender<TerminalExit>>>,
}

impl Echo {
    fn print(&self, text: &str) {
        if let Some(output) = &*self.output.borrow() {
            output.try_send(text.as_bytes().to_vec()).unwrap();
        }
    }

    fn end(&self, code: i64) {
        self.output.borrow_mut().take();
        if let Some(exited) = self.exited.take() {
            let _ = exited.send(TerminalExit { code, signal: None });
        }
    }
}

impl Terminal for Echo {
    fn pid(&self) -> u32 {
        4242
    }

    fn write(&self, data: &str) -> io::Result<()> {
        match data {
            "exit" => self.end(3),
            "flood" => {
                let flooded = Arc::clone(&self.flooded);
                let output = self.output.borrow().clone().unwrap();
                std::thread::spawn(move || {
                    for _ in 0..FLOOD_CHUNKS {
                        if output.blocking_send(vec![b'x'; FLOOD_CHUNK_BYTES]).is_err() {
                            return;
                        }
                        flooded.fetch_add(1, Ordering::SeqCst);
                    }
                });
            }
            "hang" => std::thread::sleep(HANGS_FOR),
            _ => self.print(&format!("[{data}]")),
        }
        Ok(())
    }

    fn is_open(&self) -> bool {
        true
    }

    fn resize(&self, _columns: u32, _rows: u32) -> io::Result<()> {
        Ok(())
    }

    fn kill(&self) -> Result<(), RemoteError> {
        self.end(1);
        Ok(())
    }

    fn release(&self) {}
}

/// Starts an [`Echo`]. A `hello` prints and ends at once.
pub(super) struct Programs {
    pub flooded: Arc<AtomicU64>,
}

impl TerminalStarter for Programs {
    fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
        let (output, chunks) = mpsc::channel(8);
        let (exited, exit) = oneshot::channel();
        let (_, input_failed) = oneshot::channel();
        let echo = Echo {
            flooded: Arc::clone(&self.flooded),
            output: RefCell::new(Some(output)),
            exited: Cell::new(Some(exited)),
        };
        if start.file == "hello" {
            echo.print("hello");
            echo.end(0);
        }
        Ok(StartedTerminal {
            terminal: Rc::new(echo),
            feed: TerminalFeed {
                output: chunks,
                exited: exit,
                input_failed,
            },
        })
    }
}

pub(super) struct NoPrograms;

impl ProgramStarter for NoPrograms {
    fn start(&self, start: ProgramStart) -> Result<RunningProgram, RemoteError> {
        panic!("no port is forwarded: {start:?}")
    }
}

/// A host that runs, and the app that talks with it.
pub(super) struct Rig {
    host: Arc<dyn HostProcess>,
    news: mpsc::UnboundedReceiver<HostNews>,
    /// Heard while another thing was waited for.
    heard: VecDeque<FromHost>,
    stderr: StderrTail,
    outbox: Arc<Outbox>,
    guard: RunGuard,
    flooded: Arc<AtomicU64>,
    running: JoinHandle<Result<HostEnd, LinkError>>,
    requests: u64,
    _folder: TempDir,
}

fn start() -> Rig {
    let nowhere: ConnectTo = Arc::new(|_| Arc::new(|| Box::pin(std::future::pending())));
    start_with(nowhere, Arc::default())
}

/// `flooded` counts what an [`Echo`] on this computer or on a host has flooded.
pub(super) fn start_with(connect_to: ConnectTo, flooded: Arc<AtomicU64>) -> Rig {
    let programs = Programs {
        flooded: Arc::clone(&flooded),
    };
    start_making(connect_to, flooded, move |wiring| {
        parts_with(wiring.emit, Some(wiring.terminals), Box::new(programs))
    })
}

fn launcher(guard: &RunGuard) -> LinkLauncher {
    LinkLauncher::new(LauncherParts {
        guard: guard.clone(),
        runtime: Handle::current(),
        start: Box::new(|| Ok(std::process::id())),
        is_alive: Arc::new(|_| true),
        exit_code: Arc::new(|_| Some(7)),
    })
}

type Reached = (
    Arc<dyn HostProcess>,
    mpsc::UnboundedReceiver<HostNews>,
    StderrTail,
);

fn reach(launcher: &LinkLauncher) -> Reached {
    let stderr = StderrTail::new("", Platform::Linux);
    let (sender, news) = mpsc::unbounded_channel();
    let hear = Box::new(move |news| drop(sender.send(news)));
    (launcher.start(&stderr, hear).unwrap(), news, stderr)
}

fn start_making<G: Grid + 'static>(
    connect_to: ConnectTo,
    flooded: Arc<AtomicU64>,
    make_core: impl FnOnce(CoreWiring) -> CoreParts<G> + Send + 'static,
) -> Rig {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let outbox = Arc::<Outbox>::default();
    let parts = HostParts {
        make_core: Box::new(make_core),
        remote: RemoteParts {
            connect_to,
            programs: Arc::new(NoPrograms),
            env: Arc::new(Default::default),
        },
    };
    let running = tokio::spawn({
        let (guard, outbox) = (guard.clone(), Arc::clone(&outbox));
        async move { run_host(&guard, outbox, parts).await }
    });
    let (host, news, stderr) = reach(&launcher(&guard));
    Rig {
        host,
        news,
        heard: VecDeque::new(),
        stderr,
        outbox,
        guard,
        flooded,
        running,
        requests: 0,
        _folder: folder,
    }
}

async fn started() -> Rig {
    let mut rig = start();
    rig.init();
    assert_eq!(rig.next().await, FromHost::Ready);
    rig
}

impl Rig {
    pub(super) fn init(&self) {
        let projects_dir = self.guard.data_dir().join("projects");
        self.host
            .post(ToHost::Init(HostInit {
                projects_dir: projects_dir.to_str().unwrap().to_owned(),
                main_executable: None,
            }))
            .unwrap();
    }

    pub(super) async fn next(&mut self) -> FromHost {
        if let Some(message) = self.heard.pop_front() {
            return message;
        }
        match soon(self.news.recv()).await {
            Some(HostNews::Message(message)) => message,
            other => panic!("the host is gone: {other:?}"),
        }
    }

    fn post(&mut self, method: &str, params: Value) -> u64 {
        self.requests += 1;
        let (id, request) = (self.requests, HostRequest::read(method, params).unwrap());
        self.host.post(ToHost::Request { id, request }).unwrap();
        id
    }

    pub(super) fn command(&self, command: Value) {
        let command = HostCommand::read(serde_json::from_value(command).unwrap()).unwrap();
        self.host.post(ToHost::Command(command)).unwrap();
    }

    pub(super) async fn ask(&mut self, method: &str, params: Value) -> Answer {
        let asked = self.post(method, params);
        let mut before = VecDeque::new();
        loop {
            match self.next().await {
                FromHost::Reply { id, answer } if id == asked => {
                    self.heard = before;
                    return answer;
                }
                other => before.push_back(other),
            }
        }
    }

    async fn spawn(&mut self, file: &str) {
        let answer = self
            .ask("spawn", spawn_params(file))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
    }

    pub(super) async fn window(&self) -> Window {
        soon(Window::connect(&self.guard, Role::Terminals))
            .await
            .unwrap()
    }

    /// Waits for the end of the host, and gives what it said until then.
    pub(super) async fn ended(mut self) -> (HostEnd, Vec<FromHost>, String) {
        let end = soon(&mut self.running).await.unwrap().unwrap();
        let mut said = Vec::from(self.heard);
        while let Some(HostNews::Message(message)) = soon(self.news.recv()).await {
            said.push(message);
        }
        (end, said, StderrSource::snapshot(&self.stderr))
    }
}

pub(super) fn spawn_params(file: &str) -> Value {
    json!({
        "ptyId": 1, "sessionId": "session-1", "projectId": "project-1", "agentName": null,
        "transient": false, "file": file, "args": [], "cwd": "/mock/project", "env": {},
        "cols": 120, "rows": 30, "carryoverFromSessionId": null, "agentSessionIdKnown": false,
    })
}

pub(super) async fn snapshot(window: &Window) -> TerminalSnapshot {
    let question = SnapshotOf {
        session_id: "session-1".to_owned(),
        settle: false,
    };
    soon(window.request(&question)).await.unwrap()
}

/// Reads until the terminal has shown this.
async fn read_until(view: &mut TerminalView, end: &str) -> String {
    let mut shown = String::new();
    while !shown.ends_with(end) {
        match soon(view.next()).await.unwrap() {
            TerminalEvent::Output { bytes, .. } => shown.push_str(str::from_utf8(&bytes).unwrap()),
            other => panic!("after {shown:?}: {other:?}"),
        }
    }
    shown
}

fn is_exit(message: &FromHost, code: i64) -> bool {
    matches!(message, FromHost::Event(HostEvent::Exit { exit_code, .. }) if *exit_code == code)
}

#[tokio::test]
async fn a_window_types_into_a_terminal_the_app_started_and_reads_on_from_a_snapshot() {
    let mut rig = started().await;
    assert_eq!(snapshot(&rig.window().await).await.place, None);
    rig.spawn("echo").await;
    two_windows_type_and_read(&mut rig).await;
}

pub(super) async fn two_windows_type_and_read(rig: &mut Rig) {
    let window = rig.window().await;
    let place = snapshot(&window).await.place.unwrap();
    let (mut view, input) =
        soon(window.join_terminal(place.terminal, JoinFrom::Offset(place.offset)))
            .await
            .unwrap();
    input.send("caf\u{e9}".as_bytes()).await.unwrap();
    assert_eq!(read_until(&mut view, "]").await, "[caf\u{e9}]");

    // A second window has what was printed, and then only what comes after it.
    let second = rig.window().await;
    let taken = snapshot(&second).await;
    assert!(taken.data.ends_with("[caf\u{e9}]"), "{:?}", taken.data);
    let place = taken.place.unwrap();
    let (mut second_view, _) =
        soon(second.join_terminal(place.terminal, JoinFrom::Offset(place.offset)))
            .await
            .unwrap();
    input.send(b"two").await.unwrap();
    assert_eq!(read_until(&mut second_view, "]").await, "[two]");

    input.send(b"exit").await.unwrap();
    loop {
        if is_exit(&rig.next().await, 3) {
            break;
        }
    }
    // The program has ended, and the session still has a screen.
    assert!(snapshot(&second).await.data.ends_with("[two]"));
    rig.command(json!({ "type": "removeSession", "sessionId": "session-1" }));
    assert_eq!(read_until(&mut view, "]").await, "[two]");
    assert_eq!(soon(view.next()).await.unwrap(), TerminalEvent::Ended);
}

/// Made-up programs whose start takes until the test lets it end.
struct HeldStarts {
    has_begun: Arc<AtomicBool>,
    may_end: Mutex<std::sync::mpsc::Receiver<()>>,
    programs: Arc<FakeProcesses>,
}

impl Processes for HeldStarts {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        self.has_begun.store(true, Ordering::SeqCst);
        // A test that failed has let go of its end.
        let _ended = lock(&self.may_end).recv();
        self.programs.spawn(command, args, options)
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        self.programs.signal(target, signal)
    }
}

/// On Windows the start of a program can take hundreds of milliseconds.
#[tokio::test]
async fn a_key_is_answered_while_a_program_is_being_started() {
    let (lets_end, may_end) = std::sync::mpsc::channel();
    let has_begun = Arc::<AtomicBool>::default();
    let programs = Arc::<FakeProcesses>::default();
    let held = HeldStarts {
        has_begun: Arc::clone(&has_begun),
        may_end: Mutex::new(may_end),
        programs: Arc::clone(&programs),
    };
    let nowhere: ConnectTo = Arc::new(|_| Arc::new(|| Box::pin(std::future::pending())));
    let mut rig = start_making(nowhere, Arc::default(), move |wiring| {
        let terminals = Programs {
            flooded: Arc::default(),
        };
        let emit = Arc::clone(&wiring.emit);
        let mut parts = parts_with(wiring.emit, Some(wiring.terminals), Box::new(terminals));
        let starter = crate::spawn::starter::ProgramStarter {
            processes: Arc::new(held),
            ..starter_over(&Arc::default(), Platform::Linux)
        };
        let starts = WorkerSpawnService::on_a_thread(emit, Arc::new(|_| None), starter, None);
        parts.deps.programs = Rc::new(starts);
        parts
    });
    rig.init();
    assert_eq!(rig.next().await, FromHost::Ready);
    rig.spawn("echo").await;
    let window = rig.window().await;
    let place = snapshot(&window).await.place.unwrap();
    let (mut view, input) = soon(window.join_terminal(place.terminal, JoinFrom::Oldest))
        .await
        .unwrap();

    let git = json!({ "kind": "execFile", "file": "git", "args": [], "options": {} });
    let asked = rig.post("exec", git);
    soon(async {
        while !has_begun.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(1)).await;
        }
    })
    .await;
    input.send(b"k").await.unwrap();
    assert_eq!(read_until(&mut view, "]").await, "[k]");
    assert!(programs.started().is_empty());

    lets_end.send(()).unwrap();
    soon(programs.next()).await.exits(0);
    loop {
        if let FromHost::Reply { id, answer } = rig.next().await {
            assert_eq!((id, answer.is_ok()), (asked, true));
            break;
        }
    }
}

#[tokio::test]
async fn the_answer_to_a_start_comes_before_what_the_terminal_does() {
    let mut rig = started().await;
    let id = rig.post("spawn", spawn_params("hello"));
    let first = rig.next().await;
    assert!(
        matches!(&first, FromHost::Reply { id: answered, answer: Ok(Some(_)) } if *answered == id),
        "{first:?}"
    );
    loop {
        if is_exit(&rig.next().await, 0) {
            break;
        }
    }
    let window = rig.window().await;
    assert!(snapshot(&window).await.data.ends_with("hello"));
}

#[tokio::test]
async fn a_window_that_does_not_read_holds_the_program_up_and_misses_nothing() {
    let mut rig = started().await;
    rig.spawn("echo").await;
    a_flood_waits_for_its_window(&rig).await;
}

pub(super) async fn a_flood_waits_for_its_window(rig: &Rig) {
    let window = rig.window().await;
    let place = snapshot(&window).await.place.unwrap();
    let (mut view, input) = soon(window.join_terminal(place.terminal, JoinFrom::Oldest))
        .await
        .unwrap();
    input.send(b"flood").await.unwrap();
    // The program goes on for a while, and then stops.
    let mut printed = 0;
    soon(async {
        loop {
            sleep(Duration::from_millis(300)).await;
            let now = rig.flooded.load(Ordering::SeqCst);
            if now > 0 && now == printed {
                break;
            }
            printed = now;
        }
    })
    .await;
    assert!(printed < FLOOD_CHUNKS, "nothing held it up");

    let end = FLOOD_CHUNKS * FLOOD_CHUNK_BYTES as u64;
    while view.position() < end {
        let event = soon(view.next()).await.unwrap();
        assert!(matches!(event, TerminalEvent::Output { .. }), "{event:?}");
    }
}

#[tokio::test]
async fn nothing_but_the_app_drives_the_host() {
    let mut rig = started().await;
    let window = rig.window().await;
    let told = soon(window.request(&TellHost(Vec::new()))).await;
    assert!(matches!(told, Err(LinkError::Failed(_))), "{told:?}");
    let news = soon(window.request(&NextNews { after: 0 })).await;
    assert!(matches!(news, Err(LinkError::Failed(_))), "{news:?}");
    // A window that goes ends nothing.
    drop(window);
    assert_eq!(
        rig.ask("ping", json!({})).await.unwrap(),
        Some("pong".into())
    );
}

#[tokio::test]
async fn a_request_before_the_start_is_refused_and_a_quit_then_ends_at_once() {
    let mut rig = start();
    let answer = rig.ask("ping", json!({})).await;
    assert_eq!(
        answer.unwrap_err().message,
        "The pty host is not initialized"
    );
    rig.command(json!({ "type": "shutdown", "exitWaitMs": 9_000 }));
    let started = Instant::now();
    let (end, said, _) = rig.ended().await;
    assert_eq!((end, said), (HostEnd::Quit, Vec::new()));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn a_quit_waits_for_the_terminals_and_the_app_hears_them_end() {
    let mut rig = started().await;
    rig.spawn("echo").await;
    rig.command(json!({ "type": "kill", "ptyId": 1 }));
    rig.command(json!({ "type": "shutdown", "exitWaitMs": 60_000 }));
    let (end, said, _) = rig.ended().await;
    assert_eq!(end, HostEnd::Quit);
    assert!(said.iter().any(|message| is_exit(message, 1)), "{said:?}");
}

/// Nobody else ends a host that hangs: it is a process of its own.
#[tokio::test]
async fn a_host_whose_terminals_hang_ends_at_the_limit_all_the_same() {
    let mut rig = started().await;
    rig.spawn("echo").await;
    rig.command(json!({ "type": "write", "ptyId": 1, "data": "hang" }));
    rig.command(json!({ "type": "shutdown", "exitWaitMs": 200 }));
    let started = Instant::now();
    assert_eq!(rig.ended().await.0, HostEnd::Quit);
    assert!(started.elapsed() < HANGS_FOR / 2);
}

#[test]
fn a_quit_waits_for_the_terminals_at_most_ten_seconds() {
    for (asked_ms, waits_ms) in [
        (None, 1_300),
        (Some(0), 0),
        (Some(9_000), 9_000),
        (Some(60_000), 10_000),
    ] {
        assert_eq!(exit_wait(asked_ms), Duration::from_millis(waits_ms));
    }
}

#[tokio::test]
async fn a_host_whose_app_is_gone_ends() {
    let mut rig = started().await;
    rig.spawn("echo").await;
    rig.host.kill();
    let started = Instant::now();
    assert_eq!(rig.ended().await.0, HostEnd::Quit);
    // The terminal runs on, so it waits as long as a quit does that names no time.
    assert!(started.elapsed() >= DEFAULT_EXIT_WAIT);
}

#[tokio::test]
async fn a_crash_is_told_and_ends_the_host() {
    let rig = started().await;
    rig.outbox
        .crash(&RemoteError::named("TypeError", "x is not a function"));
    let (end, said, stderr) = rig.ended().await;
    assert_eq!((end, end.exit_code()), (HostEnd::Crashed, 1));
    let line = "[pty-host] uncaught exception; the host exits: TypeError: x is not a function";
    assert_eq!(stderr, line);
    let is_line = |message: &FromHost| matches!(message, FromHost::Log { level: LogLevel::Error, text } if text == line);
    assert!(said.iter().any(is_line), "{said:?}");
}

#[tokio::test]
async fn a_projects_folder_of_another_data_folder_is_refused() {
    let elsewhere = tempfile::tempdir().unwrap();
    for is_inside in [false, true] {
        let rig = start();
        let other = if is_inside {
            rig.guard.data_dir().join("other")
        } else {
            elsewhere.path().to_owned()
        };
        rig.host
            .post(ToHost::Init(HostInit {
                projects_dir: other.to_str().unwrap().to_owned(),
                main_executable: None,
            }))
            .unwrap();
        let (end, _, stderr) = rig.ended().await;
        assert_eq!(end, HostEnd::Crashed);
        assert!(
            stderr.ends_with("it is not in the data folder of this host"),
            "{stderr}"
        );
    }
}

#[tokio::test]
async fn a_host_that_never_answers_counts_as_gone_once_its_process_is() {
    let folder = tempfile::tempdir().unwrap();
    let launcher = LinkLauncher::new(LauncherParts {
        guard: RunGuard::new(folder.path()).unwrap(),
        runtime: Handle::current(),
        start: Box::new(|| Ok(1)),
        is_alive: Arc::new(|_| false),
        exit_code: Arc::new(|_| None),
    });
    let (sender, mut news) = mpsc::unbounded_channel();
    let hear = Box::new(move |news| drop(sender.send(news)));
    let host = launcher
        .start(&StderrTail::new("", Platform::Linux), hear)
        .unwrap();
    assert!(matches!(
        soon(news.recv()).await,
        Some(HostNews::Exited(None))
    ));
    assert!(
        host.post(ToHost::Command(HostCommand::Shutdown {
            exit_wait_ms: None
        }))
        .is_err()
    );
}

#[tokio::test]
async fn a_second_start_from_the_app_is_said_in_the_log_and_changes_nothing() {
    let log = Log::default();
    let _heard = log.hear();
    let mut rig = started().await;
    rig.spawn("echo").await;
    rig.init();
    let window = rig.window().await;
    assert_eq!(
        rig.ask("ping", json!({})).await.unwrap(),
        Some("pong".into())
    );
    assert_eq!(
        log.about("twice"),
        ["WARN [pty-host] the app initialized the host twice"]
    );
    // The terminal of the first start is still there.
    assert!(snapshot(&window).await.place.is_some());
}

/// A host that crashed or quit just now may still be ending when the next one starts.
#[tokio::test]
async fn a_host_waits_for_the_one_before_it_to_let_go() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let before = claim(&guard, Role::Terminals).unwrap();
    let waiting = claim_after_the_last_host(&guard);
    tokio::pin!(waiting);
    assert!(timeout(CLAIM_AGAIN * 3, &mut waiting).await.is_err());
    drop(before);
    assert!(soon(waiting).await.is_ok());
}

/// The app answers them itself when it runs the core.
#[tokio::test]
async fn windows_are_told_of_the_terminals_of_a_core_once_there_is_one() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let held = Arc::<OnceLock<PtyHostCore>>::default();
    let core = Arc::clone(&held);
    let mut services = Services::new();
    answer_windows(&mut services, move || core.get().cloned()).unwrap();
    assert!(answer_windows(&mut services, || None).is_err());
    let claim = claim(&guard, Role::Terminals).unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let serving = tokio::spawn(async move {
        claim
            .serve(services, async {
                // The test lets go of its end when it is over.
                let _ = stopped.await;
            })
            .await;
    });

    let window = soon(Window::connect(&guard, Role::Terminals))
        .await
        .unwrap();
    let question = SnapshotOf {
        session_id: "session-1".to_owned(),
        settle: false,
    };
    let early = soon(window.request(&question)).await;
    let Err(LinkError::Failed(early)) = early else {
        panic!("{early:?}");
    };
    assert_eq!(early.message, "The pty host is not initialized");

    let made = PtyHostCore::start(|| {
        let programs = Programs {
            flooded: Arc::default(),
        };
        parts_with(Arc::new(|_| {}), None, Box::new(programs))
    });
    assert!(held.set(made.unwrap()).is_ok());
    assert_eq!(soon(window.request(&question)).await.unwrap().place, None);
    stop.send(()).unwrap();
    soon(serving).await.unwrap();
}

#[test]
fn a_link_to_an_ssh_host_reports_by_the_text_of_a_code() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::clone(&told);
    let errors = HostHandledErrors::new(Arc::new(move |event| lock(&events).push(event)));
    let report = reports_to(Arc::new(errors));
    let failed = RemoteError::new("the helper did not say");
    report("port_forward_poll", &failed);
    report("a_word_of_a_newer_helper", &failed);
    let expected = HostEvent::HandledError {
        code: HandledErrorCode::PortForwardPoll,
        error: failed.into(),
    };
    assert_eq!(*lock(&told), [expected]);
}

/// The link carries 64 MB at most. The app must not wait for ever on what it could not send.
#[tokio::test]
async fn a_message_too_large_for_the_link_fails_its_own_request_alone() {
    let mut rig = started().await;
    let huge = rig.post("spawn", spawn_params(&"x".repeat(64 * 1024 * 1024)));
    let kept = rig.post("spawn", spawn_params("echo"));
    let (mut refused, mut spawned) = (None, None);
    loop {
        match rig.next().await {
            FromHost::Reply { id, answer } if id == huge => refused = Some(answer),
            FromHost::Reply { id, answer } if id == kept => spawned = Some(answer),
            _ => {}
        }
        if let (Some(refused), Some(spawned)) = (&refused, &spawned) {
            assert_eq!(refused.as_ref().unwrap_err().name, "RangeError");
            assert_eq!(spawned.as_ref().unwrap().as_ref().unwrap()["ok"], true);
            break;
        }
    }
}
