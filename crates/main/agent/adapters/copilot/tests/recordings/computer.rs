//! The computer of `record/computer.ts`: its home folder, its variables, its programs and its other places.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_adapters_shared::copilot_kimi_cursor::{
    AgentServices, Limits, Machine, StartRunRelay,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTargets, SshCliPlace, SshRoot, WslCliPlace, WslShellSpec, WslTags,
    to_stored_cli_target,
};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::host_files::*;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::wsl_distro::{NetworkingMode, WslDistroFacts, WslDistros};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::process::{Child, ChildEvent, ChildHandle, ExitStatus, Signal};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOutput};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::StoredCliTarget;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::outside::{Runs, failed, printed, programs};

pub const LINUX: Platform = Platform::Linux;
pub const WINDOWS: Platform = Platform::Windows;

/// `HOOK_DETAIL_CAP`, `SESSION_ID_CAPTURE_CEILING_MS` and `MAX_PARSE_SOURCE_BYTES`.
pub const LIMITS: Limits = Limits {
    hook_detail_cap: 2_000,
    session_id_capture_ceiling_ms: 5 * 60 * 1_000,
    parse_window_bytes: 16 * 1024 * 1024,
};

/// Where the app's hook program is.
pub const HOOK_PROGRAM: &str = "C:/app/agent-hook.exe";

/// A clock a test sets.
pub struct SetClock(AtomicI64);

impl SetClock {
    pub fn at(now_ms: i64) -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(now_ms)))
    }
}

impl Clock for SetClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A clock that goes with tokio's paused time.
pub struct TokioClock {
    started: Instant,
    started_at_ms: i64,
}

impl TokioClock {
    pub fn from(started_at_ms: i64) -> Arc<Self> {
        let started = Instant::now();
        Arc::new(Self {
            started,
            started_at_ms,
        })
    }
}

impl Clock for TokioClock {
    fn now_ms(&self) -> i64 {
        self.started_at_ms + i64::try_from(self.started.elapsed().as_millis()).unwrap()
    }
}

struct NoTags;

impl WslTags for NoTags {
    fn list_in_wsl_env(
        &self,
        environment: Environment,
        _names: &[String],
        _inherited: Option<&str>,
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

/// What `wsl.exe` tells of the distro of [`ubuntu`].
fn distro_says(arguments: &[String]) -> Result<ExecOutput, ExecError> {
    if arguments.len() == 6 {
        return printed(
            "__KANGENTIC_ENV_BEGIN__\nPATH=/usr/bin\nHOME=/home/dev\n__KANGENTIC_ENV_END__\n",
        );
    }
    printed("\\\\wsl.localhost\\Ubuntu\\home\\dev\n\\\\wsl.localhost\\Ubuntu\\\nnat\n")
}

#[derive(Clone, Default)]
pub struct Relays(Arc<Mutex<Vec<String>>>);

impl Relays {
    fn starter(&self) -> StartRunRelay {
        let relays = self.clone();
        Arc::new(move |directory, events| {
            relays.note(format!("start {directory} {events}"));
            Box::new(RunningRelay(relays.clone()))
        })
    }

    fn note(&self, line: String) {
        self.0.lock().unwrap().push(line);
    }

    pub fn noted(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

struct RunningRelay(Relays);

impl Drop for RunningRelay {
    fn drop(&mut self) {
        self.0.note("close".to_owned());
    }
}

/// The way to the files of a host that runs what it is asked to, and does nothing else.
pub struct Host {
    answer: String,
    pub asked: Mutex<Vec<HostCommandRequest>>,
}

impl Host {
    pub fn answering(answer: &str) -> Self {
        Self {
            answer: answer.to_owned(),
            asked: Mutex::default(),
        }
    }
}

impl SshPlaceFiles for Host {
    fn read_file<'a>(&'a self, _: &'a str) -> HostAnswer<'a, HostFileContent> {
        unreachable!()
    }
    fn json_patch(&self, _: JsonPatchRequest) -> HostAnswer<'_, JsonPatchResult> {
        unreachable!()
    }
    fn write_files(&self, _: Vec<HostFileWrite>) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!()
    }
    fn remove_files(
        &self,
        _: Vec<String>,
        _: Option<IndexMap<String, String>>,
    ) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!()
    }
    fn path_presence(&self, _: Vec<String>) -> HostAnswer<'_, Vec<PathPresence>> {
        unreachable!()
    }
    fn run_command(&self, request: HostCommandRequest) -> HostAnswer<'_, HostCommandResult> {
        self.asked.lock().unwrap().push(request);
        // A host that answers `times out` ran the command out of its time.
        let times_out = self.answer == "times out";
        let result = HostCommandResult {
            code: (!times_out).then_some(0),
            timed_out: times_out,
            stdout: self.answer.clone(),
            ..HostCommandResult::default()
        };
        Box::pin(std::future::ready(Ok(result)))
    }
    fn is_command_not_started(&self, _: &str) -> bool {
        false
    }
}

