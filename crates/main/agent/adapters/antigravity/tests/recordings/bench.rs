//! What an adapter is made from, with a disk, programs and terminals only a test has.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_adapters_shared::antigravity_qwen::spawn::AdapterServices;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{CliTargets, WslShellSpec, WslTags};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::wsl_distro::{WslDistros, WslExec};
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, CliStopMode, ExitStatus, Processes, Signal, SignalError,
    SignalTarget, SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecFailure, ExecOutput, HostExecRequest,
};
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPty, OffMainPtyOptions, PtyArguments, PtyEvent, PtyHandle,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};

/// What the app's program holds.
pub const PROGRAM: &str = "// event-bridge";

struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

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

/// What programs answer, one after another, and what was asked of them.
#[derive(Default)]
pub struct Programs {
    answers: Mutex<VecDeque<Result<ExecOutput, ExecError>>>,
    asked: Mutex<Vec<HostExecRequest>>,
}

impl Programs {
    pub fn answer(&self, answer: Result<ExecOutput, ExecError>) {
        self.answers.lock().unwrap().push_back(answer);
    }

    /// Every run so far, as one line each.
    pub fn asked(&self) -> Vec<String> {
        let line = |request: &HostExecRequest| match &request.command {
            ExecCommand::Line(line) => line.clone(),
            ExecCommand::File { file, args } => {
                [std::slice::from_ref(file), args].concat().join(" ")
            }
        };
        self.asked.lock().unwrap().iter().map(line).collect()
    }
}

/// A CLI that a test plays, or the terminal of one.
pub struct Run {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    written: Mutex<String>,
    status: Mutex<ExitStatus>,
    child: Option<UnboundedSender<ChildEvent>>,
    terminal: Mutex<Option<UnboundedSender<PtyEvent>>>,
}

impl Run {
    /// Everything it read from its stdin.
    pub fn written(&self) -> String {
        self.written.lock().unwrap().clone()
    }

    pub fn is_stopped(&self) -> bool {
        *self.status.lock().unwrap() != ExitStatus::default()
    }

    pub fn prints(&self, text: &str) {
        if let Some(child) = &self.child {
            child
                .send(ChildEvent::Stdout(text.as_bytes().to_vec()))
                .ok();
        }
        if let Some(terminal) = &*self.terminal.lock().unwrap() {
            terminal.send(PtyEvent::Data(text.to_owned())).ok();
        }
    }

    /// The program that holds its terminal is gone, and tells no exit.
    pub fn loses_its_terminal(&self) {
        self.terminal.lock().unwrap().take();
    }

    pub fn exits(&self, code: i64) {
        let status = ExitStatus {
            code: Some(code),
            signal: None,
        };
        *self.status.lock().unwrap() = status.clone();
        if let Some(child) = &self.child {
            child.send(ChildEvent::Exit(status.clone())).ok();
            child.send(ChildEvent::Close(status)).ok();
        }
        if let Some(terminal) = &*self.terminal.lock().unwrap() {
            let exit = PtyEvent::Exit {
                exit_code: code,
                signal: None,
            };
            terminal.send(exit).ok();
        }
    }
}

impl ChildHandle for Run {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        self.status.lock().unwrap().clone()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        self.written
            .lock()
            .unwrap()
            .push_str(&String::from_utf8_lossy(chunk));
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

impl PtyHandle for Run {
    fn pid(&self) -> u32 {
        1
    }

    fn write(&self, data: &str) {
        self.written.lock().unwrap().push_str(data);
    }

    fn resize(&self, _cols: u16, _rows: u16) {}

    fn kill(&self) {
        self.exits(0);
    }
}

/// Every CLI that was started, with its pipes or in a terminal.
#[derive(Clone, Default)]
pub struct Runs(Arc<Mutex<Vec<Arc<Run>>>>);

impl Runs {
    pub fn started(&self) -> Vec<Arc<Run>> {
        self.0.lock().unwrap().clone()
    }

