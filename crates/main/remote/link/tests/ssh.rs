//! What runs `ssh`, against the originals run through the same scripts (`fixtures/ssh-script.ts`). No program is
//! started: the script plays its part.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use indexmap::IndexMap;
use kangentic_port_fixtures::load;
use kangentic_remote_link::connection::StreamEvent;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::host_installer::{
    HostArch, HostAsset, InstallHostError, PrepareAsset, install_host,
};
use kangentic_remote_link::link::port_forward::{
    ForwardNotice, PortForwarder, PortForwarderOptions, forward_arguments, is_local_port_bound,
};
use kangentic_remote_link::link::ssh_connection::open_ssh_stream;
use kangentic_remote_link::link::ssh_run::{
    CollectRunLimits, RunStop, SshInput, SshRunOptions, SshRunResult, SshRunner, SshTarget,
    collect_run, create_ssh_runner, posix_shell_command,
};
use kangentic_remote_link::process::{
    ProgramEnv, ProgramEvent, ProgramExit, ProgramInput, ProgramStart, ProgramStarter, ProgramStop,
    RunningProgram, StopMode,
};
use kangentic_remote_link::protocol::messages::PortForwardState;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep};

use crate::support;

use support::programs::{FakePrograms, Played, settle};

/// What a program does. Its bytes are hex, so half a character can be printed.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum ProgramStep {
    Prints {
        hex: String,
    },
    Complains {
        hex: String,
    },
    OutputEnds,
    Closes {
        code: Option<i64>,
        signal: Option<String>,
    },
    Fails {
        message: String,
    },
    Advance {
        ms: u64,
    },
}

impl ProgramStep {
    fn event(&self) -> Option<ProgramEvent> {
        Some(match self {
            Self::Prints { hex } => ProgramEvent::Output(bytes_of(hex)),
            Self::Complains { hex } => ProgramEvent::ErrorOutput(bytes_of(hex)),
            Self::OutputEnds => ProgramEvent::OutputEnded,
            Self::Closes {
                code: Some(code), ..
            } => ProgramEvent::Closed(ProgramExit::Code(*code)),
            Self::Closes { signal, .. } => {
                ProgramEvent::Closed(ProgramExit::Signal(signal.clone().unwrap_or_default()))
            }
            Self::Fails { message } => ProgramEvent::Failed(RemoteError::new(message)),
            Self::Advance { .. } => return None,
        })
    }

    /// How long the script goes on after it.
    fn takes(&self) -> u64 {
        match self {
            Self::Advance { ms } => *ms,
            _ => 1,
        }
    }
}

