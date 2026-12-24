//! What the tests put in place of programs, distros and the log.

use std::fmt::{Debug, Write};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli_target::{CliTargets, WslShellSpec, WslTags};
use kangentic_agent_common::agent::wsl_distro::{WslDistros, WslExec};
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecFailure, ExecOutput, HostExecRequest,
};
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use crate::Computer;

struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

/// Every run that was asked for.
#[derive(Clone, Default)]
pub struct Runs(Arc<Mutex<Vec<HostExecRequest>>>);

impl Runs {
    pub fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    /// What `describe` says of each, from its program, its arguments and the request.
    pub fn asked(&self, describe: impl Fn(&str, &[String], &HostExecRequest) -> Value) -> Vec<Value> {
        let describe = |request: &HostExecRequest| match &request.command {
            ExecCommand::File { file, args } => describe(file, args, request),
            ExecCommand::Line(line) => json!(line),
        };
        self.0.lock().unwrap().iter().map(describe).collect()
    }
}

/// Runs of programs that `answer` answers, from the program's name.
pub fn programs(
    platform: Platform,
    answer: impl Fn(&str) -> Result<ExecOutput, ExecError> + Send + Sync + 'static,
) -> (Arc<OffMain>, Runs) {
    let runs = Runs::default();
    let off_main = OffMain::new(Arc::new(NoProcesses), platform, None);
    let asked = runs.clone();
    off_main.set_executor(Some(Arc::new(move |request, _budget| {
        let answer = match &request.command {
            ExecCommand::File { file, .. } => answer(file),
            ExecCommand::Line(line) => answer(line),
        };
        asked.0.lock().unwrap().push(request);
        Box::pin(async move {
            // A program never answers in the same moment.
            tokio::task::yield_now().await;
            answer
        })
    })));
    (Arc::new(off_main), runs)
}

pub fn printed(stdout: &str) -> Result<ExecOutput, ExecError> {
    Ok(ExecOutput {
        stdout: stdout.to_owned(),
        stderr: String::new(),
    })
}

/// A run that failed, by how it ended.
pub fn failed(how: &str) -> Result<ExecOutput, ExecError> {
    let exit_code = match how {
        "untracked" => Some(1),
        "refused" => Some(128),
        _ => None,
    };
    Err(ExecError::Failed(Box::new(ExecFailure {
        message: how.to_owned(),
        code: (how == "not-started").then(|| "ENOENT".to_owned()),
        exit_code,
        killed: how == "timeout",
        signal: (how == "timeout").then(|| "SIGTERM".to_owned()),
        stdout: String::new(),
        stderr: String::new(),
        cmd: None,
    })))
}

/// Enough of the tags of a task's processes to start something in a distro.
struct TestTags;

impl WslTags for TestTags {
    fn list_in_wsl_env(
        &self,
        mut environment: Environment,
        names: &[String],
        _inherited_wsl_env: Option<&str>,
    ) -> Environment {
        let names: Vec<String> = names.iter().map(|name| format!("{name}/u")).collect();
        environment.insert("WSLENV".to_owned(), names.join(":"));
        environment
    }

    fn parse_wsl_shell_spec(&self, _shell: &str) -> Option<WslShellSpec> {
        None
    }

    fn parse_default_distro(&self, _output: &str) -> Option<String> {
        None
    }
}

/// What looks for a CLI, on a computer whose programs are `off_main`. Its distros all look the same.
pub fn detection_of(computer: &Computer, off_main: Arc<OffMain>) -> Arc<DetectionServices> {
    let read_distro: WslExec = Arc::new(|args, _timeout| {
        let root = r"\\wsl.localhost\Ubuntu";
        let answer = match args.len() {
            6 => "__KANGENTIC_ENV_BEGIN__\nHOME=/home/dev\nPATH=/usr/bin\n__KANGENTIC_ENV_END__\n".to_owned(),
            _ => format!("{root}\\home\\dev\n{root}\nnat\n"),
        };
        std::future::ready(printed(&answer)).boxed()
    });
    let machine = &computer.machine;
    let distros = Arc::new(WslDistros::new(read_distro, Arc::clone(&machine.clock)));
    let targets = CliTargets::new(
        Arc::clone(&off_main),
        Arc::clone(&distros),
        Arc::new(TestTags),
        machine.platform,
    )
    .with_environment(Arc::new(Environment::new));
    let mut services = DetectionServices::new(
        Arc::clone(&computer.disk) as _,
        off_main,
        distros,
        Arc::new(targets),
        Arc::clone(&machine.clock),
        machine.platform,
    );
    services.environment = Arc::new(Environment::new);
    services.look_up = Arc::new(|_name| std::future::ready(Vec::new()).boxed());
    Arc::new(services)
}

/// Keeps the message of each line of the log.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

struct Message<'a>(&'a mut String);

impl Visit for Message<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("kangentic_agents_codex_aider")
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = String::new();
        event.record(&mut Message(&mut line));
        self.0.lock().unwrap().push(line);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// The answer of `work`, with what it wrote to the log on this thread.
pub fn logged<Answer>(work: impl FnOnce() -> Answer) -> (Answer, Vec<String>) {
    let log = Log::default();
    let answer = tracing::subscriber::with_default(log.clone(), work);
    let lines = std::mem::take(&mut *log.0.lock().unwrap());
    (answer, lines)
}