    /// The newest run, once there is one.
    pub async fn next(&self) -> Arc<Run> {
        loop {
            if let Some(run) = self.started().pop() {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    fn add(&self, run: Run) -> Arc<Run> {
        let run = Arc::new(run);
        self.0.lock().unwrap().push(Arc::clone(&run));
        run
    }

    fn start(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let (child, events) = unbounded_channel();
        let handle = self.add(Run {
            command: command.to_owned(),
            args: args.to_vec(),
            cwd: options.cwd.clone(),
            written: Mutex::default(),
            status: Mutex::default(),
            child: Some(child),
            terminal: Mutex::default(),
        });
        Child { handle, events }
    }

    fn open(&self, file: &str, args: &PtyArguments, options: &OffMainPtyOptions) -> OffMainPty {
        let PtyArguments::List(args) = args else {
            unreachable!("a test's terminal takes a list")
        };
        let (terminal, events) = unbounded_channel();
        let handle = self.add(Run {
            command: file.to_owned(),
            args: args.clone(),
            cwd: Some(options.cwd.clone()),
            written: Mutex::default(),
            status: Mutex::default(),
            child: None,
            terminal: Mutex::new(Some(terminal)),
        });
        OffMainPty { handle, events }
    }
}

pub struct Bench {
    pub disk: Arc<FakeDisk>,
    pub programs: Arc<Programs>,
    pub runs: Runs,
    pub services: AdapterServices,
}

impl Bench {
    /// The app is in `/app`, and its hook program holds what the original's bridge does, so a copy of one is a
    /// copy of the other.
    pub fn new(platform: Platform, environment: Environment) -> Self {
        let (hook, home, temp_directory) = if platform.is_windows() {
            (
                r"C:\app\kangentic-hook.exe",
                r"C:\Users\dev",
                r"C:\Users\dev\Temp",
            )
        } else {
            ("/app/kangentic-hook", "/home/dev", "/tmp")
        };
        Self::with_hook(platform, environment, hook, home, temp_directory)
    }

    pub fn with_hook(
        platform: Platform,
        environment: Environment,
        hook: &str,
        home: &str,
        temp_directory: &str,
    ) -> Self {
        let disk = Arc::new(FakeDisk::default());
        disk.put(hook, PROGRAM);
        let programs = Arc::new(Programs::default());
        let runs = Runs::default();
        let off_main = Arc::new(OffMain::new(Arc::new(NoProcesses), platform, None));
        let asked = Arc::clone(&programs);
        off_main.set_executor(Some(Arc::new(move |request, _budget| {
            asked.asked.lock().unwrap().push(request);
            let answer = asked.answers.lock().unwrap().pop_front();
            let answer = answer.unwrap_or_else(|| Err(failed(1, "", "not expected")));
            Box::pin(async move {
                // A program never answers in the same moment.
                tokio::task::yield_now().await;
                answer
            })
        })));
        let started = runs.clone();
        off_main.set_cli_spawner(Some(Arc::new(move |command, args, options| {
            started.start(command, args, options)
        })));
        let opened = runs.clone();
        off_main.set_pty_spawner(Some(Arc::new(move |file, args, options| {
            let terminal = opened.open(file, args, options);
            Box::pin(async move { Ok(terminal) })
        })));
        // A distro named `Gone` cannot be read.
        let run: WslExec = Arc::new(|args, _| {
            Box::pin(async move {
                if args.get(1).is_some_and(|distro| distro == "Gone") {
                    Err(failed(1, "", "no such distribution"))
                } else {
                    printed(answer_of_the_distro(&args))
                }
            })
        });
        let distros = Arc::new(WslDistros::new(run, Arc::new(SystemClock)));
        let targets = CliTargets::new(
            Arc::clone(&off_main),
            Arc::clone(&distros),
            Arc::new(NoTags),
            platform,
        );
        let targets = Arc::new(targets.with_environment(Arc::new(Environment::new)));
        let mut detection = DetectionServices::new(
            disk.clone(),
            Arc::clone(&off_main),
            distros,
            Arc::clone(&targets),
            Arc::new(SystemClock),
            platform,
        );
        let read = environment.clone();
        detection.environment = Arc::new(move || read.clone());
        detection.look_up = Arc::new(|_| Box::pin(async { Vec::new() }));
        let cli_runs = CliRuns::new(off_main, Arc::clone(&targets), disk.clone(), platform);
        let services = AdapterServices {
            disk: disk.clone(),
            detection: Arc::new(detection),
            targets,
            runs: Arc::new(cli_runs),
            hook: AgentHook::new(hook, platform),
            open_pty: Arc::new(|_, _, _| unreachable!("a test opened a terminal in this process")),
            #[expect(clippy::cast_precision_loss, reason = "a time in milliseconds fits")]
            birth_time: Arc::new(|_| Some(RECORDED_AT_MS as f64)),
            platform,
            environment: Arc::new(move || environment.clone()),
            home: home.to_owned(),
            temp_directory: temp_directory.to_owned(),
            names_task_session: Arc::new(names_task_session),
            identify_rejected_home_settings: Arc::new(|_, _| None),
        };
        Self {
            disk,
            programs,
            runs,
            services,
        }
    }
}

/// `urlNamesTaskSessionCaller`, for the addresses these tests use.
fn names_task_session(url: &str) -> bool {
    let path = url.split("/mcp/").nth(1);
    let caller = path.and_then(|path| path.split('/').nth(1));
    caller.is_some_and(|caller| !caller.starts_with("answer-") && !caller.starts_with("workflow-"))
}

/// What the distro of `place_of` says about itself: its shell's variables, and then its folders.
fn answer_of_the_distro(args: &[String]) -> &'static str {
    assert_eq!(args[..2], ["-d", "Ubuntu"]);
    if args.len() == 6 {
        "__KANGENTIC_ENV_BEGIN__\nPATH=/usr/bin\nHOME=/home/dev\n__KANGENTIC_ENV_END__\n"
    } else {
        "\\\\wsl.localhost\\Ubuntu\\home\\dev\n\\\\wsl.localhost\\Ubuntu\\\nnat\n"
    }
}

pub fn printed(stdout: &str) -> Result<ExecOutput, ExecError> {
    Ok(ExecOutput {
        stdout: stdout.to_owned(),
        stderr: String::new(),
    })
}

/// A program that ended with this code.
pub fn failed(exit_code: i64, stdout: &str, stderr: &str) -> ExecError {
    ExecError::Failed(Box::new(ExecFailure {
        message: "Command failed".to_owned(),
        code: None,
        exit_code: Some(exit_code),
        killed: false,
        signal: None,
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
        cmd: None,
    }))
}

pub fn variables<const COUNT: usize>(entries: [(&str, &str); COUNT]) -> Environment {
    Environment::from_iter(entries.map(|(name, value)| (name.to_owned(), value.to_owned())))
}