fn bytes_of(hex: &str) -> Bytes {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn env() -> ProgramEnv {
    Arc::new(|| IndexMap::from([("PATH".to_owned(), "/usr/bin".to_owned())]))
}

fn target(args: Vec<String>) -> SshTarget {
    SshTarget {
        ssh_path: "/usr/bin/ssh".to_owned(),
        args,
    }
}

async fn pass(ms: u64) {
    settle().await;
    sleep(Duration::from_millis(ms)).await;
    settle().await;
}

fn elapsed(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap()
}

#[test]
fn wraps_a_script_and_names_a_port_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "posix-shell-command") {
        case.assert_result(&posix_shell_command(&case.argument::<String>(0)));
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "forward-arguments") {
        case.assert_returns(&forward_arguments(
            &case.argument::<Vec<_>>(0),
            case.argument(1),
        ));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunOptions {
    stdin: Option<RunInput>,
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
enum RunInput {
    Text(String),
    File { file_path: PathBuf },
}

impl From<RunOptions> for SshRunOptions {
    fn from(options: RunOptions) -> Self {
        Self {
            stdin: match options.stdin {
                None => SshInput::Nothing,
                Some(RunInput::Text(text)) => SshInput::Text(text),
                Some(RunInput::File { file_path }) => SshInput::File(file_path),
            },
            timeout: options.timeout_ms.map(Duration::from_millis),
        }
    }
}

fn describe_start(start: &ProgramStart) -> Value {
    let file = match &start.input {
        ProgramInput::File(path) => Some(path.to_str().unwrap()),
        _ => None,
    };
    json!({ "program": start.program, "args": start.args, "leadsGroup": start.leads_group, "file": file })
}

#[tokio::test(start_paused = true)]
async fn runs_a_command_as_the_original_does() {
    #[derive(Deserialize)]
    struct Config {
        args: Vec<String>,
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "ssh-run-script") {
        let programs = FakePrograms::default();
        let runner = create_ssh_runner(
            target(case.argument::<Config>(0).args),
            env(),
            Arc::new(programs.clone()),
        );
        let options: Option<RunOptions> = case.argument(2);
        let began = Instant::now();
        let answer = Arc::new(Mutex::new(Value::Null));
        let run = runner(
            case.argument(1),
            options.map(SshRunOptions::from).unwrap_or_default(),
        );
        tokio::spawn({
            let answer = Arc::clone(&answer);
            async move {
                let facts = match run.await {
                    Ok(SshRunResult {
                        code,
                        stdout,
                        stderr,
                    }) => {
                        json!({ "at": elapsed(began), "result": { "code": code, "stdout": stdout, "stderr": stderr } })
                    }
                    Err(error) => json!({ "at": elapsed(began), "error": error.message }),
                };
                *answer.lock().unwrap() = facts;
            }
        });
        settle().await;
        let mut program = programs.started().unwrap();
        assert_eq!(program.start.env, env()());
        let mut seen = vec![describe_start(&program.start)];
        if program.start.input == ProgramInput::Written {
            let (text, ended) = program.read();
            assert!(ended);
            let options: Option<RunOptions> = case.argument(2);
            let is_given = options.is_some_and(|options| options.stdin.is_some());
            seen.push(json!({ "input": is_given.then_some(text) }));
        }
        for step in case.argument::<Vec<ProgramStep>>(3) {
            if let Some(event) = step.event() {
                program.does(event).await;
            }
            pass(step.takes()).await;
        }
        for (mode, when) in program.timed_stops() {
            assert_eq!(mode, StopMode::TreeNow);
            let at = u64::try_from((when - began).as_millis()).unwrap();
            seen.push(json!({ "at": at, "stop": "treeNow" }));
        }
        case.assert_returns(&json!({ "seen": seen, "answer": *answer.lock().unwrap() }));
    }
}

/// `ssh-setup.ts` caps what a command may print.
#[tokio::test(start_paused = true)]
async fn ends_a_program_that_prints_over_its_cap() {
    let (played, run) = collected(CollectRunLimits {
        timeout: Some(Duration::from_millis(50)),
        max_output_bytes: Some(4),
    })
    .await;
    played.prints("1234").await;
    played.complains("abcd").await;
    assert_eq!(played.stops(), []);
    played.prints("5").await;
    played.complains("e").await;
    assert_eq!(played.stops(), [StopMode::TreeNow]);
    pass(60).await;
    played
        .does(ProgramEvent::Closed(ProgramExit::Signal(
            "SIGKILL".to_owned(),
        )))
        .await;
    let run = run.await.unwrap().unwrap();
    assert_eq!((run.stdout.as_str(), run.stderr.as_str()), ("1234", "abcd"));
    assert_eq!((run.code, run.stopped), (None, Some(RunStop::OutputCap)));
}

type Collecting = tokio::task::JoinHandle<
    Result<kangentic_remote_link::link::ssh_run::CollectedRun, RemoteError>,
>;

async fn collected(limits: CollectRunLimits) -> (Played, Collecting) {
    let programs = FakePrograms::default();
    let start = ProgramStart {
        program: "ssh".to_owned(),
        args: Vec::new(),
        folder: None,
        env: IndexMap::new(),
        input: ProgramInput::Closed,
        reads_output: true,
        leads_group: false,
    };
    let run = tokio::spawn(collect_run(programs.start(start).unwrap(), limits));
    settle().await;
    (programs.started().unwrap(), run)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StreamStep {
    Ours(OurStep),
    Program(ProgramStep),
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum OurStep {
    Write { text: String },
    End,
    Destroy,
}

/// The signal Linux gets where a stop is meant to be at once.
fn signal_of(mode: StopMode) -> &'static str {
    match mode {
        StopMode::TreeNow => "SIGKILL",
        StopMode::Tree => "SIGTERM",
    }
}

#[tokio::test(start_paused = true)]
async fn streams_through_ssh_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "ssh-stream-script") {
        let programs = FakePrograms::default();
        let mut connection = open_ssh_stream(
            &programs,
            &target(case.argument::<Vec<_>>(0)),
            "the relay",
            &env(),
        );
        let mut program = programs.started().unwrap();
        let mut given: Vec<Value> = Vec::new();
        for step in case.argument::<Vec<StreamStep>>(1) {
            match step {
                StreamStep::Program(step) => {
                    if let Some(event) = step.event() {
                        program.does(event).await;
                    }
                    pass(step.takes()).await;
                }
                StreamStep::Ours(step) => {
                    match step {
                        OurStep::Write { text } => connection.output.write(Bytes::from(text)),
                        OurStep::End => connection.output.end(Duration::from_secs(60)),
                        OurStep::Destroy => connection.output.destroy(),
                    }
                    pass(1).await;
                }
            }
            let (text, ended) = program.read();
            given.extend((!text.is_empty()).then(|| text.into()));
            given.extend(ended.then_some(Value::Null));
        }
        let mut came = Vec::new();
        while let Ok(event) = connection.input.try_recv() {
            came.push(match event {
                StreamEvent::Data(bytes) => json!({ "data": hex_of(&bytes) }),
                StreamEvent::Ended => "ended".into(),
                StreamEvent::Failed(message) => json!({ "failed": message }),
                StreamEvent::Closed => "closed".into(),
            });
        }
        let stops: Vec<_> = program.stops().into_iter().map(signal_of).collect();
        case.assert_returns(&json!({
            "started": { "program": program.start.program, "args": program.start.args },
            "came": came,
            "given": given,
            "stops": stops,
        }));
    }
}

#[tokio::test(start_paused = true)]
async fn an_ssh_that_cannot_start_is_a_stream_that_fails() {
    let programs = FakePrograms::default();
    programs.refuse(RemoteError::new("spawn /usr/bin/ssh ENOENT"));
    let mut connection = open_ssh_stream(&programs, &target(Vec::new()), "the relay", &env());
    connection.output.write(Bytes::from_static(b"lost"));
    assert_eq!(connection.output.queued_bytes(), 0);
    let failed = StreamEvent::Failed("spawn /usr/bin/ssh ENOENT".to_owned());
    assert_eq!(connection.input.recv().await, Some(failed));
    assert_eq!(connection.input.recv().await, Some(StreamEvent::Closed));
    connection.output.destroy();
}

/// A refused peer reads the reason before it is cut off, and nobody holds the stream by then.
#[tokio::test(start_paused = true)]
async fn an_ended_stream_is_cut_after_a_while() {
    let programs = FakePrograms::default();
    let mut connection = open_ssh_stream(&programs, &target(Vec::new()), "the relay", &env());
    let mut program = programs.started().unwrap();
    connection.output.write(Bytes::from_static(b"why"));
    assert_eq!(connection.output.queued_bytes(), 3);
    connection.output.end(Duration::from_millis(500));
    drop(connection);
    assert_eq!(program.read(), ("why".to_owned(), true));
    pass(400).await;
    assert_eq!(program.stops(), []);
    pass(200).await;
    assert_eq!(program.stops(), [StopMode::TreeNow]);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssetInput {
    version: String,
    sha256: String,
    arch: String,
    file_path: PathBuf,
    prepare: Option<String>,
}

#[derive(Default, Deserialize)]
struct Answers {
    probe: Option<Value>,
    present: Option<Value>,
    upload: Option<Value>,
}

type Runs = Arc<Mutex<Vec<Value>>>;

fn asset(input: AssetInput, runs: &Runs) -> HostAsset {
    let arch = input.arch;
    let prepare = input.prepare.map(|failure| -> PrepareAsset {
        let (runs, arch) = (Arc::clone(runs), arch.clone());
        Arc::new(move || {
            runs.lock().unwrap().push(json!({ "prepared": arch }));
            let answer = if failure.is_empty() {
                Ok(())
            } else {
                Err(RemoteError::new(&failure))
            };
            Box::pin(async move { answer })
        })
    });
    HostAsset {
        version: input.version,
        sha256: input.sha256,
        arch: if arch == "x64" {
            HostArch::X64
        } else {
            HostArch::Arm64
        },
        file_path: input.file_path,
        prepare,
    }
}

/// A host that answers with what the script says, and with a plain Linux where it says nothing.
fn host_that_answers(answers: Answers, runs: &Runs) -> SshRunner {
    let runs = Arc::clone(runs);
    Arc::new(move |command, options| {
        let (answer, stdout) = if command.contains("uname -s") {
            (&answers.probe, "Linux\nx86_64\n/home/dev\nglibc 2.39\n")
        } else if command.contains(r#"cat > "$upload""#) {
            (&answers.upload, "")
        } else {
            (&answers.present, "")
        };
        let file = match options.stdin {
            SshInput::File(path) => Some(path),
            _ => None,
        };
        let timeout = options.timeout.map(|timeout| timeout.as_millis());
        let run = json!({ "command": command, "file": file, "timeoutMs": timeout.map(|ms| u64::try_from(ms).unwrap()) });
        runs.lock().unwrap().push(run);
        let answer = answer.clone().unwrap_or_default();
        let text = |key: &str, usual: &str| answer[key].as_str().unwrap_or(usual).to_owned();
        let result = SshRunResult {
            code: answer.get("code").map_or(Some(0), Value::as_i64),
            stdout: text("stdout", stdout),
            stderr: text("stderr", ""),
        };
        Box::pin(async move { Ok(result) })
    })
}

#[tokio::test]
async fn installs_the_helper_as_the_original_does() {
    let all = load(env!("CARGO_MANIFEST_DIR"), "install-host");
    let newer = load(env!("CARGO_MANIFEST_DIR"), "newer/install-host-arch");
    let cases = all.into_iter().map(|case| (case, false));
    for (case, has_arch) in cases.chain(newer.into_iter().map(|case| (case, true))) {
        let runs = Runs::default();
        let assets: Vec<_> = case
            .argument::<Vec<AssetInput>>(0)
            .into_iter()
            .map(|input| asset(input, &runs))
            .collect();
        let host = host_that_answers(case.argument(2), &runs);
        let outcome = install_host(&host, &assets).await;
        let runs = runs.lock().unwrap().clone();
        case.assert_returns(&match outcome {
            Ok(installed) => json!({ "runs": runs, "installed": {
                "directory": installed.directory,
                "relayCommand": installed.relay_command,
                "installed": installed.installed,
            } }),
            Err(InstallHostError::Refused(error)) => {
                let mut refused = json!({
                    "code": error.code.as_str(),
                    "message": error.message,
                    "step": error.step.as_str(),
                    "exitCode": error.exit_code,
                });
                if has_arch {
                    refused["hostArch"] = json!(error.host_arch.map(|arch| match arch {
                        HostArch::X64 => "x64",
                        HostArch::Arm64 => "arm64",
                    }));
                }
                json!({ "runs": runs, "refused": refused })
            }
            Err(InstallHostError::Other(error)) => json!({ "runs": runs, "error": error.message }),
        });
    }
}

#[derive(Deserialize)]
struct HostStep {
    #[serde(default = "first_host")]
    host: String,
    #[serde(flatten)]
    step: ForwardStep,
}

fn first_host() -> String {
    "the-first-host".to_owned()
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum ForwardStep {
    AddHost { destination: Option<String> },
    RemoveHost,
    Dispose,
    List,
    Link { state: String },
    Ports { ports: Vec<u16> },
    Listens { ports: Vec<u16> },
    Refuses { errors: Vec<Refusal> },
    HoldRequests { held: bool },
    HoldProbes { held: bool },
    Bind { port: u16 },
    Free { port: u16 },
    RefuseStart { message: String },
    Program { index: usize, does: ProgramStep },
    Advance { ms: u64 },
}

#[derive(Deserialize)]
struct Refusal {
    message: String,
    name: Option<String>,
    code: Option<String>,
}

/// This computer and the hosts, as far as a forward sees them.
struct Computer {
    began: Instant,
    opens_after: Option<Duration>,
    seen: Mutex<Vec<Value>>,
    listening: Mutex<Vec<u16>>,
    refusals: Mutex<VecDeque<Refusal>>,
    refused_starts: Mutex<VecDeque<String>>,
    bound: Mutex<HashSet<u16>>,
    children: Mutex<Vec<ForwardingSsh>>,
    requests_held: watch::Sender<bool>,
    probes_held: watch::Sender<bool>,
}

#[derive(Clone)]
struct ForwardingSsh {
    events: mpsc::Sender<ProgramEvent>,
    is_over: Arc<Mutex<bool>>,
}

impl Computer {
    fn see(&self, mut facts: Value) {
        let mut entry = json!({ "at": elapsed(self.began) });
        entry
            .as_object_mut()
            .unwrap()
            .append(facts.as_object_mut().unwrap());
        self.seen.lock().unwrap().push(entry);
    }

    fn answer(&self) -> Result<Vec<u16>, RemoteError> {
        match self.refusals.lock().unwrap().pop_front() {
            None => Ok(self.listening.lock().unwrap().clone()),
            Some(refusal) => Err(RemoteError {
                code: refusal.code,
                ..RemoteError::named(refusal.name.as_deref().unwrap_or("Error"), refusal.message)
            }),
        }
    }
}

async fn let_through(gate: &watch::Sender<bool>) {
    gate.subscribe().wait_for(|held| !held).await.unwrap();
}

struct Ssh(Arc<Computer>);

struct EndsSsh {
    computer: Arc<Computer>,
    index: usize,
}

impl ProgramStop for EndsSsh {
    fn stop(&self, mode: StopMode) {
        let ssh = self.computer.children.lock().unwrap()[self.index].clone();
        *ssh.is_over.lock().unwrap() = true;
        self.computer
            .see(json!({ "stopped": self.index, "immediately": mode == StopMode::TreeNow }));
    }
}

impl ProgramStarter for Ssh {
    fn start(&self, start: ProgramStart) -> Result<RunningProgram, RemoteError> {
        let computer = &self.0;
        if let Some(message) = computer.refused_starts.lock().unwrap().pop_front() {
            return Err(RemoteError::new(message));
        }
        assert_eq!(
            (&start.input, start.reads_output),
            (&ProgramInput::Closed, false)
        );
        computer.see(json!({ "program": start.program, "args": start.args }));
        let (events, receiver) = mpsc::channel(8);
        let is_over = Arc::new(Mutex::new(false));
        let index = {
            let mut children = computer.children.lock().unwrap();
            children.push(ForwardingSsh {
                events,
                is_over: Arc::clone(&is_over),
            });
            children.len() - 1
        };
        if let Some(after) = computer.opens_after {
            let forward = start.args.iter().find(|arg| arg.starts_with("127.0.0.1:"));
            let port = forward.unwrap().split(':').nth(1).unwrap().parse().unwrap();
            let computer = Arc::clone(computer);
            tokio::spawn(async move {
                sleep(after).await;
                if !*is_over.lock().unwrap() {
                    computer.bound.lock().unwrap().insert(port);
                }
            });
        }
        Ok(RunningProgram {
            events: receiver,
            input: None,
            stop: Arc::new(EndsSsh {
                computer: Arc::clone(computer),
                index,
            }),
        })
    }
}

fn forwarder_of(computer: &Arc<Computer>) -> PortForwarder {
    let request_listening = {
        let computer = Arc::clone(computer);
        Arc::new(move |host_id: String| -> kangentic_remote_link::Later<_> {
            let computer = Arc::clone(&computer);
            Box::pin(async move {
                computer.see(json!({ "asked": host_id }));
                let_through(&computer.requests_held).await;
                computer.answer()
            })
        })
    };
    let listener = {
        let computer = Arc::clone(computer);
        Arc::new(move |notice| {
            computer.see(match notice {
                ForwardNotice::Log(line) => json!({ "log": line }),
                ForwardNotice::Handled { code, error } => {
                    json!({ "code": code, "error": error.message })
                }
            });
        })
    };
    let programs = Arc::new(Ssh(Arc::clone(computer)));
    let mut options = PortForwarderOptions::new(request_listening, programs, env(), listener);
    let computer = Arc::clone(computer);
    options.is_local_port_bound = Arc::new(move |port| {
        let computer = Arc::clone(&computer);
        Box::pin(async move {
            let_through(&computer.probes_held).await;
            computer.bound.lock().unwrap().contains(&port)
        })
    });
    PortForwarder::new(options)
}

fn list_of(forwarder: &PortForwarder, host: &str) -> Vec<Value> {
    let entries = forwarder.list(host).into_iter().map(|status| {
        let state = match status.state {
            PortForwardState::Waiting => "waiting",
            PortForwardState::Forwarding => "forwarding",
            PortForwardState::Blocked => "blocked",
        };
        match status.detail {
            Some(detail) => json!({ "port": status.port, "state": state, "detail": detail }),
            None => json!({ "port": status.port, "state": state }),
        }
    });
    entries.collect()
}

#[tokio::test(start_paused = true)]
async fn forwards_ports_as_the_original_does() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Setting {
        opens_after_ms: Option<u64>,
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "forward-script") {
        let setting: Setting = case.argument(0);
        let computer = Arc::new(Computer {
            began: Instant::now(),
            opens_after: setting.opens_after_ms.map(Duration::from_millis),
            seen: Mutex::default(),
            listening: Mutex::default(),
            refusals: Mutex::default(),
            refused_starts: Mutex::default(),
            bound: Mutex::default(),
            children: Mutex::default(),
            requests_held: watch::Sender::new(false),
            probes_held: watch::Sender::new(false),
        });
        let forwarder = forwarder_of(&computer);
        let mut lists = Vec::new();
        for HostStep { host, step } in case.argument::<Vec<HostStep>>(1) {
            let mut takes = 1;
            match step {
                ForwardStep::AddHost { destination } => {
                    let destination = destination.unwrap_or_else(|| "dev@build-box".to_owned());
                    let args = ["-o", "BatchMode=yes", "-i", "/keys/host", &destination]
                        .map(str::to_owned);
                    forwarder.add_host(&host, target(args.to_vec()));
                }
                ForwardStep::RemoveHost => forwarder.remove_host(&host),
                ForwardStep::Dispose => forwarder.dispose(),
                ForwardStep::List => {
                    let list = list_of(&forwarder, &host);
                    lists.push(json!({ "at": elapsed(computer.began), "list": list }));
                }
                ForwardStep::Link { state } => forwarder.set_link_up(&host, state == "connected"),
                ForwardStep::Ports { ports } => forwarder.set_ports(&host, &ports),
                ForwardStep::Listens { ports } => *computer.listening.lock().unwrap() = ports,
                ForwardStep::Refuses { errors } => computer.refusals.lock().unwrap().extend(errors),
                ForwardStep::HoldRequests { held } => {
                    computer.requests_held.send_replace(held);
                }
                ForwardStep::HoldProbes { held } => {
                    computer.probes_held.send_replace(held);
                }
                ForwardStep::Bind { port } => {
                    computer.bound.lock().unwrap().insert(port);
                }
                ForwardStep::Free { port } => {
                    computer.bound.lock().unwrap().remove(&port);
                }
                ForwardStep::RefuseStart { message } => {
                    computer.refused_starts.lock().unwrap().push_back(message);
                }
                ForwardStep::Program { index, does } => {
                    let ssh = computer.children.lock().unwrap()[index].clone();
                    if matches!(does, ProgramStep::Closes { .. } | ProgramStep::Fails { .. }) {
                        *ssh.is_over.lock().unwrap() = true;
                    }
                    // Nobody listens any more once the first end was told.
                    let _ = ssh.events.send(does.event().unwrap()).await;
                }
                ForwardStep::Advance { ms } => takes = ms,
            }
            pass(takes).await;
        }
        let seen = computer.seen.lock().unwrap().clone();
        case.assert_returns(&json!({ "seen": seen, "lists": lists }));
    }
}

#[tokio::test]
async fn sees_whether_a_port_of_this_computer_is_taken() {
    let holder = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = holder.local_addr().unwrap().port();
    assert!(is_local_port_bound(port).await);
    drop(holder);
    assert!(!is_local_port_bound(port).await);
}

/// What a forwarder of host `h` did: how often the host was asked for its ports, and what was written down.
#[derive(Default)]
struct Forwarding {
    asked: Mutex<u32>,
    log: Mutex<Vec<String>>,
    /// The host holds its answer while this is true.
    holds_answer: watch::Sender<bool>,
}

/// A forwarder of a computer whose ports are all free, for a host that listens on port 3000.
fn forwarder_to(programs: Arc<dyn ProgramStarter>) -> (Arc<PortForwarder>, Arc<Forwarding>) {
    let seen = Arc::new(Forwarding::default());
    let request_listening = {
        let seen = Arc::clone(&seen);
        Arc::new(move |_: String| -> kangentic_remote_link::Later<_> {
            let seen = Arc::clone(&seen);
            Box::pin(async move {
                *seen.asked.lock().unwrap() += 1;
                let_through(&seen.holds_answer).await;
                Ok(vec![3000])
            })
        })
    };
    let listener = {
        let seen = Arc::clone(&seen);
        Arc::new(move |notice| {
            if let ForwardNotice::Log(line) = notice {
                seen.log.lock().unwrap().push(line);
            }
        })
    };
    let mut options = PortForwarderOptions::new(request_listening, programs, env(), listener);
    options.is_local_port_bound = Arc::new(|_| Box::pin(async { false }));
    (Arc::new(PortForwarder::new(options)), seen)
}

fn wants_3000(forwarder: &PortForwarder) {
    forwarder.add_host("h", target(vec!["dev@example.com".to_owned()]));
    forwarder.set_ports("h", &[3000]);
    forwarder.set_link_up("h", true);
}

/// The port is given up while `ssh` starts, and the start then fails or not.
struct GivenUp {
    forwarder: std::sync::OnceLock<std::sync::Weak<PortForwarder>>,
    programs: FakePrograms,
}

impl ProgramStarter for GivenUp {
    fn start(&self, start: ProgramStart) -> Result<RunningProgram, RemoteError> {
        let forwarder = self.forwarder.get().and_then(std::sync::Weak::upgrade);
        forwarder.unwrap().set_ports("h", &[]);
        self.programs.start(start)
    }
}

#[tokio::test(start_paused = true)]
async fn an_ssh_for_a_port_that_was_given_up_while_it_started_is_ended() {
    let programs = FakePrograms::default();
    let starter = Arc::new(GivenUp {
        forwarder: std::sync::OnceLock::new(),
        programs: programs.clone(),
    });
    let (forwarder, seen) = forwarder_to(starter.clone());
    starter.forwarder.set(Arc::downgrade(&forwarder)).unwrap();
    wants_3000(&forwarder);
    pass(10).await;
    let ssh = programs.started().unwrap();
    assert_eq!(ssh.stops(), [StopMode::Tree]);
    assert_eq!(forwarder.list("h").len(), 0);

    programs.refuse(RemoteError::new("spawn /usr/bin/ssh ENOENT"));
    forwarder.set_ports("h", &[3000]);
    pass(10).await;
    assert_eq!(forwarder.list("h").len(), 0);
    assert_eq!(*seen.log.lock().unwrap(), Vec::<String>::new());
}

/// A forward must not look open once nothing carries it.
#[tokio::test(start_paused = true)]
async fn an_ssh_that_is_gone_without_a_word_is_a_failed_forward() {
    let programs = FakePrograms::default();
    let (forwarder, seen) = forwarder_to(Arc::new(programs.clone()));
    wants_3000(&forwarder);
    pass(10).await;
    let ssh = programs.started().unwrap();
    ssh.prints("a banner").await;
    ssh.does(ProgramEvent::OutputEnded).await;
    drop(ssh);
    pass(10).await;
    let list = forwarder.list("h");
    assert_eq!(list[0].state, PortForwardState::Blocked);
    assert_eq!(list[0].detail.as_deref(), Some("ssh is gone"));
    assert_eq!(
        *seen.log.lock().unwrap(),
        ["forward of port 3000 failed: ssh is gone"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_host_that_is_removed_or_out_of_reach_is_not_asked_for_its_ports() {
    let programs = FakePrograms::default();
    let (forwarder, seen) = forwarder_to(Arc::new(programs.clone()));
    wants_3000(&forwarder);
    forwarder.remove_host("h");
    pass(10).await;
    assert_eq!(*seen.asked.lock().unwrap(), 0);

    wants_3000(&forwarder);
    forwarder.set_link_up("h", false);
    pass(10).await;
    assert_eq!(*seen.asked.lock().unwrap(), 0);
    // It is asked again once it is back.
    forwarder.set_link_up("h", true);
    pass(10).await;
    assert_eq!(*seen.asked.lock().unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_answer_of_a_host_that_was_removed_meanwhile_starts_nothing() {
    let programs = FakePrograms::default();
    let (forwarder, seen) = forwarder_to(Arc::new(programs.clone()));
    seen.holds_answer.send_replace(true);
    wants_3000(&forwarder);
    pass(10).await;
    forwarder.remove_host("h");
    seen.holds_answer.send_replace(false);
    pass(5000).await;
    assert!(programs.started().is_none());
    assert_eq!(*seen.asked.lock().unwrap(), 1);
}

/// `ssh` can exit before all it printed was read, and the rest is the host's answer all the same.
#[tokio::test(start_paused = true)]
async fn what_ssh_prints_after_it_exited_still_arrives() {
    let programs = FakePrograms::default();
    let mut connection = open_ssh_stream(&programs, &target(Vec::new()), "the relay", &env());
    let ssh = programs.started().unwrap();
    ssh.does(ProgramEvent::Exited(ProgramExit::Code(0))).await;
    ssh.does(ProgramEvent::ErrorOutputEnded).await;
    ssh.prints("late").await;
    let late = StreamEvent::Data(Bytes::from_static(b"late"));
    assert_eq!(connection.input.recv().await, Some(late));
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_end_is_never_told_is_an_error() {
    let (played, run) = collected(CollectRunLimits::default()).await;
    played.prints("half").await;
    drop(played);
    let error = run.await.unwrap().unwrap_err();
    assert_eq!(error.message, "the program's end was never told");
}
