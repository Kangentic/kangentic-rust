//! What the tests put in place of programs, WSL and the log. Nothing here starts a program.

use std::cell::RefCell;
use std::fmt::{Debug, Write};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{CliTargets, WslShellSpec, WslTags};
use kangentic_agent_common::agent::wsl_distro::{WslDistros, WslExec};
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ExitStatus, Processes, Signal, SignalError, SignalTarget,
    SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecFailure, ExecOutput, HostExecRequest,
};
use tokio::sync::mpsc;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use crate::computer::Computer;

struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

/// How a run ends, and after how long.
pub struct Answer {
    pub after: Duration,
    pub result: Result<String, ExecError>,
}

impl Answer {
    pub fn prints(stdout: impl Into<String>) -> Self {
        Self {
            after: Duration::ZERO,
            result: Ok(stdout.into()),
        }
    }

    pub fn fails(message: &str) -> Self {
        Self {
            after: Duration::ZERO,
            result: Err(ExecError::Other(message.to_owned())),
        }
    }

    /// The program ran, or was started at least, and this is how it ended.
    pub fn ends(failure: ExecFailure) -> Self {
        Self {
            after: Duration::ZERO,
            result: Err(ExecError::Failed(Box::new(failure))),
        }
    }

    pub const fn after(mut self, wait: Duration) -> Self {
        self.after = wait;
        self
    }
}

/// Every run that was asked for.
#[derive(Clone, Default)]
pub struct Runs(Arc<Mutex<Vec<HostExecRequest>>>);

impl Runs {
    pub fn all(&self) -> Vec<HostExecRequest> {
        self.0.lock().unwrap().clone()
    }

    /// The command of each, as one line.
    pub fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().map(line_of).collect()
    }
}

/// The command as one line. For a file with arguments they are in brackets, so the two differ.
pub fn line_of(request: &HostExecRequest) -> String {
    match &request.command {
        ExecCommand::Line(line) => line.clone(),
        ExecCommand::File { file, args } => format!("{file} {args:?}"),
    }
}

/// A child that was started: its command as one line, and what it read.
type Started = Arc<Mutex<Vec<(String, Arc<FakeChild>)>>>;

/// A child that has already ended.
#[derive(Default)]
pub struct FakeChild(Mutex<String>);

impl FakeChild {
    pub fn read(&self) -> String {
        self.0.lock().unwrap().clone()
    }
}

const ENDED_WELL: ExitStatus = ExitStatus {
    code: Some(0),
    signal: None,
};

impl ChildHandle for FakeChild {
    fn pid(&self) -> Option<u32> {
        Some(4321)
    }

    fn exit_status(&self) -> ExitStatus {
        ENDED_WELL
    }

    fn write_stdin(&self, chunk: &[u8]) {
        self.0
            .lock()
            .unwrap()
            .push_str(&String::from_utf8_lossy(chunk));
    }

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        unreachable!("a test ended a process")
    }
}

/// The programs of a computer, and what was asked of them.
pub struct Outside {
    pub off_main: Arc<OffMain>,
    pub targets: Arc<CliTargets>,
    pub runs: Runs,
    platform: Platform,
}

impl Outside {
    /// Programs whose runs `answer` answers.
    pub fn answering(
        platform: Platform,
        answer: impl Fn(&HostExecRequest) -> Answer + Send + Sync + 'static,
    ) -> Self {
        let runs = Runs::default();
        let off_main = OffMain::new(Arc::new(NoProcesses), platform, None);
        let asked = runs.clone();
        off_main.set_executor(Some(Arc::new(move |request, _budget| {
            let Answer { after, result } = answer(&request);
            asked.0.lock().unwrap().push(request);
            Box::pin(async move {
                tokio::time::sleep(after).await;
                let printed = |stdout| ExecOutput {
                    stdout,
                    stderr: String::new(),
                };
                result.map(printed)
            })
        })));
        let off_main = Arc::new(off_main);
        let targets = CliTargets::new(
            Arc::clone(&off_main),
            Arc::new(ubuntu()),
            Arc::new(NoTags),
            platform,
        );
        Self {
            off_main,
            targets: Arc::new(targets),
            runs,
            platform,
        }
    }

    /// Programs that no test asks.
    pub fn silent(platform: Platform) -> Self {
        Self::answering(platform, |request| {
            unreachable!("a test ran {}", line_of(request))
        })
    }

