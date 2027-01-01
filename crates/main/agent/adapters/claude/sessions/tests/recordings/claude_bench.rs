//! A Claude adapter on a made-up computer, and a Claude that a test plays. No program is started.

use std::cell::RefCell;
use std::fmt::{Debug, Write as _};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use futures_util::FutureExt as _;
use kangentic_agent_claude::claude::accounts::ClaudeAccounts;
use kangentic_agent_claude::claude::launch::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::launch::claude_json_lock::ClaudeJsonLock;
use kangentic_agent_claude::claude::launch::cli_run::ClaudeCli;
use kangentic_agent_claude::claude::launch::safe_mode::ClaudeCliVersions;
use kangentic_agent_claude_sessions::claude::adapter::{ClaudeAdapter, ClaudeServices};
use kangentic_agent_claude_sessions::claude::model_picker_probe::ProbeTimings;
use kangentic_agent_claude_sessions::claude::trust_manager::WriteWithMode;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{CliTargets, WslShellSpec, WslTags};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::files::Files as _;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, CliStopMode, ExitStatus, Signal, SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPty, OffMainPtyOptions, PtyArguments, PtyError, PtyEvent, PtyHandle,
};
use kangentic_agent_launch::conversation::TranscriptTailCache;
use kangentic_port_fixtures::Case;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::time::Instant;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use crate::bench::Bench;
use crate::computer::Computer;
use crate::fake_disk::FakeDisk;

/// The app's own program, which the hooks run.
pub const HOOK: &str = "/app/agent-hook";
pub const SCAN_FILE: &str = "/data/model-picker-last-scan.json";

/// No test here has a program that starts another in a distro.
struct NoTags;