/// A computer in memory.
pub struct Computer {
    pub platform: Platform,
    pub disk: Arc<FakeDisk>,
    pub machine: Machine,
    pub off_main: Arc<OffMain>,
    pub runs: Runs,
    /// What became of the relays of runs, as `besideDistro` of `record/computer.ts` notes it.
    pub relays: Relays,
    /// While it is set, the distro cannot be reached.
    pub distro_is_off: Arc<AtomicBool>,
    /// The program a look at `PATH` finds.
    on_path: Option<String>,
}

pub fn home_of(platform: Platform) -> &'static str {
    if platform.is_windows() {
        r"C:\Users\dev"
    } else {
        "/home/dev"
    }
}

/// `os.tmpdir()`
fn temp_of(platform: Platform) -> &'static str {
    if platform.is_windows() {
        r"C:\Users\dev\Temp"
    } else {
        "/tmp"
    }
}

impl Computer {
    /// One whose programs all answer with `answer`.
    pub fn with_programs(
        platform: Platform,
        disk: FakeDisk,
        answer: impl Fn(&str) -> Result<ExecOutput, ExecError> + Send + Sync + 'static,
    ) -> Self {
        let disk = Arc::new(disk);
        let (off_main, runs) = programs(platform, answer);
        let machine = Machine {
            disk: disk.clone(),
            file_times: disk.clone(),
            clock: SetClock::at(RECORDED_AT_MS),
            platform,
            environment: Arc::new(Environment::new),
            home: home_of(platform).to_owned(),
            time_zone: TimeZone::UTC,
        };
        Self {
            platform,
            disk,
            machine,
            off_main,
            runs,
            relays: Relays::default(),
            distro_is_off: Arc::default(),
            on_path: None,
        }
    }

    /// One with no programs at all.
    pub fn new(platform: Platform, disk: FakeDisk) -> Self {
        Self::with_programs(platform, disk, |_| failed("not-started"))
    }

    /// One with the files the original found.
    pub fn of(platform: Platform, case: &Case) -> Self {
        Self::new(platform, FakeDisk::of(case))
    }

    #[must_use]
    pub fn at(mut self, clock: Arc<dyn Clock>) -> Self {
        self.machine.clock = clock;
        self
    }

    #[must_use]
    pub fn with_variable(mut self, name: &str, value: &str) -> Self {
        let environment = Environment::from_iter([(name.to_owned(), value.to_owned())]);
        self.machine.environment = Arc::new(move || environment.clone());
        self
    }

    #[must_use]
    pub fn with_program(mut self, path: &str) -> Self {
        self.disk.put(path, "#!");
        self.on_path = Some(path.to_owned());
        self
    }

