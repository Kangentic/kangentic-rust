use std::cell::RefCell;
use std::io;
use std::rc::Weak;

use futures_util::FutureExt as _;
use kangentic_agent_common::files::{FileIdentity, FileStat, Files};
use kangentic_agent_launch::hooks::HookNodeState;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, ReportDetails,
};
use kangentic_port_fixtures::load;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::DeferredKillRegistry;
use kangentic_pty_lifecycle::lifecycle::first_output_tracker::FirstOutputWaits;
use kangentic_pty_lifecycle::lifecycle::session_file_manager::{
    SessionFileManager, SessionReaders,
};
use kangentic_pty_lifecycle::main_thread::{MainThread, SessionFiles, Tasks as _};
use kangentic_pty_lifecycle::pty_handle::{PtyDisposable, PtyExitedError, PtyId, PtyKillError};
use kangentic_pty_lifecycle::readers::file_watcher::{FileWatches, WatchEvent};
use kangentic_pty_lifecycle::session_row::{Grid, NewSession, NewSessionState, RunningSession};
use kangentic_pty_sessions::queue::{QueueHost, SessionQueue};
use kangentic_pty_sessions::registry::{ManagedSession, SessionRegistry};
use kangentic_shared_domain::js;
use kangentic_shared_types::{LaunchStartPath, SpawnSessionInput};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::*;
use crate::testing::{ManualClock, QueuedTasks};

/// `2026-08-01T10:00:00.000Z`
const NOW_MS: i64 = 1_785_578_400_000;

/// What happened, and when.
#[derive(Clone)]
struct Log {
    clock: Rc<ManualClock>,
    start_ms: i64,
    done: Rc<RefCell<Vec<Value>>>,
}

impl Log {
    fn new(clock: Rc<ManualClock>, start_ms: i64) -> Self {
        Self {
            clock,
            start_ms,
            done: Rc::default(),
        }
    }

    fn note(&self, what: impl Into<String>) {
        let time = self.clock.now() - self.start_ms;
        self.done.borrow_mut().push(json!([time, what.into()]));
    }
}

/// A terminal that only notes what is done to it.
struct FakePty {
    name: String,
    number: u64,
    pid: Option<u32>,
    is_gone: bool,
    log: Log,
}

impl PtyHandle for FakePty {
    fn pty_id(&self) -> PtyId {
        PtyId(self.number)
    }

    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn columns(&self) -> u32 {
        80
    }

    fn rows(&self) -> u32 {
        24
    }

    fn write(&self, data: &str) {
        self.log.note(format!(
            "write {} {}",
            self.name,
            js::stringify(&json!(data))
        ));
    }

    fn resize(&self, _: u32, _: u32) -> Result<(), PtyExitedError> {
        Ok(())
    }

    fn kill(&self) -> Result<(), PtyKillError> {
        self.log.note(format!("kill {}", self.name));
        if self.is_gone {
            return Err(PtyKillError {
                code: Some("ESRCH".to_owned()),
                message: "kill ESRCH".to_owned(),
            });
        }
        Ok(())
    }

    fn seal_user_input(&self) {
        self.log.note(format!("seal {}", self.name));
    }
}