    /// Lets every child that is started print this and end.
    pub fn starts(&self, printed: &'static str) -> Started {
        let started = Started::default();
        let children = Arc::clone(&started);
        let spawn = move |command: &str, args: &[String], _options: &SpawnOptions| {
            let child = Arc::new(FakeChild::default());
            let line = format!("{command} {args:?}");
            children.lock().unwrap().push((line, Arc::clone(&child)));
            let (tell, events) = mpsc::unbounded_channel();
            for event in [
                ChildEvent::Spawned,
                ChildEvent::Stdout(printed.into()),
                ChildEvent::Exit(ENDED_WELL),
                ChildEvent::Close(ENDED_WELL),
            ] {
                tell.send(event).unwrap();
            }
            Child {
                handle: child,
                events,
            }
        };
        self.off_main.set_cli_spawner(Some(Arc::new(spawn)));
        started
    }

    /// What finds a CLI, on this computer and with the variables it has.
    pub fn services(&self, computer: &Computer) -> Arc<DetectionServices> {
        let mut services = DetectionServices::new(
            Arc::clone(&computer.disk) as _,
            Arc::clone(&self.off_main),
            Arc::new(ubuntu()),
            Arc::clone(&self.targets),
            Arc::clone(&computer.clock) as _,
            self.platform,
        );
        services.environment = Arc::clone(&computer.machine.environment);
        Arc::new(services)
    }

    pub fn cli_runs(&self, computer: &Computer) -> Arc<CliRuns> {
        Arc::new(CliRuns::new(
            Arc::clone(&self.off_main),
            Arc::clone(&self.targets),
            Arc::clone(&computer.disk) as _,
            self.platform,
        ))
    }
}

/// A distro with the home `/home/dev`.
fn ubuntu() -> WslDistros {
    let run: WslExec = Arc::new(|args, _timeout| {
        let stdout = match args.len() {
            3 => "",
            6 => "__KANGENTIC_ENV_BEGIN__\nPATH=/usr/bin\nHOME=/home/dev\n__KANGENTIC_ENV_END__\n",
            _ => "\\\\wsl.localhost\\Ubuntu\\home\\dev\n\\\\wsl.localhost\\Ubuntu\nnat\n",
        };
        Box::pin(async move {
            Ok(ExecOutput {
                stdout: stdout.to_owned(),
                stderr: String::new(),
            })
        })
    });
    WslDistros::new(run, Arc::new(SystemClock))
}

/// No run of these tests has a tag to hand on.
struct NoTags;

impl WslTags for NoTags {
    fn list_in_wsl_env(
        &self,
        environment: Environment,
        _names: &[String],
        _inherited_wsl_env: Option<&str>,
    ) -> Environment {
        environment
    }

    fn parse_wsl_shell_spec(&self, _shell: &str) -> Option<WslShellSpec> {
        None
    }

    fn parse_default_distro(&self, _output: &str) -> Option<String> {
        None
    }
}

thread_local! {
    static WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The same of all threads, for work that is done on another one.
static OF_ALL_THREADS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The warnings and errors of this thread, from here on.
///
/// Every test shares the one that listens. With one for each test, `tracing` can remember a line as unheard,
/// because a test without any got to that line first.
pub struct Warnings(());

/// Keeps each warning and error for the thread it came from.
struct Listener;

struct Message<'a>(&'a mut String);

impl Visit for Message<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl Subscriber for Listener {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata
            .target()
            .starts_with(&env!("CARGO_PKG_NAME").replace('-', "_"))
            && *metadata.level() <= tracing::Level::WARN
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = String::new();
        event.record(&mut Message(&mut line));
        OF_ALL_THREADS.lock().unwrap().push(line.clone());
        WARNINGS.with_borrow_mut(|warnings| warnings.push(line));
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

impl Warnings {
    pub fn listen() -> Self {
        static LISTENS: Once = Once::new();
        LISTENS.call_once(|| tracing::subscriber::set_global_default(Listener).unwrap());
        WARNINGS.take();
        Self(())
    }

    /// Every one so far.
    pub fn all(&self) -> Vec<String> {
        WARNINGS.with_borrow(Clone::clone)
    }

    /// Whether any thread said a line that starts so. Other tests may have said it, so ask for one only yours can say.
    pub fn any_thread_said(&self, start: &str) -> bool {
        let all = OF_ALL_THREADS.lock().unwrap();
        all.iter().any(|line| line.starts_with(start))
    }
}
