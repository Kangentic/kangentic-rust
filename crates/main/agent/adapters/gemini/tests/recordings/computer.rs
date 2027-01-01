//! The computer of `record/computer.ts`: its home folder, its variables, its programs and its other places.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_adapters_shared::gemini_grok::{AgentServices, Limits, Machine, StartRunRelay};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTargets, SshCliPlace, SshRoot, WslCliPlace, WslShellSpec, WslTags,
    to_stored_cli_target,
};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::wsl_distro::{WslDistroFacts, WslDistros};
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

/// A computer in memory.
pub struct Computer {
    pub platform: Platform,
    pub disk: Arc<FakeDisk>,
    pub machine: Machine,
    pub off_main: Arc<OffMain>,
    pub runs: Runs,
    /// What became of the relays of runs, as `besideDistro` of `record/computer.ts` notes it.
    pub relays: Relays,
    /// Whether the distro of the recording answers.
    pub has_distro: bool,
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
            has_distro: true,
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
    pub fn with_variable(mut self, name: &str, value: &str) -> Self {
        let environment = Environment::from_iter([(name.to_owned(), value.to_owned())]);
        self.machine.environment = Arc::new(move || environment.clone());
        self
    }

    pub fn services(&self) -> AgentServices {
        let (clock, has_distro) = (Arc::clone(&self.machine.clock), self.has_distro);
        let distros = Arc::new(WslDistros::new(
            Arc::new(move |arguments: Vec<String>, _| {
                let answer = if has_distro {
                    distro_says(&arguments)
                } else {
                    failed("not-started")
                };
                Box::pin(std::future::ready(answer))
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
        // `PATH` has none of the programs.
        detection.look_up = Arc::new(|_| Box::pin(async { Vec::new() }));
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
    },
}

#[derive(Deserialize)]
struct RecordedRoot {
    local: String,
    host: String,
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
            linux_cli_path: None,
            files: None,
        }),
    })
}

/// [`place_of`], as a session's row keeps it.
pub fn stored_place_of(case: &Case, index: usize) -> Option<StoredCliTarget> {
    place_of(case, index).map(|place| to_stored_cli_target(&place))
}