fn shutdown(timers: &Rc<Timers>) -> SessionShutdown {
    SessionShutdown {
        timers: timers.clone(),
        flag: Arc::default(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ending {
    steps: Vec<ExitSequenceStep>,
    #[serde(default)]
    close_is_graceful: bool,
    #[serde(default)]
    is_gone: bool,
    #[serde(default)]
    exits_at: Vec<u64>,
}

type Waits = Rc<RefCell<Vec<oneshot::Sender<()>>>>;

#[test]
fn ends_a_paused_session_as_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "graceful-end") {
        let ending: Ending = case.argument(0);
        let clock = ManualClock::at(0);
        let timers = Rc::new(Timers::new(clock.clone()));
        let tasks = QueuedTasks::default();
        let log = Log::new(clock.clone(), 0);
        let waits = Waits::default();
        for time in ending.exits_at {
            let (log, waits) = (log.clone(), waits.clone());
            timers.after(Duration::from_millis(time), move || {
                log.note("exit");
                for wait in waits.take() {
                    let _ = wait.send(());
                }
            });
        }
        let await_exit = {
            let (timers, waits) = (timers.clone(), waits.clone());
            move |time: Duration| {
                let (exit, exited) = oneshot::channel();
                waits.borrow_mut().push(exit);
                let (end, ended) = oneshot::channel();
                let timer = timers.after(time, move || {
                    let _ = end.send(());
                });
                let timers = timers.clone();
                async move {
                    let is_exit = tokio::select! {
                        biased;
                        _ = exited => true,
                        _ = ended => false,
                    };
                    timers.clear(timer);
                    is_exit
                }
                .boxed_local()
                .shared()
            }
        };
        let cleared = log.clone();
        let work = shutdown(&timers).end_gracefully(GracefulEnd {
            pty: Rc::new(FakePty {
                name: "a".to_owned(),
                number: 1,
                pid: Some(11),
                is_gone: ending.is_gone,
                log: log.clone(),
            }),
            exit_sequence: ending.steps,
            console_close_is_graceful: ending.close_is_graceful,
            clear_pty: Box::new(move || cleared.note("clear")),
            await_exit: Box::new(await_exit),
        });
        let ended = log.clone();
        tasks.spawn(Box::pin(async move {
            work.await;
            ended.note("ended");
        }));
        tasks.run();
        for _ in 0..4000 {
            clock.pass(&timers, 1);
            tasks.run();
        }
        case.assert_returns(&json!({ "done": log.done.take(), "listeners": 0 }));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    pid: Option<u32>,
    #[serde(default)]
    no_terminal: bool,
    started_ago: Option<i64>,
    alt_screen_ago: Option<i32>,
    #[serde(default)]
    close_is_graceful: bool,
    #[serde(default)]
    is_gone: bool,
    steps: Option<Vec<ExitSequenceStep>>,
    #[serde(default)]
    listeners: usize,
}

impl Row {
    fn pty(&self, number: u64, log: &Log) -> Rc<dyn PtyHandle> {
        Rc::new(FakePty {
            name: self.id.clone(),
            number,
            pid: self.pid,
            is_gone: self.is_gone,
            log: log.clone(),
        })
    }

    fn disposables(&self, log: &Log) -> Vec<PtyDisposable> {
        (0..self.listeners)
            .map(|index| {
                let (log, id) = (log.clone(), self.id.clone());
                Box::new(move || log.note(format!("dispose {id}.{index}"))) as PtyDisposable
            })
            .collect()
    }

    fn session(&self, number: u64, log: &Log) -> ManagedSession {
        let started_at = log.clock.now() - self.started_ago.unwrap_or(100_000);
        let session = NewSession {
            id: self.id.clone(),
            task_id: "task".to_owned(),
            project_id: "project".to_owned(),
            shell: String::new(),
            cwd: String::new(),
            command_cwd: String::new(),
            started_at: js::to_iso_string(jiff::Timestamp::from_millisecond(started_at).unwrap()),
            resuming: false,
            transient: false,
            workflow_id: None,
            shell_for: None,
            design_agent_for: None,
            command_terminal_slot: None,
            command_terminal_branch: None,
            isolated_swimlane_id: None,
            exit_sequence: self
                .steps
                .clone()
                .unwrap_or_else(|| vec![ExitSequenceStep::Keys("\u{3}".to_owned())]),
            permission_mode: None,
            agent_parser: None,
            state: NewSessionState::Running(Box::new(RunningSession {
                pty: self.pty(number, log),
                command_terminal_label: None,
                command_terminal_named_by_user: None,
                has_user_input: false,
                design_agent_last_turn_ms: None,
                console_close_is_graceful: self.close_is_graceful,
                idle_pause_loses_conversation: false,
                host_id: None,
                reports_background_commands: false,
                reports_agent_start: false,
                hooks_run_node: false,
                hook_trust: None,
                folder_trust: None,
                plugin_major: None,
                renderer_from: None,
                node_on_path_at_spawn: HookNodeState::Unknown,
                agent_name: "agent".to_owned(),
                account_id: None,
                home_account_id: None,
                account_kind: None,
                agent_session_id: None,
                quoted_session_ids: Vec::new(),
                cli_target: None,
                last_pty_grid: Grid { cols: 80, rows: 24 },
                typed_line_bytes: None,
                typed_line: None,
                typed_line_echo: None,
                launcher_used: false,
                typed_route: None,
                launcher_path: None,
                start_path: LaunchStartPath::Board,
                opening_prompt: None,
                session_id_creation: None,
                minted_agent_session_id: false,
                agent_cli_version: None,
                agent_cli_path: None,
                adapter_env: None,
                events_output_path: None,
                resume_evidence: None,
            })),
        };
        let session = ManagedSession::from(session);
        if self.no_terminal {
            session.pty.take();
        }
        let now = self
            .alt_screen_ago
            .map(|ago| log.timers_now() - f64::from(ago));
        session.alt_screen_entered_at.set(now);
        session.pty_disposables.replace(self.disposables(log));
        session
    }
}

impl Log {
    fn timers_now(&self) -> f64 {
        kangentic_activity_tracking::Clock::now_ms(&*self.clock)
    }
}

/// The files of the sessions, by what the clean-up asks of their readers.
struct Readers(Log);

impl SessionReaders for Readers {
    fn detach_history(&self, _: &str) {}

    fn detach_status(&self, session_id: &str) {
        self.0.note(format!("delete files {session_id}"));
    }

    fn detach_status_without_cleanup(&self, session_id: &str) {
        self.0.note(format!("keep files {session_id}"));
    }
}

/// A disk with nothing on it.
struct NoFiles;

fn nothing<T>() -> io::Result<T> {
    Err(io::ErrorKind::NotFound.into())
}

impl Files for NoFiles {
    fn stat(&self, _: &str) -> io::Result<FileStat> {
        nothing()
    }
    fn link_stat(&self, _: &str) -> io::Result<FileStat> {
        nothing()
    }
    fn real_path(&self, _: &str) -> io::Result<String> {
        nothing()
    }
    fn identity(&self, _: &str) -> io::Result<FileIdentity> {
        nothing()
    }
    fn is_executable(&self, _: &str) -> bool {
        false
    }
    fn read(&self, _: &str) -> io::Result<Vec<u8>> {
        nothing()
    }
    fn read_start(&self, _: &str, _: usize) -> io::Result<Vec<u8>> {
        nothing()
    }
    fn names_in(&self, _: &str) -> io::Result<Vec<String>> {
        nothing()
    }
    fn write(&self, _: &str, _: &[u8]) -> io::Result<()> {
        nothing()
    }
    fn copy(&self, _: &str, _: &str) -> io::Result<()> {
        nothing()
    }
    fn rename(&self, _: &str, _: &str) -> io::Result<()> {
        nothing()
    }
    fn remove_file(&self, _: &str) -> io::Result<()> {
        nothing()
    }
    fn remove_directory(&self, _: &str) -> io::Result<()> {
        nothing()
    }
    fn remove_tree(&self, _: &str) -> io::Result<()> {
        nothing()
    }
    fn create_directories(&self, _: &str) -> io::Result<()> {
        nothing()
    }
    fn create_private_directory(&self, _: &str) -> io::Result<()> {
        nothing()
    }
    fn make_private(&self, _: &str) -> io::Result<()> {
        nothing()
    }
    fn create_temp_directory(&self, _: &str) -> io::Result<String> {
        nothing()
    }
}

impl SessionFiles for NoFiles {
    fn read_at(&self, _: &str, _: u64, _: u64) -> io::Result<Vec<u8>> {
        nothing()
    }
    fn append(&self, _: &str, _: &[u8]) -> io::Result<()> {
        nothing()
    }
    fn write_for_owner(&self, _: &str, _: &[u8]) -> io::Result<()> {
        nothing()
    }
}

impl FileWatches for NoFiles {
    fn watch(&self, _: &str, _: Box<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn std::any::Any>> {
        nothing()
    }
}

impl ErrorReports for NoFiles {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        false
    }
    fn is_shutting_down(&self) -> bool {
        true
    }
}

impl QueueHost for NoFiles {
    fn active_count(&self) -> usize {
        0
    }
    fn is_shutting_down(&self) -> bool {
        true
    }
    fn spawn(&self, _: SpawnSessionInput) -> LocalBoxFuture<'static, Result<(), Caught>> {
        Box::pin(async { Ok(()) })
    }
}

fn waiting_start() -> SpawnSessionInput {
    serde_json::from_value(json!({
        "taskId": "waits", "projectId": "project", "command": "agent", "cwd": "/project", "startPath": "board",
    }))
    .unwrap()
}

#[test]
fn ends_every_session_at_the_quit_as_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "kill-all-sessions") {
        let (rows, parked): (Vec<Row>, Vec<Row>) = (case.argument(0), case.argument(1));
        let clock = ManualClock::at(NOW_MS);
        let timers = Rc::new(Timers::new(clock.clone()));
        let log = Log::new(clock.clone(), NOW_MS);
        let mut numbers = 0..;
        let deferred_kills = DeferredKillRegistry::new(timers.clone());
        for row in parked {
            deferred_kills.schedule(DeferredKill {
                session_id: row.id.clone(),
                task_id: None,
                pty: row.pty(numbers.next().unwrap(), &log),
                pid: row.pid,
                disposables: row.disposables(&log),
            });
        }
        clock.pass(&timers, 500);

        let registry = SessionRegistry::default();
        for row in rows {
            registry.set(row.session(numbers.next().unwrap(), &log));
        }
        let main = MainThread {
            timers: timers.clone(),
            tasks: Rc::new(QueuedTasks::default()),
            files: Arc::new(NoFiles),
            watches: Rc::new(NoFiles),
        };
        let reporter = Arc::new(ChokepointReporter::new("queue", Arc::new(NoFiles)));
        let host: Weak<dyn QueueHost> = Weak::<NoFiles>::new();
        let queue = SessionQueue::new(host, main, reporter, 0.0);
        queue.enqueue(waiting_start());
        let files = SessionFileManager::new(Rc::new(Readers(log.clone())), Arc::new(NoFiles));
        let first_output = FirstOutputWaits::new(timers.clone());
        first_output.mark_emitted("a");

        let report = shutdown(&timers).end_all(AllSessions {
            rows: &registry,
            queue: &queue,
            files: &files,
            first_output: &first_output,
            deferred_kills: &deferred_kills,
            allow_grace: case.argument(2),
        });
        log.note("returned");
        assert!(queue.is_empty());
        assert!(first_output.snapshot().is_empty());
        clock.pass(&timers, 3000);
        case.assert_returns(&json!({
            "report": report,
            "done": log.done.take(),
            "rows": registry.values().len(),
        }));
    }
}

