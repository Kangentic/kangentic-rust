//! What the tests put in place of programs, distros and the log.

use std::fmt::{Debug, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_target::{CliTargets, WslShellSpec, WslTags};
use kangentic_agent_common::agent::host_files::{
    HostAnswer, HostCommandRequest, HostCommandResult, HostFileContent, HostFileWrite,
    HostFilesChanged, JsonPatchRequest, JsonPatchResult, PathPresence, PlaceFiles, SshPlaceFiles,
};
use kangentic_agent_common::agent::wsl_distro::{WslDistros, WslExec};
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, CliStopMode, ExitStatus, NodeError, Processes, Signal,
    SignalError, SignalTarget, SpawnOptions,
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
    pub fn asked(
        &self,
        describe: impl Fn(&str, &[String], &HostExecRequest) -> Value,
    ) -> Vec<Value> {
        let describe = |request: &HostExecRequest| match &request.command {
            ExecCommand::File { file, args } => describe(file, args, request),
            ExecCommand::Line(line) => json!(line),
        };
        self.0.lock().unwrap().iter().map(describe).collect()
    }
}

/// For [`failed`] and [`host_hangs`]: a run that does not end.
pub const HANGS: &str = "hangs";

/// Runs of programs that `answer` answers, from the program and its arguments.
pub fn pretend_programs(
    platform: Platform,
    answer: impl Fn(&str) -> Result<ExecOutput, ExecError> + Send + Sync + 'static,
) -> (Arc<OffMain>, Runs) {
    let runs = Runs::default();
    let off_main = OffMain::new(Arc::new(NoProcesses), platform, None);
    let asked = runs.clone();
    off_main.set_executor(Some(Arc::new(move |request, _budget| {
        let answer = match &request.command {
            ExecCommand::File { file, args } => answer(&format!("{file} {}", args.join(" "))),
            ExecCommand::Line(line) => answer(line),
        };
        asked.0.lock().unwrap().push(request);
        Box::pin(async move {
            // A program never answers in the same moment.
            tokio::task::yield_now().await;
            let hangs = matches!(&answer, Err(error) if error.to_string() == HANGS);
            if hangs {
                std::future::pending().await
            } else {
                answer
            }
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
    /// Whether it goes on after it was told to stop.
    lingers: Arc<AtomicBool>,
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

    /// Ends what it sends, with no end of the program.
    pub fn hangs_up(&self) {
        *self.events.lock().unwrap() = None;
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
        let Ok(message) = serde_json::from_slice::<Value>(chunk) else {
            // The prompt of a run that prints its answer.
            self.messages
                .lock()
                .unwrap()
                .push(json!(String::from_utf8_lossy(chunk)));
            return;
        };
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
        if !self.lingers.load(Ordering::Relaxed) {
            self.exits(0);
        }
    }
}

/// Every app-server that was started, oldest first.
#[derive(Clone, Default)]
pub struct AppServers {
    started: Arc<Mutex<Vec<Arc<AppServerRun>>>>,
    lingers: Arc<AtomicBool>,
}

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
                lingers: Arc::clone(&started.lingers),
                events: Mutex::new(Some(events)),
            });
            started.started.lock().unwrap().push(Arc::clone(&run));
            Child {
                handle: run,
                events: receiver,
            }
        })));
        servers
    }

    pub fn started(&self) -> Vec<Arc<AppServerRun>> {
        self.started.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.started.lock().unwrap().clear();
    }

    /// Lets each one go on after it is told to stop, until the test ends it.
    pub fn linger(&self) {
        self.lingers.store(true, Ordering::Relaxed);
    }
}

type HostReply = dyn Fn(&HostCommandRequest) -> Result<HostCommandResult, NodeError> + Send + Sync;

/// A host that only runs commands, which `reply` answers.
#[derive(Clone)]
pub struct Host {
    reply: Arc<HostReply>,
    asked: Arc<Mutex<Vec<HostCommandRequest>>>,
}

impl Host {
    pub fn that_answers(
        reply: impl Fn(&HostCommandRequest) -> Result<HostCommandResult, NodeError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        let reply = Arc::new(reply);
        Self {
            reply,
            asked: Arc::default(),
        }
    }

    pub fn files(&self) -> PlaceFiles {
        PlaceFiles(Arc::new(self.clone()))
    }

    /// Every command it was asked to run.
    pub fn asked(&self) -> Vec<HostCommandRequest> {
        self.asked.lock().unwrap().clone()
    }
}

/// A command of a host that never answers.
pub fn host_hangs() -> NodeError {
    NodeError {
        message: HANGS.to_owned(),
        code: None,
    }
}

/// A host that cannot be reached.
pub fn host_gone() -> NodeError {
    NodeError {
        message: "the host is gone".to_owned(),
        code: None,
    }
}

/// A command that ended well.
pub fn host_printed(stdout: &str) -> HostCommandResult {
    HostCommandResult {
        code: Some(0),
        stdout: stdout.to_owned(),
        ..HostCommandResult::default()
    }
}

impl SshPlaceFiles for Host {
    fn read_file<'a>(&'a self, _host_path: &'a str) -> HostAnswer<'a, HostFileContent> {
        unreachable!("a test read a file of the host")
    }

    fn json_patch(&self, _request: JsonPatchRequest) -> HostAnswer<'_, JsonPatchResult> {
        unreachable!("a test changed a file of the host")
    }

    fn write_files(&self, _files: Vec<HostFileWrite>) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!("a test wrote a file of the host")
    }

    fn remove_files(
        &self,
        _paths: Vec<String>,
        _expect: Option<IndexMap<String, String>>,
    ) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!("a test removed a file of the host")
    }

    fn path_presence(&self, _paths: Vec<String>) -> HostAnswer<'_, Vec<PathPresence>> {
        unreachable!("a test looked for a file of the host")
    }

    fn run_command(&self, request: HostCommandRequest) -> HostAnswer<'_, HostCommandResult> {
        let answer = (self.reply)(&request);
        self.asked.lock().unwrap().push(request);
        if matches!(&answer, Err(error) if error.message == HANGS) {
            return std::future::pending().boxed();
        }
        std::future::ready(answer).boxed()
    }

    fn is_command_not_started(&self, _error: &str) -> bool {
        false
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
    detection_with(computer, off_main, true)
}

/// [`detection_of`], with distros that answer or fail.
pub fn detection_with(
    computer: &Computer,
    off_main: Arc<OffMain>,
    distros_answer: bool,
) -> Arc<DetectionServices> {
    let read_distro: WslExec = Arc::new(move |args, _timeout| {
        if !distros_answer {
            return std::future::ready(failed("timeout")).boxed();
        }
        let root = r"\\wsl.localhost\Ubuntu";
        let answer = match args.len() {
            6 => "__KANGENTIC_ENV_BEGIN__\nHOME=/home/dev\nPATH=/usr/bin\n__KANGENTIC_ENV_END__\n"
                .to_owned(),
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
        metadata
            .target()
            .starts_with(&env!("CARGO_PKG_NAME").replace('-', "_"))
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
    kangentic_port_fixtures::keep_every_line();
    let answer = tracing::subscriber::with_default(log.clone(), work);
    let lines = std::mem::take(&mut *log.0.lock().unwrap());
    (answer, lines)
}
