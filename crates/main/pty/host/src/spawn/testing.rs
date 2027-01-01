//! Programs that only exist in a test.

use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ExitStatus, NodeError, Processes, Signal, SignalError,
    SignalTarget, SpawnOptions,
};
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::LocalSet;

use super::own_executable::OwnExecutables;
use super::starter::ProgramStarter;
use crate::lock;
use crate::protocol::CliSpawnParams;

/// The program of the app itself.
pub(crate) const OWN_PROGRAM: &str = "/opt/Kangentic/kangentic";

/// What was asked of a [`FakeChild`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    Write(String),
    EndStdin,
    Kill(Signal),
}

/// A child a test plays.
pub(crate) struct FakeChild {
    line: String,
    pub options: SpawnOptions,
    /// The first is 4321.
    pub pid: u32,
    was_started: bool,
    /// The thread that started it.
    pub thread: Option<String>,
    status: Mutex<ExitStatus>,
    asked: Mutex<Vec<Asked>>,
    events: UnboundedSender<ChildEvent>,
}

impl FakeChild {
    pub fn tell(&self, event: ChildEvent) {
        if let ChildEvent::Exit(status) = &event {
            *lock(&self.status) = status.clone();
        }
        // Nobody listens to a `taskkill` without a pin.
        drop(self.events.send(event));
    }

    /// `exit` and then `close`.
    pub fn exits(&self, code: i64) {
        let status = ExitStatus {
            code: Some(code),
            signal: None,
        };
        self.tell(ChildEvent::Exit(status.clone()));
        self.tell(ChildEvent::Close(status));
    }

    pub fn asked(&self) -> Vec<Asked> {
        lock(&self.asked).clone()
    }

    /// Its program and arguments.
    pub fn line(&self) -> &str {
        &self.line
    }
}

impl ChildHandle for FakeChild {
    fn pid(&self) -> Option<u32> {
        self.was_started.then_some(self.pid)
    }

    fn exit_status(&self) -> ExitStatus {
        lock(&self.status).clone()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        lock(&self.asked).push(Asked::Write(String::from_utf8_lossy(chunk).into_owned()));
    }

    fn end_stdin(&self) {
        lock(&self.asked).push(Asked::EndStdin);
    }

    fn kill(&self, signal: Signal) -> bool {
        lock(&self.asked).push(Asked::Kill(signal));
        true
    }
}

/// Why the next start fails, and the exit code Node gives such a child.
struct Refusal(NodeError, Option<i64>);

/// Starts a [`FakeChild`] each time.
#[derive(Default)]
pub(crate) struct FakeProcesses {
    started: Mutex<Vec<Arc<FakeChild>>>,
    signals: Mutex<Vec<(SignalTarget, Option<Signal>)>>,
    refusal: Mutex<Option<Refusal>>,
}

impl FakeProcesses {
    pub fn started(&self) -> Vec<Arc<FakeChild>> {
        lock(&self.started).clone()
    }

    /// The newest child.
    pub fn last(&self) -> Arc<FakeChild> {
        self.started().pop().unwrap()
    }

    /// Waits for the first child.
    pub async fn next(&self) -> Arc<FakeChild> {
        while lock(&self.started).is_empty() {
            tokio::task::yield_now().await;
        }
        self.last()
    }

    pub fn lines(&self) -> Vec<String> {
        self.started()
            .iter()
            .map(|child| child.line.clone())
            .collect()
    }

    pub fn signals(&self) -> Vec<(SignalTarget, Option<Signal>)> {
        lock(&self.signals).clone()
    }

    pub fn refuse_next(&self, message: &str, code: &str, exit_code: Option<i64>) {
        let error = NodeError {
            message: message.to_owned(),
            code: Some(code.to_owned()),
        };
        *lock(&self.refusal) = Some(Refusal(error, exit_code));
    }
}

/// Starting this ends the thread that does it.
pub(crate) const DEADLY_PROGRAM: &str = "deadly";

impl Processes for FakeProcesses {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        assert_ne!(
            command, DEADLY_PROGRAM,
            "the worker dies, as the test wants"
        );
        let refusal = lock(&self.refusal).take();
        let mut started = lock(&self.started);
        let (events, receiver) = unbounded_channel();
        let child = Arc::new(FakeChild {
            line: [&[command.to_owned()], args].concat().join(" "),
            options: options.clone(),
            pid: 4321 + u32::try_from(started.len()).unwrap(),
            was_started: refusal.is_none(),
            thread: std::thread::current().name().map(str::to_owned),
            status: Mutex::default(),
            asked: Mutex::default(),
            events,
        });
        if let Some(Refusal(error, code)) = refusal {
            let status = ExitStatus { code, signal: None };
            *lock(&child.status) = status.clone();
            child.tell(ChildEvent::Failed(error));
            child.tell(ChildEvent::Close(status));
        }
        started.push(Arc::clone(&child));
        Child {
            handle: child,
            events: receiver,
        }
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        lock(&self.signals).push((target, signal));
        Ok(())
    }
}

pub(crate) fn starter_over(processes: &Arc<FakeProcesses>, platform: Platform) -> ProgramStarter {
    let own = OwnExecutables::new(
        OWN_PROGRAM.to_owned(),
        None,
        platform,
        Arc::new(SystemFiles),
    );
    ProgramStarter {
        processes: Arc::clone(processes) as Arc<dyn Processes>,
        platform,
        own: Arc::new(own),
        list: Arc::new(|| async { Vec::new() }.boxed()),
        monitor: Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default()))),
    }
}

pub(crate) fn cli_params(process_id: u64) -> CliSpawnParams {
    CliSpawnParams {
        process_id,
        command: "agent-cli".to_owned(),
        args: Vec::new(),
        cwd: "/mock".to_owned(),
        shell: false,
        env: IndexMapEnvironment::default(),
        detached: false,
        stdio: None,
        windows_hide: None,
        outlives_app: None,
        stdin_file: None,
        user_command: None,
        windows_verbatim_arguments: None,
        caller: None,
    }
}

type IndexMapEnvironment = kangentic_agent_common::shared::child_env::Environment;

pub(crate) async fn on_local_set<T>(test: impl Future<Output = T>) -> T {
    LocalSet::new().run_until(test).await
}

/// Lets every task run that has something to do.
pub(crate) async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}