#[test]
fn tells_the_sessions_that_the_app_quits() {
    let shutdown = shutdown(&Rc::new(Timers::new(ManualClock::at(0))));
    assert!(!shutdown.is_shutting_down());
    shutdown.flag.set();
    assert!(shutdown.is_shutting_down());
}

/// An agent reads its keys one after the other. Sent without the pause, the command can be lost.
#[test]
fn types_the_keys_of_an_exit_with_their_pauses() {
    let clock = ManualClock::at(0);
    let timers = Rc::new(Timers::new(clock.clone()));
    let log = Log::new(clock.clone(), 0);
    let pty: Rc<dyn PtyHandle> = Rc::new(FakePty {
        name: "a".to_owned(),
        number: 1,
        pid: None,
        is_gone: false,
        log: log.clone(),
    });
    let steps: Vec<ExitSequenceStep> =
        serde_json::from_value(json!(["x", { "delayMs": 200 }, "/exit\r"])).unwrap();
    shutdown(&timers).write_exit_sequence(&pty, &steps);
    clock.pass(&timers, 199);
    assert_eq!(log.done.borrow().as_slice(), [json!([0, r#"write a "x""#])]);
    clock.pass(&timers, 1);
    assert_eq!(
        log.done.take(),
        [
            json!([0, r#"write a "x""#]),
            json!([200, r#"write a "/exit\r""#]),
        ]
    );
}