    pub fn services(&self) -> AgentServices {
        let clock = Arc::clone(&self.machine.clock);
        let is_off = Arc::clone(&self.distro_is_off);
        let distros = Arc::new(WslDistros::new(
            Arc::new(move |arguments: Vec<String>, _| {
                let said = if is_off.load(Ordering::SeqCst) {
                    failed("not-started")
                } else {
                    distro_says(&arguments)
                };
                Box::pin(std::future::ready(said))
            }),
            Arc::clone(&clock),
        ));
        let (off_main, platform) = (Arc::clone(&self.off_main), self.platform);
        let environment = Arc::clone(&self.machine.environment);
        let targets = CliTargets::new(
            Arc::clone(&off_main),
            Arc::clone(&distros),
            Arc::new(NoTags),
            platform,
        );
        let targets = Arc::new(targets.with_environment(Arc::clone(&environment)));
        let runs = CliRuns::new(
            Arc::clone(&off_main),
            Arc::clone(&targets),
            self.disk.clone(),
            platform,
        );
        let answers = AnswerDirectories::new(
            self.disk.clone(),
            Arc::clone(&clock),
            platform,
            None,
            temp_of(platform),
        );
        let mut detection = DetectionServices::new(
            self.disk.clone(),
            off_main,
            distros,
            targets,
            clock,
            platform,
        );
        detection.environment = environment;
        let on_path = self.on_path.clone();
        detection.look_up = Arc::new(move |name| {
            let found = on_path
                .clone()
                .filter(|path| path.ends_with(&format!("/{name}")));
            Box::pin(async { found.into_iter().collect() })
        });
        AgentServices {
            machine: self.machine.clone(),
            detection: Arc::new(detection),
            runs: Arc::new(runs),
            answers: Arc::new(answers),
            start_run_relay: self.relays.starter(),
            names_task_session: |url| {
                url.split('/')
                    .nth(5)
                    .is_some_and(|caller| !caller.is_empty())
            },
            hook: AgentHook::new(HOOK_PROGRAM, platform),
            limits: LIMITS,
        }
    }

    /// Every CLI prints this once and ends. Answers with what is started.
    pub fn print_from_cli(&self, printed: Printed) -> Started {
        self.print_from_cli_with(printed, |_, _| Record::new())
    }

    /// Every CLI goes on until something is sent to the last one of the list.
    pub fn leave_cli_running(&self) -> RunningClis {
        let running = RunningClis::default();
        let started = Arc::clone(&running);
        let start = move |_: &_, _: &_, _: &_| {
            let (events, received) = mpsc::unbounded_channel();
            started.lock().unwrap().push(events);
            Child {
                handle: Arc::new(PrintedChild::default()),
                events: received,
            }
        };
        self.off_main.set_cli_spawner(Some(Arc::new(start)));
        running
    }

    /// The same, with what `at_start` adds to the note of a run while it works. It is given the app's own variables
    /// of the run as well.
    pub fn print_from_cli_with(
        &self,
        printed: Printed,
        at_start: impl Fn(&[String], Record) -> Record + Send + Sync + 'static,
    ) -> Started {
        let started = Started::default();
        let noted = started.clone();
        self.off_main
            .set_cli_spawner(Some(Arc::new(move |command, args, options| {
                let (events, received) = mpsc::unbounded_channel();
                let handle = Arc::new(PrintedChild::default());
                let output = [
                    (
                        &printed.stdout,
                        ChildEvent::Stdout as fn(Vec<u8>) -> ChildEvent,
                    ),
                    (&printed.stderr, ChildEvent::Stderr),
                ];
                for (text, event) in output {
                    if let Some(text) = text.as_ref().filter(|text| !text.is_empty()) {
                        events.send(event(text.clone().into_bytes())).unwrap();
                    }
                }
                let status = ExitStatus {
                    code: Some(printed.code.unwrap_or(0)),
                    signal: None,
                };
                events.send(ChildEvent::Exit(status.clone())).unwrap();
                events.send(ChildEvent::Close(status)).unwrap();
                let own = options
                    .env
                    .iter()
                    .filter(|(name, _)| name.starts_with("KANGENTIC_"));
                let own = own
                    .map(|(name, value)| (name.clone(), json!(value)))
                    .collect();
                let more = at_start(args, own);
                let run = json!({
                    "command": command, "args": args, "cwd": options.cwd, "shell": options.shell,
                });
                noted
                    .0
                    .lock()
                    .unwrap()
                    .push((run, Arc::clone(&handle), more));
                Child {
                    handle,
                    events: received,
                }
            })));
        started
    }
}

