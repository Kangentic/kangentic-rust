//! A real session manager for the tests of what stands on it. Nothing here starts a process: the terminal host
//! is a list of what it was asked, and the only files are in a folder that goes away with this.
//!
//! Everything runs on one thread. A test hands its story to [`play`], and time moves only by
//! [`QuietSessions::advance`].

mod host;
mod outside;
mod relay;

use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt as _;
use kangentic_activity_engine::{Engine, EngineOptions};
use kangentic_activity_tracking::{Timers, TraceRecorder};
use kangentic_agent_common::agent::cli::cli_identity::CliIdentities;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::hooks::HookNode;
use kangentic_pty_host::client::PtyHostClient;
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::WslHooks;
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::McpRelay;
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use kangentic_pty_sessions::agent::SessionAgent;
use kangentic_pty_sessions::manager::{
    ManagerParts, RESTING_GRID_DELAY, SessionManager, StartError, StartInput, TaskFoldersOnDisk,
};
use kangentic_pty_sessions::registry::SuspendedPlaceholderInput;
use kangentic_pty_sessions::reports::history_view::HistoryViewReports;
use kangentic_pty_sessions::reports::launch::{LaunchParts, LaunchReporter, describe_timeout};
use kangentic_pty_sessions::reports::network::NetworkCheck;
use kangentic_pty_sessions::reports::session_manager_reporter;
use kangentic_pty_sessions::reports::task_reap::TaskReapReporter;
use kangentic_pty_sessions::terminal_trace::TerminalTrace;
use kangentic_shared_types::{Session, SpawnSessionInput, SuspendedBy};
use serde_json::{Value, json};
use tokio::task::LocalSet;

pub use host::QuietHost;
use outside::{Heard, ManualClock, ManualTasks, Silent, Time};
use relay::NoRelay;

/// Runs a test's story on one thread, where the manager can start its tasks.
///
/// # Errors
/// When no runtime can be made.
pub fn play<T>(story: impl Future<Output = T>) -> io::Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    Ok(LocalSet::new().block_on(&runtime, story))
}

fn this_platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Linux
    }
}

fn environment() -> Environment {
    let variables = [("PATH", "/usr/bin"), ("KANGENTIC_SHELL_ENV", "off")];
    let owned = variables.map(|(name, value)| (name.to_owned(), value.to_owned()));
    owned.into_iter().collect()
}

/// Lets every task that can go on do so.
pub async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

/// An agent that declares nothing about itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainAgent;

impl AgentParser for PlainAgent {}

impl SessionAgent for PlainAgent {}

/// A session manager over a host that only writes down what it is asked.
pub struct QuietSessions {
    pub manager: Rc<SessionManager>,
    pub host: Arc<QuietHost>,
    timers: Rc<Timers>,
    clock: ManualClock,
    folder: tempfile::TempDir,
    heard: Arc<Heard>,
}

impl QuietSessions {
    /// To be called inside [`play`].
    ///
    /// # Errors
    /// When no folder can be made.
    pub async fn new() -> io::Result<Self> {
        let folder = tempfile::tempdir()?;
        let platform = this_platform();
        let clock = ManualClock::default();
        let timers = Rc::new(Timers::new(Rc::new(clock.clone())));
        let files = Arc::new(SystemFiles);
        let main = MainThread {
            timers: timers.clone(),
            tasks: Rc::new(ManualTasks),
            files: files.clone(),
            watches: Rc::new(Silent),
        };
        let silent = Arc::new(Silent);
        let heard = Arc::new(Heard::default());
        let host = Arc::new(QuietHost::default());
        let processes = Arc::new(Silent);
        let off_main = Arc::new(OffMain::new(processes.clone(), platform, None));
        let hook_node = Arc::new(HookNode::new(
            off_main.clone(),
            files.clone(),
            Arc::new(|_| std::future::ready(Vec::new()).boxed()),
            Arc::new(environment),
            platform,
        ));
        hook_node.wait(Duration::from_secs(5)).await;
        let reporter = Arc::new(session_manager_reporter(silent.clone()));
        let client = PtyHostClient::new(
            host.clone(),
            Arc::new(Time(clock.clone())),
            describe_timeout(main.clone()),
        );
        let parts = ManagerParts {
            host: client,
            host_gap: silent.clone(),
            report_host_error: Box::new(|_, _| {}),
            errors: silent.clone(),
            usage: silent.clone(),
            launches: LaunchReporter::new(LaunchParts {
                main: main.clone(),
                errors: heard.clone(),
                usage: silent.clone(),
                identities: Arc::new(CliIdentities::new(files.clone())),
                find_program: Arc::new(|_| std::future::ready(Vec::new()).boxed()),
                network: NetworkCheck::new(main.clone(), Rc::new(Silent)),
                host_gap: silent.clone(),
                platform,
            }),
            reaps: TaskReapReporter::new(
                main.clone(),
                silent.clone(),
                silent.clone(),
                silent.clone(),
                platform,
            ),
            history_views: HistoryViewReports::new(silent.clone()),
            keys: Rc::default(),
            trace: Rc::new(TerminalTrace::new(false)),
            traces: Rc::new(TraceRecorder::new(
                Rc::new(clock.clone()),
                Rc::new(Silent),
                false,
            )),
            shells: Rc::new(ShellResolver::new(
                Arc::new(|_| std::future::ready(Vec::new()).boxed()),
                off_main,
                Arc::new(environment),
                platform,
            )),
            hook_node,
            wsl_hooks: WslHooks {
                platform,
                bridges: Rc::new(Silent),
                relay: McpRelay {
                    http: Rc::new(NoRelay),
                    server: Rc::new(|| None),
                    reporter: reporter.clone(),
                    timeout: Duration::from_secs(1),
                },
                read_tracked: Rc::new(|_| unreachable!("no hook runs here")),
            },
            distros: Rc::new(Silent),
            task_folders: Arc::new(TaskFoldersOnDisk(files)),
            holds: Rc::new(CommandHolds {
                plan_approvals: Arc::default(),
                reporter: reporter.clone(),
                settle_host_files: Box::new(|_| {}),
            }),
            reporter,
            shutdown: Rc::new(Silent),
            commands: Rc::new(Silent),
            processes,
            shell_output_files: None,
            debug_snapshots: None,
            platform,
            arch: "x64",
            home: folder.path().to_string_lossy().into_owned(),
            gate: None,
            main_pid: 1000,
            resting_grid_delay: RESTING_GRID_DELAY,
            main,
        };
        let of_engine = timers.clone();
        let manager = SessionManager::new(parts, |owner| {
            Engine::new(owner, of_engine, EngineOptions::default())
        });
        manager.set_shell(Some("/bin/bash".to_owned()));
        Ok(Self {
            manager,
            host,
            timers,
            clock,
            folder,
            heard,
        })
    }

