//! What the tests put in place of programs, WSL and the log. Nothing here starts a program.

use std::cell::RefCell;
use std::fmt::{Debug, Write};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use kangentic_agent_claude::claude::cli_run::ClaudeCli;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{CliTargets, WslShellSpec, WslTags};
use kangentic_agent_common::agent::wsl_distro::{WslDistros, WslExec};
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecFailure, ExecOutput, HostExecRequest,
};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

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

/// A Claude CLI whose runs `answer` answers.
pub fn claude_cli(
    platform: Platform,
    environment: Environment,
    answer: impl Fn(&HostExecRequest) -> Answer + Send + Sync + 'static,
) -> (ClaudeCli, Runs) {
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
    let environment = Arc::new(move || environment.clone());
    let cli = ClaudeCli::new(off_main, Arc::new(targets), platform, environment);
    (cli, runs)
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

/// The warnings of this thread, from here on.
///
/// Every test shares the one that listens. With one for each test, `tracing` can remember a line as unheard,
/// because a test without any got to that line first.
pub struct Warnings(());

/// Keeps each warning for the thread it came from.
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
        metadata.target().starts_with("kangentic_agent_claude") && *metadata.level() == tracing::Level::WARN
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = String::new();
        event.record(&mut Message(&mut line));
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

    /// Every warning so far.
    pub fn all(&self) -> Vec<String> {
        WARNINGS.with_borrow(Clone::clone)
    }
}