impl WslTags for NoTags {
    fn list_in_wsl_env(
        &self,
        environment: Environment,
        _: &[String],
        _: Option<&str>,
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

struct PlainFiles(Arc<FakeDisk>);

impl WriteWithMode for PlainFiles {
    fn write_with_mode(&self, path: &str, contents: &[u8], _mode: u32) -> std::io::Result<()> {
        self.0.write(path, contents)
    }
}

/// `urlNamesTaskSessionCaller(url)`, which another crate has.
fn names_task_session(url: &str) -> bool {
    let mut parts = url.split('/').skip(3);
    let caller = (parts.next() == Some("mcp"))
        .then(|| parts.nth(1))
        .flatten();
    caller.is_some_and(|caller| {
        let is_workflow = caller
            .strip_prefix("workflow-")
            .is_some_and(|id| !id.is_empty());
        !caller.is_empty() && !caller.starts_with("answer-") && !is_workflow
    })
}

/// A Claude in a terminal, as the search for models opened it.
pub struct Terminal {
    pub file: String,
    pub args: Vec<String>,
    pub options: OffMainPtyOptions,
    written: Mutex<Vec<(String, Instant)>>,
    kills: AtomicUsize,
    tell: Mutex<Option<UnboundedSender<PtyEvent>>>,
    plays: Plays,
}

/// What a Claude does when it starts (`""`) and with each thing that is typed.
type Plays = Arc<dyn Fn(&str, &Terminal) + Send + Sync>;

impl Terminal {
    fn sender(&self) -> Option<UnboundedSender<PtyEvent>> {
        self.tell.lock().unwrap().clone()
    }

    pub fn shows(&self, screen: &str) {
        if let Some(tell) = self.sender() {
            tell.send(PtyEvent::Data(screen.to_owned())).ok();
        }
    }

    /// Ends what the terminal sends, with no end of the program.
    pub fn hangs_up(&self) {
        self.tell.lock().unwrap().take();
    }

    /// Paints for as long as Claude is not told to close the picker.
    pub fn painter(&self) -> impl Fn(&str) + Send + use<> {
        let tell = self.sender();
        move |screen| {
            if let Some(tell) = &tell {
                tell.send(PtyEvent::Data(screen.to_owned())).ok();
            }
        }
    }

    pub fn exits(&self, exit_code: i64) {
        let signal = None;
        if let Some(tell) = self.sender() {
            tell.send(PtyEvent::Exit { exit_code, signal }).ok();
        }
    }

    pub fn written(&self) -> Vec<String> {
        let written = self.written.lock().unwrap();
        written.iter().map(|(keys, _)| keys.clone()).collect()
    }

    pub fn written_at(&self, keys: &str) -> Instant {
        let written = self.written.lock().unwrap();
        written
            .iter()
            .find(|(written, _)| written == keys)
            .unwrap()
            .1
    }

    pub fn is_killed(&self) -> bool {
        self.kills.load(Ordering::Relaxed) > 0
    }

    /// Lets a graceful end run out its time.
    pub async fn ends_by_kill(&self) {
        while !self.is_killed() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

impl PtyHandle for Terminal {
    fn pid(&self) -> u32 {
        1
    }

    fn write(&self, data: &str) {
        self.written
            .lock()
            .unwrap()
            .push((data.to_owned(), Instant::now()));
        (self.plays)(data, self);
    }

    fn resize(&self, _cols: u16, _rows: u16) {}

    fn kill(&self) {
        self.kills.fetch_add(1, Ordering::Relaxed);
    }
}

/// A Claude that is asked for its models over its pipes.
pub struct Talk {
    pub command: String,
    pub args: Vec<String>,
    pub options: SpawnOptions,
    stdin: Mutex<String>,
    pub has_ended_stdin: AtomicBool,
    stops: AtomicUsize,
    status: Mutex<ExitStatus>,
    tell: UnboundedSender<ChildEvent>,
}

impl Talk {
    pub fn tells(&self, event: ChildEvent) {
        self.tell.send(event).ok();
    }

    pub fn prints(&self, text: impl Into<Vec<u8>>) {
        self.tells(ChildEvent::Stdout(text.into()));
    }

    pub fn exits(&self, code: i64) {
        let status = ExitStatus {
            code: Some(code),
            signal: None,
        };
        *self.status.lock().unwrap() = status.clone();
        self.tells(ChildEvent::Exit(status.clone()));
        self.tells(ChildEvent::Close(status));
    }

    pub fn stdin(&self) -> String {
        self.stdin.lock().unwrap().clone()
    }

    pub fn stops(&self) -> usize {
        self.stops.load(Ordering::Relaxed)
    }
}

impl ChildHandle for Talk {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        self.status.lock().unwrap().clone()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        self.stdin
            .lock()
            .unwrap()
            .push_str(&String::from_utf8_lossy(chunk));
    }

    fn end_stdin(&self) {
        self.has_ended_stdin.store(true, Ordering::Relaxed);
    }

    fn kill(&self, _signal: Signal) -> bool {
        unreachable!("a hosted run is stopped with what it started")
    }

    fn is_hosted(&self) -> bool {
        true
    }

    fn stop_tree(&self, _mode: CliStopMode) {
        self.stops.fetch_add(1, Ordering::Relaxed);
    }
}

type Answers = Arc<dyn Fn(&Arc<Talk>) + Send + Sync>;

/// The Claudes that were started, and what the next one does.
#[derive(Default)]
pub struct Played {
    plays: Mutex<Option<Plays>>,
    answers: Mutex<Option<Answers>>,
    pub terminals: Mutex<Vec<Arc<Terminal>>>,
    pub talks: Mutex<Vec<Arc<Talk>>>,
}

impl Played {
    pub fn in_terminal(&self, plays: impl Fn(&str, &Terminal) + Send + Sync + 'static) {
        *self.plays.lock().unwrap() = Some(Arc::new(plays));
    }

    pub fn over_pipes(&self, answers: impl Fn(&Arc<Talk>) + Send + Sync + 'static) {
        *self.answers.lock().unwrap() = Some(Arc::new(answers));
    }

    pub fn terminal(&self) -> Arc<Terminal> {
        self.terminals.lock().unwrap().last().unwrap().clone()
    }

    pub fn talk(&self) -> Arc<Talk> {
        self.talks.lock().unwrap().last().unwrap().clone()
    }

    pub fn terminal_count(&self) -> usize {
        self.terminals.lock().unwrap().len()
    }

    pub fn talk_count(&self) -> usize {
        self.talks.lock().unwrap().len()
    }

    fn open(
        &self,
        file: &str,
        args: &PtyArguments,
        options: &OffMainPtyOptions,
    ) -> Result<OffMainPty, PtyError> {
        let Some(plays) = self.plays.lock().unwrap().clone() else {
            return Err(PtyError::Failed(
                r"spawn C:\Users\dev\app\claude.exe EACCES".to_owned(),
            ));
        };
        let PtyArguments::List(args) = args else {
            unreachable!("Claude is started with a list")
        };
        let (tell, events) = unbounded_channel();
        let terminal = Arc::new(Terminal {
            file: file.to_owned(),
            args: args.clone(),
            options: options.clone(),
            written: Mutex::default(),
            kills: AtomicUsize::new(0),
            tell: Mutex::new(Some(tell)),
            plays: Arc::clone(&plays),
        });
        self.terminals.lock().unwrap().push(Arc::clone(&terminal));
        plays("", &terminal);
        Ok(OffMainPty {
            handle: terminal,
            events,
        })
    }

    fn start(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let (tell, events) = unbounded_channel();
        let talk = Arc::new(Talk {
            command: command.to_owned(),
            args: args.to_vec(),
            options: options.clone(),
            stdin: Mutex::default(),
            has_ended_stdin: AtomicBool::new(false),
            stops: AtomicUsize::new(0),
            status: Mutex::default(),
            tell,
        });
        self.talks.lock().unwrap().push(Arc::clone(&talk));
        match self.answers.lock().unwrap().clone() {
            Some(answers) => answers(&talk),
            None => talk.exits(1),
        }
        Child {
            handle: talk,
            events,
        }
    }
}

/// Counts what answers the bridges of runs, and what of it was stopped.
#[derive(Default)]
pub struct Relays {
    pub started: Mutex<Vec<(String, String)>>,
    pub stopped: AtomicUsize,
}

struct Relay(Arc<Relays>);

impl Drop for Relay {
    fn drop(&mut self) {
        self.0.stopped.fetch_add(1, Ordering::Relaxed);
    }
}

pub struct ClaudeBench {
    pub bench: Bench,
    pub computer: Computer,
    pub played: Arc<Played>,
    pub relays: Arc<Relays>,
    pub services: ClaudeServices,
}

impl ClaudeBench {
    pub fn new(platform: Platform, environment: Environment) -> Self {
        let bench = Bench::new(platform, environment.clone());
        let computer = Computer::over(Arc::clone(&bench.disk), platform, environment);
        let machine = computer.machine.clone();
        let detection = &bench.services.detection;
        let off_main = Arc::clone(&detection.off_main);
        let targets = Arc::clone(&detection.targets);
        // The runs start from the variables of the test, not from those of this process.
        let distros = Arc::clone(&detection.distros);
        let starts = CliTargets::new(Arc::clone(&off_main), distros, Arc::new(NoTags), platform);
        let starts = Arc::new(starts.with_environment(machine.environment.clone()));
        let runs = CliRuns::new(Arc::clone(&off_main), starts, bench.disk.clone(), platform);
        let cli = ClaudeCli::new(off_main, targets, platform, machine.environment.clone());
        let (cli, versions) = (Arc::new(cli), Arc::new(ClaudeCliVersions::default()));
        let lock = ClaudeJsonLock::new(machine.clone());
        let (reads, renames) = (Arc::clone(&bench.disk), Arc::clone(&bench.disk));
        let accounts = ClaudeAccounts::new(
            machine.clone(),
            Arc::clone(&cli),
            Arc::clone(&versions),
            lock.clone(),
            Arc::new(move |path: &str| reads.read_text(path)),
            Arc::new(move |from: &str, to: &str| renames.rename(from, to)),
        );
        let (played, relays) = (Arc::new(Played::default()), Arc::new(Relays::default()));
        let (opens, relayed) = (Arc::clone(&played), Arc::clone(&relays));
        let is_windows = platform.is_windows();
        let services = ClaudeServices {
            detection: Arc::clone(detection),
            runs: Arc::new(runs),
            cli,
            versions,
            lock,
            accounts: Arc::new(accounts),
            browser_servers: Arc::new(ClaudeBrowserServers::new(machine.clone())),
            locator: computer.locator.clone(),
            tails: Arc::new(TranscriptTailCache::default()),
            private_files: Arc::new(PlainFiles(Arc::clone(&bench.disk))),
            hook: AgentHook::new(HOOK, platform),
            config_path: if is_windows {
                r"C:\data\config.json"
            } else {
                "/data/config.json"
            }
            .to_owned(),
            last_scan_path: Some(SCAN_FILE.to_owned()),
            names_task_session,
            start_run_relay: Arc::new(move |directory, events_path| {
                let run = (directory.to_owned(), events_path.to_owned());
                relayed.started.lock().unwrap().push(run);
                Box::new(Relay(Arc::clone(&relayed)))
            }),
            open_pty_here: Arc::new(move |file, args, options| {
                let opened = opens.open(file, args, options);
                async move { opened }.boxed()
            }),
            probe_timings: ProbeTimings::default(),
            machine,
        };
        Self {
            bench,
            computer,
            played,
            relays,
            services,
        }
    }

    pub fn linux() -> Self {
        let bench = Self::new(Platform::Linux, Environment::default());
        for folder in ["/data", "/home/dev", "/tmp"] {
            bench.bench.disk.put_folder(folder);
        }
        bench
    }

    /// The computer of a recording.
    pub fn of(case: &Case, platform: Platform, environment: Environment) -> Self {
        let bench = Self::new(platform, environment);
        for (path, text) in case.files() {
            bench.bench.disk.put(path, text);
        }
        bench
    }

    /// Programs with pipes are played by the test from now on. Without it they print what the test put down.
    pub fn plays_pipes(&self) {
        let played = Arc::clone(&self.played);
        let spawner = move |command: &str, args: &[String], options: &SpawnOptions| {
            played.start(command, args, options)
        };
        let off_main = &self.services.detection.off_main;
        off_main.set_cli_spawner(Some(Arc::new(spawner)));
    }

    pub fn adapter(&self) -> Arc<ClaudeAdapter> {
        Arc::new(ClaudeAdapter::new(self.services.clone()))
    }
}

thread_local! {
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Keeps the message of each line this crate logs, for the test on whose thread it was logged.
struct Listener;

/// Starts the one listener of all tests, before anything can be logged. A listener for each test does not work: when a
/// line is first logged on another thread just then, `tracing` notes that nobody listens to it.
pub fn listen() {
    static LISTENS: Once = Once::new();
    LISTENS.call_once(|| tracing::subscriber::set_global_default(Listener).unwrap());
}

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
            .starts_with("kangentic_agent_claude_sessions")
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = String::new();
        event.record(&mut Message(&mut line));
        LINES.with_borrow_mut(|lines| lines.push(line));
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// Every line this test logged since the last call.
pub fn logged() -> Vec<String> {
    LINES.take()
}