pub type Record = Map<String, Value>;
/// What tells the app of each run that goes on.
pub type RunningClis = Arc<Mutex<Vec<mpsc::UnboundedSender<ChildEvent>>>>;
/// What is known of a run at its start, its stdin, and what else was noted.
type Run = (Value, Arc<PrintedChild>, Record);

/// Every run of a CLI.
#[derive(Clone, Default)]
pub struct Started(Arc<Mutex<Vec<Run>>>);

impl Started {
    /// What `withCli` of `record/computer.ts` notes of each, with all that went to its stdin.
    pub fn noted(&self) -> Vec<Value> {
        let runs = self.0.lock().unwrap();
        let describe = |(run, handle, more): &Run| {
            let mut run = run.clone();
            run["stdin"] = json!(*handle.stdin.lock().unwrap());
            run.as_object_mut().unwrap().extend(more.clone());
            run
        };
        runs.iter().map(describe).collect()
    }
}

/// `Printed` of `record/computer.ts`
#[derive(Clone, Default, Deserialize)]
pub struct Printed {
    #[serde(default)]
    pub stdout: Option<String>,
    #[serde(default)]
    pub stderr: Option<String>,
    #[serde(default)]
    pub code: Option<i64>,
}

#[derive(Default)]
struct PrintedChild {
    stdin: Mutex<Vec<String>>,
}

impl ChildHandle for PrintedChild {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        ExitStatus::default()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        let text = String::from_utf8_lossy(chunk).into_owned();
        self.stdin.lock().unwrap().push(text);
    }

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        true
    }

    fn is_hosted(&self) -> bool {
        true
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum RecordedPlace {
    Wsl {
        distro: String,
        facts: Box<WslDistroFacts>,
    },
    #[serde(rename_all = "camelCase")]
    Ssh {
        host_id: String,
        home: String,
        shell_name: String,
        local_home: String,
        roots: Vec<RecordedRoot>,
        linux_cli_path: Option<String>,
    },
}

#[derive(Deserialize)]
struct RecordedRoot {
    local: String,
    host: String,
}

/// `wsl()` of `record/computer.ts`
pub fn ubuntu() -> CliPlace {
    CliPlace::Wsl(WslCliPlace {
        distro: "Ubuntu".to_owned(),
        facts: WslDistroFacts {
            distro: "Ubuntu".to_owned(),
            home_linux: "/home/dev".to_owned(),
            home_unc: r"\\wsl.localhost\Ubuntu\home\dev".to_owned(),
            unc_root: r"\\wsl.localhost\Ubuntu".to_owned(),
            interactive_path: "/usr/bin".to_owned(),
            env: Environment::new(),
            networking_mode: NetworkingMode::Nat,
        },
        linux_cli_path: None,
    })
}

/// The place an argument holds.
pub fn place_of(case: &Case, index: usize) -> Option<CliPlace> {
    Some(match case.argument::<Option<RecordedPlace>>(index)? {
        RecordedPlace::Wsl { distro, facts } => CliPlace::Wsl(WslCliPlace {
            distro,
            facts: *facts,
            linux_cli_path: None,
        }),
        RecordedPlace::Ssh {
            host_id,
            home,
            shell_name,
            local_home,
            roots,
            linux_cli_path,
        } => CliPlace::Ssh(SshCliPlace {
            host_id,
            home,
            shell_name,
            local_home,
            roots: roots
                .into_iter()
                .map(|root| SshRoot {
                    local: root.local,
                    host: root.host,
                })
                .collect(),
            linux_cli_path,
            files: None,
        }),
    })
}

/// [`place_of`], as a session's row keeps it.
pub fn stored_place_of(case: &Case, index: usize) -> Option<StoredCliTarget> {
    place_of(case, index).map(|place| to_stored_cli_target(&place))
}

/// The answer of `record/computer.ts` to a run, by its name.
pub fn program_answer(name: &str) -> Result<ExecOutput, ExecError> {
    match name {
        "failed" => failed("untracked"),
        "missing" => failed("not-started"),
        text => printed(text),
    }
}