    /// The reports about starts of agents since the last call, each as what it is grouped by.
    #[must_use]
    pub fn take_launch_reports(&self) -> Vec<String> {
        self.heard.take()
    }

    /// The folder every session here works in.
    #[must_use]
    pub fn folder(&self) -> String {
        self.folder.path().to_string_lossy().into_owned()
    }

    /// What a start of a plain shell is asked with. A test changes what it needs.
    ///
    /// # Errors
    /// Never for these values.
    pub fn input(
        &self,
        session_id: &str,
        task_id: &str,
        project_id: &str,
    ) -> serde_json::Result<SpawnSessionInput> {
        serde_json::from_value(json!({
            "id": session_id, "taskId": task_id, "projectId": project_id, "cwd": self.folder(),
            "startPath": "board", "command": "",
        }))
    }

    /// Starts it through the manager. It runs, or waits in the line when no slot is free.
    ///
    /// # Errors
    /// What the manager's start says.
    pub async fn start(&self, input: SpawnSessionInput) -> Result<Session, StartError> {
        let started = self.finish(self.manager.spawn(input)).await;
        settle().await;
        started
    }

    /// [`Self::start`] for a session with an agent in it, which [`PlainAgent`] stands for.
    ///
    /// # Errors
    /// What the manager's start says.
    pub async fn start_agent(&self, input: SpawnSessionInput) -> Result<Session, StartError> {
        let start = StartInput {
            input,
            agent: Some(Rc::new(PlainAgent)),
            rebuild_command: None,
        };
        let started = self.finish(self.manager.spawn(start)).await;
        settle().await;
        started
    }

    /// Waits for the work, and lets the time pass while it waits.
    ///
    /// # Panics
    ///
    /// When the work has not ended after twenty seconds of the test's time.
    #[expect(clippy::panic, reason = "a test is to fail here, not to wait for ever")]
    pub async fn finish<T>(&self, work: impl Future<Output = T>) -> T {
        let mut work = std::pin::pin!(work);
        for _ in 0..200 {
            settle().await;
            if let Some(answer) = (&mut work).now_or_never() {
                return answer;
            }
            self.advance(100).await;
        }
        panic!("the work did not end in twenty seconds of the test's time")
    }

    /// Puts a paused session of the task there, with no terminal.
    pub fn pause_of(&self, task_id: &str, project_id: &str) -> Option<Session> {
        self.manager
            .register_suspended_placeholder(SuspendedPlaceholderInput {
                task_id: task_id.to_owned(),
                project_id: project_id.to_owned(),
                cwd: self.folder(),
                start_blocked_reason: None,
                suspended_by: Some(SuspendedBy::User),
            })
    }

    /// The session's terminal ends by itself.
    ///
    /// # Panics
    ///
    /// When the session never had a terminal.
    pub async fn exit(&self, session_id: &str, exit_code: i64) {
        let was_there = self.host.end_terminal(session_id, exit_code);
        assert!(was_there, "{session_id} has no terminal that could end");
        settle().await;
    }

    /// Lets the time pass from timer to timer.
    pub async fn advance(&self, milliseconds: u64) {
        settle().await;
        let end = self.clock.milliseconds() + milliseconds;
        while let Some(deadline) = self.timers.next_deadline() {
            let moment = u64::try_from(deadline.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX);
            if moment > end {
                break;
            }
            self.clock.move_to(moment);
            self.timers.run_due();
            settle().await;
        }
        self.clock.move_to(end);
        settle().await;
    }

    /// The number the host knows the session's terminal by.
    #[must_use]
    pub fn terminal_of(&self, session_id: &str) -> Option<u64> {
        self.host.terminal_of(session_id)
    }

    /// What the host was asked since the last call, in order. A command is as it is sent, and a request is
    /// `{"ask": method, "params": ...}`.
    #[must_use]
    pub fn take_asked(&self) -> Vec<Value> {
        self.host.take_asked()
    }
}

impl std::fmt::Debug for QuietSessions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QuietSessions")
            .finish_non_exhaustive()
    }
}
