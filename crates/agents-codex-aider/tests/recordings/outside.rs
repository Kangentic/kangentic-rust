//! What the tests put in place of programs, distros and the log.

use std::fmt::{Debug, Write};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli_target::{CliTargets, WslShellSpec, WslTags};
use kangentic_agent_common::agent::wsl_distro::{WslDistros, WslExec};
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, CliStopMode, ExitStatus, Processes, Signal, SignalError, SignalTarget,
    SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecFailure, ExecOutput, HostExecRequest,
};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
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

/// What an app-server writes when it reads a message: its method and its params.
type Reply = Arc<dyn Fn(&str, &Value) -> Vec<Value> + Send + Sync>;

/// One `codex app-server` that a test plays. It runs until it is stopped.
pub struct AppServerRun {
    pub command: String,
    pub args: Vec<String>,
    pub options: SpawnOptions,
    reply: Reply,
    messages: Mutex<Vec<Value>>,
    ended: Mutex<ExitStatus>,
    events: Mutex<Option<UnboundedSender<ChildEvent>>>,
}

impl AppServerRun {
    /// Every message it read.
    pub fn messages(&self) -> Vec<Value> {
        self.messages.lock().unwrap().clone()
    }

    pub fn methods(&self) -> Vec<String> {
        let method = |message: &Value| message["method"].as_str().unwrap().to_owned();
        self.messages().iter().map(method).collect()
    }

    pub fn is_stopped(&self) -> bool {
        *self.ended.lock().unwrap() != ExitStatus::default()
    }

    pub fn tell(&self, event: ChildEvent) {
        if let Some(events) = &*self.events.lock().unwrap() {
            events.send(event).ok();
        }
    }

    pub fn exits(&self, code: i64) {
        let status = ExitStatus {
            code: Some(code),
            signal: None,
        };
        *self.ended.lock().unwrap() = status.clone();
        self.tell(ChildEvent::Exit(status.clone()));
        self.tell(ChildEvent::Close(status));
        *self.events.lock().unwrap() = None;
    }
}

impl ChildHandle for AppServerRun {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        self.ended.lock().unwrap().clone()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        let message: Value = serde_json::from_slice(chunk).unwrap();
        let replies = (self.reply)(message["method"].as_str().unwrap(), &message["params"]);
        for mut reply in replies {
            // A notification has a method of its own, and an answer the id of what it answers.
            if reply.get("method").is_none() {
                reply["id"] = message["id"].clone();
            }
            self.tell(ChildEvent::Stdout(format!("{reply}\n").into_bytes()));
        }
        self.messages.lock().unwrap().push(message);
    }

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        unreachable!("a hosted run is stopped with what it started")
    }

    fn is_hosted(&self) -> bool {
        true
    }

    fn stop_tree(&self, _mode: CliStopMode) {
        self.exits(0);
    }
}

/// Every app-server that was started, oldest first.
#[derive(Clone, Default)]
pub struct AppServers(Arc<Mutex<Vec<Arc<AppServerRun>>>>);

impl AppServers {
    /// Plays each app-server `off_main` starts from now on.
    pub fn played_by(
        off_main: &OffMain,
        reply: impl Fn(&str, &Value) -> Vec<Value> + Send + Sync + 'static,
    ) -> Self {
        let servers = Self::default();
        let (started, reply) = (servers.clone(), Arc::new(reply) as Reply);
        off_main.set_cli_spawner(Some(Arc::new(move |command, args, options| {
            let (events, receiver) = unbounded_channel();
            let run = Arc::new(AppServerRun {
                command: command.to_owned(),
                args: args.to_vec(),
                options: options.clone(),
                reply: Arc::clone(&reply),
                messages: Mutex::default(),
                ended: Mutex::default(),
                events: Mutex::new(Some(events)),
            });
            started.0.lock().unwrap().push(Arc::clone(&run));
            Child {
                handle: run,
                events: receiver,
            }
        })));
        servers
    }

    pub fn started(&self) -> Vec<Arc<AppServerRun>> {
        self.0.lock().unwrap().clone()
    }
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
