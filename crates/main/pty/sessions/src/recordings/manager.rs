//! Whole stories of the session manager, over a terminal host that the story plays.

mod around;
mod calls;
mod events;
mod looks;
mod ready_shell;
mod taken_over;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use indexmap::IndexSet;
use kangentic_activity_tracking::background_shell::{OutputFileSample, OutputFiles};
use kangentic_activity_tracking::{
    ActivityEngine, ActivityEngineHost, CommandReader, Timers, TraceFiles, TraceRecorder,
};
use kangentic_agent_common::agent::cli::cli_identity::CliIdentities;
use kangentic_agent_common::agent::cli::which::which_all;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::hooks::HookNode;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_port_fixtures::Case;
use kangentic_pty_host::client::PtyHostClient;
use kangentic_pty_host::report::{PtyHostReports, ReportParts};
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::SessionIdHost as _;
use kangentic_pty_lifecycle::main_thread::SessionFiles;
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::{
    HookBridges, HookEvent, PlanApproval, PlanApprovalQuestion, WslHooks,
};
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::{
    McpRelay, RelayAnswer, RelayHttp, RelayPost,
};
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use kangentic_pty_output::process_tag::tag::WslShellSpec;
use kangentic_pty_output::process_tag::wsl::{
    Wsl, WslReap, WslReapTask, reap_tagged_processes_in_wsl,
};
use kangentic_remote_hosts::sessions::rejoin_sessions::RunSoFar;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::task::LocalSet;
use tokio_util::sync::CancellationToken;

use self::around::{PlayedGate, PlayedPhone, PlayedRelay, PlayedRuns, PlayedSettler, PlayedTrail};
use self::calls::{Reply, call, failure};
use self::looks::Looks;
use crate::agent::SessionAgent;
use crate::events::Subscription;
use crate::manager::{
    AccountHome, CommandSettings, DataTapHold, DistroReaper, Link, ManagerParts,
    RESTING_GRID_DELAY, ReapOptions, RebuildCommand, RemoteAdoption, SessionManager, StartInput,
    TaskFoldersOnDisk,
};
use crate::reports::history_view::HistoryViewReports;
use crate::reports::launch::{LaunchParts, LaunchReporter, LaunchRetryOutcome, describe_timeout};
use crate::reports::task_reap::{
    LaterReapOutcome, TaskReapCaller, TaskReapReportHold, TaskReapReporter,
};
use crate::terminal_trace::TerminalTrace;
use crate::testing::agent::FakeAgent;
use crate::testing::disk::MemoryDisk;
use crate::testing::engine_replay::ReplayedEngine;
use crate::testing::host::{PlayedAnswers, PlayedHost};
use crate::testing::outside::{FakeOutside, Step, after};
use crate::testing::shutdown::FakeShutdown;
use crate::testing::{FakeMain, ManualClock, StoryLog, rest};

/// `Story` of the recorder.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Story {
    agent: Option<FakeAgent>,
    #[serde(default)]
    answers: PlayedAnswers,
    #[serde(default)]
    hears: Vec<String>,
    host_pid: Option<u32>,
    steps: Vec<Step>,
}

/// Nothing here starts a process. One is there until the story says that it is gone.
#[derive(Default)]
struct PlayedProcesses(Mutex<HashSet<u32>>);

impl Processes for PlayedProcesses {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        panic!("{command} was started here")
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        assert!(signal.is_none(), "a process was signaled");
        match target {
            SignalTarget::Process(pid) if self.0.lock().unwrap().contains(&pid) => {
                Err(SignalError::NoSuchProcess)
            }
            _ => Ok(()),
        }
    }
}

/// What no story reaches.
struct Unused;

impl HookBridges for Unused {
    fn event_lines(&self, _: &HookEvent<'_>, _: &dyn Fn(&str)) -> Vec<String> {
        panic!("no hook runs here")
    }

    fn background_shell_hint(&self, _: &str, _: &str) -> Option<String> {
        panic!("no hook runs here")
    }

    fn browser_policy(&self, _: &str, _: &str) -> Option<String> {
        panic!("no hook runs here")
    }

    fn design_edit(&self, _: &str, _: &str) -> Option<String> {
        panic!("no hook runs here")
    }

    fn plan_approval(&self, _: &PlanApprovalQuestion<'_>) -> Result<Option<PlanApproval>, Caught> {
        panic!("no hook runs here")
    }
}

impl RelayHttp for Unused {
    fn post(
        &self,
        post: RelayPost,
    ) -> futures_util::future::LocalBoxFuture<'static, Result<RelayAnswer, Caught>> {
        panic!("{} was called", post.url)
    }
}

/// What `wsl.exe` answers in turn. The reap itself is the one of the app.
#[derive(Clone)]
struct PlayedWsl {
    log: StoryLog,
    answers: Rc<RefCell<VecDeque<WslAnswer>>>,
    timers: Rc<Timers>,
}

#[derive(Deserialize)]
struct WslAnswer {
    prints: Option<String>,
    fails: Option<String>,
    /// How long the first program of a reap takes to begin.
    after: Option<u64>,
}

impl Wsl for PlayedWsl {
    fn run(&self, arguments: &[&str], timeout_ms: i64) -> Result<String, String> {
        // The original adds its own margin for the way to the host and back.
        self.log
            .note(json!(["wsl", arguments, timeout_ms, timeout_ms + 5_000]));
        let answer = self.answers.borrow_mut().pop_front().unwrap();
        answer
            .fails
            .map_or(Ok(answer.prints.unwrap_or_default()), Err)
    }

    fn now_ms(&self) -> i64 {
        i64::try_from(self.log.clock.milliseconds()).unwrap()
    }
}

impl DistroReaper for PlayedWsl {
    fn reap(
        &self,
        spec: WslShellSpec,
        tasks: Vec<WslReapTask>,
        keep_task: Rc<dyn Fn(&str) -> bool>,
    ) -> futures_util::future::LocalBoxFuture<'static, WslReap> {
        let wsl = self.clone();
        let delay = wsl.answers.borrow().front().and_then(|answer| answer.after);
        async move {
            after(&wsl.timers, delay.unwrap_or_default(), ()).await;
            reap_tagged_processes_in_wsl(&spec, &tasks, &wsl, |task_id| keep_task(task_id))
        }
        .boxed_local()
    }
}

impl TraceFiles for Unused {
    fn append_with_rotation(&self, _: &std::path::Path, _: String, _: u64) {}
    fn reset_rotation(&self, _: &std::path::Path) {}
    fn delete(&self, _: &std::path::Path) {}
}

impl CommandReader for Unused {
    fn opens_pull_request(&self, command: &str) -> bool {
        command.starts_with("gh pr create")
    }

    fn pushed_branch(&self, command: &str, _: bool) -> Option<String> {
        let branch = command.strip_prefix("git push origin ")?;
        Some(branch.to_owned())
    }

    fn hook_detail_cap(&self) -> usize {
        200
    }
}

/// The files a command in the background writes to.
struct ShellOutput(Arc<MemoryDisk>);

impl OutputFiles for ShellOutput {
    fn sample(&self, file: &std::path::Path) -> Option<OutputFileSample> {
        let stat = self.0.stat(file.to_str().unwrap()).ok()?;
        Some(OutputFileSample {
            size_bytes: stat.size,
            mtime_ms: (stat.modified_ns / 1_000_000) as f64,
        })
    }
}

/// The clock of the story, for what may be on any thread.
struct StoryClock(ManualClock);

impl Clock for StoryClock {
    fn now_ms(&self) -> i64 {
        i64::try_from(crate::testing::START_MS + self.0.milliseconds()).unwrap()
    }
}

fn environment() -> Environment {
    let variables = [
        ("KANGENTIC_TELEMETRY", "1"),
        ("PATH", "/usr/bin"),
        ("USERPROFILE", "/home/dev"),
        ("HOME", "/home/dev"),
        ("KANGENTIC_SHELL_ENV", "off"),
    ];
    let owned = variables.map(|(name, value)| (name.to_owned(), value.to_owned()));
    owned.into_iter().collect()
}

fn no_program() -> BoxFuture<'static, Vec<String>> {
    std::future::ready(Vec::new()).boxed()
}

/// What a manager of a story works with. Two managers can share one, the later after the earlier.
struct World {
    fake: FakeMain,
    outside: FakeOutside,
    host: Arc<PlayedHost>,
    disk: Arc<MemoryDisk>,
    platform: Platform,
}

/// A manager, and the parts of it that a story steers.
struct Built {
    manager: Rc<SessionManager>,
    processes: Arc<PlayedProcesses>,
    wsl: PlayedWsl,
    reaps: Rc<TaskReapReporter>,
}

struct Player {
    fake: FakeMain,
    outside: FakeOutside,
    host: Arc<PlayedHost>,
    processes: Arc<PlayedProcesses>,
    wsl: PlayedWsl,
    disk: Arc<MemoryDisk>,
    reaps: Rc<TaskReapReporter>,
    reap_holds: RefCell<HashMap<String, Rc<TaskReapReportHold>>>,
    manager: Rc<SessionManager>,
    engine: Rc<ReplayedEngine>,
    agent: Option<FakeAgent>,
    looks: Looks,
    held: RefCell<HashMap<String, Held>>,
    aborts: RefCell<HashMap<String, CancellationToken>>,
    relay: RefCell<Option<Rc<PlayedRelay>>>,
    _listening: Vec<Subscription>,
}

/// What a call gave that can be taken back.
enum Held {
    Tap(DataTapHold),
    Slot(Box<dyn FnOnce()>),
    Retry(Box<dyn Fn(LaunchRetryOutcome)>),
}

impl World {
    fn new(
        files: BTreeMap<String, String>,
        answers: PlayedAnswers,
        host_pid: Option<u32>,
        platform: Platform,
    ) -> Self {
        let disk = Arc::new(MemoryDisk::new(files));
        let fake = FakeMain::on_local_set(disk.clone());
        let host = PlayedHost::new(fake.log.clone(), fake.timers.clone(), answers, host_pid);
        Self {
            outside: FakeOutside::new(&fake),
            fake,
            host,
            disk,
            platform,
        }
    }

    async fn build(
        &self,
        engine: impl FnOnce(Rc<dyn ActivityEngineHost>) -> Rc<dyn ActivityEngine>,
    ) -> Built {
        let Self {
            fake,
            outside,
            host,
            disk,
            platform,
        } = self;
        let platform = *platform;
        let main = fake.main();
        let processes = Arc::<PlayedProcesses>::default();
        let off_main = Arc::new(OffMain::new(processes.clone(), platform, None));
        let on_disk = disk.clone();
        let hook_node = Arc::new(HookNode::new(
            off_main.clone(),
            disk.clone(),
            Arc::new(move |name| {
                let found = which_all(&*on_disk, &name, Some("/usr/bin"), None, "/", platform);
                std::future::ready(found).boxed()
            }),
            Arc::new(environment),
            platform,
        ));
        hook_node.wait(Duration::from_secs(5)).await;
        let reporter = Arc::new(crate::reports::session_manager_reporter(outside.errors()));
        let client = PtyHostClient::new(
            host.clone(),
            Arc::new(StoryClock(fake.log.clock.clone())),
            describe_timeout(main.clone()),
        );
        let host_reports = PtyHostReports::new(ReportParts {
            reports: outside.errors(),
            run_state_tags: Box::new(Tags::new),
            note_app_nap_process_failure: Box::new(|| {}),
            redact_event_text: Box::new(str::to_owned),
            atomic_write_json: Box::new(|_, _| panic!("no heartbeat is open at a quit here")),
            files: disk.clone(),
        });
        let wsl = PlayedWsl {
            log: fake.log.clone(),
            answers: Rc::default(),
            timers: fake.timers.clone(),
        };
        let reaps = TaskReapReporter::new(
            main.clone(),
            outside.errors(),
            outside.usage(),
            outside.gap(),
            platform,
        );
        let parts = ManagerParts {
            host: client,
            host_gap: outside.gap(),
            report_host_error: Box::new(move |code, error| {
                host_reports.handled_error(code, error);
            }),
            errors: outside.errors(),
            usage: outside.usage(),
            launches: LaunchReporter::new(LaunchParts {
                main: main.clone(),
                errors: outside.errors(),
                usage: outside.usage(),
                identities: Arc::new(CliIdentities::new(disk.clone())),
                find_program: Arc::new(|_| no_program()),
                network: outside.network_check.clone(),
                host_gap: outside.gap(),
                platform,
            }),
            reaps: reaps.clone(),
            history_views: HistoryViewReports::new(outside.errors()),
            keys: Rc::default(),
            trace: Rc::new(TerminalTrace::new(false)),
            traces: Rc::new(TraceRecorder::new(
                Rc::new(fake.log.clock.clone()),
                Rc::new(Unused),
                false,
            )),
            shells: Rc::new(ShellResolver::new(
                Arc::new(|_| no_program()),
                off_main,
                Arc::new(environment),
                platform,
            )),
            hook_node,
            wsl_hooks: WslHooks {
                platform,
                bridges: Rc::new(Unused),
                relay: McpRelay {
                    http: Rc::new(Unused),
                    server: Rc::new(|| None),
                    reporter: reporter.clone(),
                    timeout: Duration::from_secs(1),
                },
                read_tracked: Rc::new(|_| panic!("no hook runs here")),
            },
            distros: Rc::new(wsl.clone()),
            task_folders: Arc::new(TaskFoldersOnDisk(disk.clone())),
            holds: Rc::new(CommandHolds {
                plan_approvals: Arc::default(),
                reporter: reporter.clone(),
                settle_host_files: Box::new(|_| {}),
            }),
            reporter,
            shutdown: Rc::new(FakeShutdown {
                timers: fake.timers.clone(),
                app: outside.errors(),
            }),
            commands: Rc::new(Unused),
            processes: processes.clone(),
            shell_output_files: Some(Rc::new(ShellOutput(disk.clone()))),
            debug_snapshots: None,
            platform,
            arch: "x64",
            home: "/home/dev".to_owned(),
            gate: None,
            main_pid: 1000,
            resting_grid_delay: RESTING_GRID_DELAY,
            main,
        };
        let manager = SessionManager::new(parts, engine);
        manager.set_shell(Some("/bin/bash".to_owned()));
        Built {
            manager,
            processes,
            wsl,
            reaps,
        }
    }
}

impl Player {
    async fn new(
        story: &Story,
        files: BTreeMap<String, String>,
        platform: Platform,
        trace: Vec<Vec<Value>>,
    ) -> Self {
        let world = World::new(files, story.answers.clone(), story.host_pid, platform);
        let engine: RefCell<Option<Rc<ReplayedEngine>>> = RefCell::default();
        let timers = world.fake.timers.clone();
        let built = world.build(|owner| {
            let replayed = ReplayedEngine::new(trace, timers, owner);
            engine.replace(Some(replayed.clone()));
            replayed as Rc<dyn ActivityEngine>
        });
        let Built {
            manager,
            processes,
            wsl,
            reaps,
        } = built.await;
        let World {
            fake,
            outside,
            host,
            disk,
            ..
        } = world;
        let hears = story
            .hears
            .iter()
            .map(|name| (name.as_str(), events::kind_of(name)));
        let listening = events::HEARD.into_iter().chain(hears).map(|(name, kind)| {
            let (name, log) = (name.to_owned(), fake.log.clone());
            manager.events().on(kind, move |event| {
                let mut entry = vec![json!("event"), json!(name)];
                entry.extend(events::values_of(event).as_array().unwrap().iter().cloned());
                log.note(Value::Array(entry));
            })
        });
        let listening = listening.collect();
        Self {
            agent: story
                .agent
                .clone()
                .map(|agent| agent.in_story(&fake, &disk)),
            engine: engine.take().unwrap(),
            fake,
            outside,
            host,
            processes,
            wsl,
            disk,
            reaps,
            reap_holds: RefCell::default(),
            manager,
            looks: Looks::default(),
            held: RefCell::default(),
            aborts: RefCell::default(),
            relay: RefCell::default(),
            _listening: listening,
        }
    }

    /// `inputOf` of the recorder.
    fn start_input(&self, given: Map<String, Value>) -> StartInput {
        let mut input = json!({
            "taskId": "00000001-0000-0000-0000-000000000000", "projectId": "project-1", "cwd": "/project", "startPath": "board",
            "command": "claude --resume abc",
        });
        let fields = input.as_object_mut().unwrap();
        fields.extend(given);
        let is_bare = fields.shift_remove("bare").is_some();
        let rebuilds = fields.shift_remove("rebuilds");
        let agent = self.agent.clone().filter(|_| !is_bare);
        StartInput {
            agent: agent.map(|agent| Rc::new(agent) as Rc<dyn SessionAgent>),
            input: serde_json::from_value(input).unwrap(),
            rebuild_command: rebuilds
                .map(|rebuilds| Rc::new(rebuild(rebuilds == "throws")) as RebuildCommand),
        }
    }

    fn answered(&self, name: &str, reply: Reply) {
        let (name, log) = (name.to_owned(), self.fake.log.clone());
        match reply {
            Reply::Nothing => {}
            Reply::Now(value) => log.note(json!(["answer", name, value])),
            Reply::Later(answer) => {
                tokio::task::spawn_local(async move {
                    log.note(match answer.await {
                        Ok(value) => json!(["settled", name, value]),
                        Err((error, message)) => json!(["failed", name, error, message]),
                    });
                });
            }
        }
    }

    fn adopt(&self, mut given: Map<String, Value>) {
        let run = given.shift_remove("runSoFar").map(|run| RunSoFar {
            tool_breakdown: serde_json::from_value(run["toolBreakdown"].clone()).unwrap(),
            compaction_count: serde_json::from_value(run["compactionCount"].clone()).unwrap(),
        });
        let model = given.shift_remove("modelSoFar");
        let occupancy = given.shift_remove("occupancySoFar");
        let opening_text = given.shift_remove("openingText");
        let adopted = self.manager.adopt_remote_session(RemoteAdoption {
            start: self.start_input(given),
            run_so_far: run,
            model_so_far: model.map(|model| serde_json::from_value(model).unwrap()),
            occupancy_so_far: occupancy.and_then(|occupancy| occupancy.as_f64()),
            opening_text: opening_text.map(|text| serde_json::from_value(text).unwrap()),
        });
        let answer = adopted.map(|adopted| match adopted {
            Ok(session) => Ok(serde_json::to_value(session).unwrap()),
            Err(error) => Err(failure(&error.into())),
        });
        self.answered("adopt", Reply::Later(answer.boxed_local()));
    }

    fn reap(&self, step: &Step) {
        let project_path: Option<String> = step.get(1);
        let options: Value = step.get(3);
        let distros: Option<Vec<String>> =
            serde_json::from_value(options["wslDistros"].clone()).unwrap();
        let hold = options["hold"].as_str().map(|name| {
            let mut holds = self.reap_holds.borrow_mut();
            let hold = holds.entry(name.to_owned());
            hold.or_insert_with(|| TaskReapReportHold::new(self.reaps.clone()))
                .clone()
        });
        let (late, incomplete) = (self.fake.log.clone(), self.fake.log.clone());
        let reaped = self.manager.reap_task_processes(
            project_path.as_deref(),
            calls::tasks_of(step.get(2)),
            ReapOptions {
                stop: options["stop"] == json!(true),
                on_late_entries: Some(Rc::new(move |entries| {
                    late.note(json!(["late entries", entries]))
                })),
                on_incomplete: Some(Box::new(move || incomplete.note(json!(["incomplete"])))),
                wsl_distros: distros.unwrap_or_default(),
                caller: TaskReapCaller::from_text(options["caller"].as_str().unwrap()).unwrap(),
                report_hold: hold,
            },
        );
        self.answered("reap", calls::later(reaped));
    }

    async fn take(&self, step: &Step) {
        self.fake.log.note(json!(["step", step.name()]));
        if self.outside.take_step(step) {
            return;
        }
        let manager = &self.manager;
        match step.name() {
            "spawn" => {
                let started = manager.spawn(self.start_input(step.get(1)));
                let answer = started.map(|started| match started {
                    Ok(session) => Ok(serde_json::to_value(session).unwrap()),
                    Err(error) => Err(failure(&error.into())),
                });
                self.answered("spawn", Reply::Later(answer.boxed_local()));
            }
            "host" => {
                for event in step.values() {
                    self.host.tell(event.clone());
                }
            }
            "ends" => self
                .host
                .end_terminal(step.text(1), step.get(2), step.get(3)),
            "gone" => {
                let gone = step
                    .values()
                    .iter()
                    .map(|pid| u32::try_from(pid.as_u64().unwrap()).unwrap());
                self.processes.0.lock().unwrap().extend(gone);
            }
            "wsl" => {
                let answers = step.values().iter().cloned();
                *self.wsl.answers.borrow_mut() = answers
                    .map(|answer| serde_json::from_value(answer).unwrap())
                    .collect();
            }
            "down" => self.host.go_down(),
            "up" => self.host.come_up(step.get(1)),
            "late" => self.host.answer_late(step.get(1)),
            "answers" => self.host.set_answers(step.text(1), step.get(2)),
            "call" => self.answered(step.text(1), call(manager, step, 1, None)),
            "signalled" => {
                let signal = CancellationToken::new();
                let answer = call(manager, step, 2, Some(signal.clone()));
                self.aborts
                    .borrow_mut()
                    .insert(step.text(1).to_owned(), signal);
                self.answered(step.text(2), answer);
            }
            "abort" => self.aborts.borrow()[step.text(1)].cancel(),
            "look" => {
                let task_ids: Option<Vec<String>> = step.get(2);
                let session_ids: Vec<String> = step.get(1);
                let changes =
                    self.looks
                        .changes(manager, &session_ids, &task_ids.unwrap_or_default());
                self.fake.log.note(json!(["look", changes]));
            }
            "adopt" => self.adopt(step.get(1)),
            "reap" => self.reap(step),
            "settle" => {
                let outcome = LaterReapOutcome::from_text(step.text(2)).unwrap();
                self.reap_holds.borrow()[step.text(1)].settle(outcome);
            }
            "write" => Files::write(&*self.disk, step.text(1), step.text(2).as_bytes()).unwrap(),
            "append" => self
                .disk
                .append(step.text(1), step.text(2).as_bytes())
                .unwrap(),
            "files" => self
                .fake
                .log
                .note(json!(["files", self.disk.files_below(step.text(1))])),
            "stops" => {
                let log = self.fake.log.clone();
                let hear = Box::new(move |outcome| log.note(json!(["late outcome", outcome])));
                let stopped = manager.stop_reported_process(step.get(1), step.text(2), Some(hear));
                self.answered("stops", calls::later(stopped));
            }
            "connect" => {
                // The window's own connection is made with the host.
                manager.note_renderer_connected(step.get(1));
                self.fake.log.note(json!(["port", step.get::<u64>(1)]));
            }
            "hold" => {
                let held = match step.text(2) {
                    "subscribeDataTap" => Held::Tap(manager.tap_output(step.text(3))),
                    "holdColumnSlot" => {
                        Held::Slot(manager.hold_column_slot(step.text(3), step.text(4)))
                    }
                    "launchRetryReporter" => {
                        Held::Retry(manager.launch_retry_reporter(step.text(3)))
                    }
                    other => panic!("{other} cannot be taken back"),
                };
                self.held.borrow_mut().insert(step.text(1).to_owned(), held);
            }
            "release" => match self.held.borrow_mut().remove(step.text(1)).unwrap() {
                Held::Tap(tap) => drop(tap),
                Held::Slot(give_up) => give_up(),
                Held::Retry(report) => report(LaunchRetryOutcome::from_text(step.text(2)).unwrap()),
            },
            "resolver" => {
                let homes: HashMap<String, Option<String>> = step.get(1);
                manager.set_account_home_resolver(move |account_id| match homes.get(account_id) {
                    None => AccountHome::Unknown,
                    Some(None) => AccountHome::Default,
                    Some(Some(path)) => AccountHome::At(path.clone()),
                });
            }
            "gate" => manager.set_queue_gate(Rc::new(PlayedGate(step.get(1)))),
            "open" => {
                let tasks: Vec<String> = step.get(1);
                manager.set_task_window_lookup(move |_, task_id| {
                    tasks.iter().any(|open| open == task_id)
                });
            }
            "approves" => {
                let sessions: Vec<String> = step.get(1);
                manager.set_plan_approval_lookup(move |id| {
                    sessions.iter().any(|approved| approved == id)
                });
            }
            "relay" => {
                let relay = Rc::new(PlayedRelay::new(
                    step.get(1),
                    &self.fake.log,
                    &self.fake.timers,
                ));
                *self.relay.borrow_mut() = Some(relay.clone());
                manager.set_relay(relay);
            }
            "found" => {
                let relay = self.relay.borrow().clone().unwrap();
                relay.find(step.text(1), step.text(2));
            }
            "settler" => manager.set_refusal_settler(Rc::new(PlayedSettler {
                log: self.fake.log.clone(),
                settlement: step.get(1),
            })),
            "phone" => manager.set_mobile_terminals(Rc::new(PlayedPhone {
                held: step.get(1),
                streaming: step.get(2),
            })),
            "trail" => manager.set_transcript_positions(Rc::new(step.get::<PlayedTrail>(1))),
            "earlier" => manager.set_earlier_runs(Rc::new(PlayedRuns {
                log: self.fake.log.clone(),
                totals: step.get(1),
            })),
            "wait" => self.fake.advance_on_local_set(step.get(1)).await,
            other => panic!("{other} is not a step here"),
        }
        rest().await;
    }
}

/// The command that a queued start is given in place of its own.
fn rebuild(throws: bool) -> impl Fn(&CommandSettings) -> Result<String, Caught> {
    move |settings| {
        if throws {
            return Err(Caught::named("Error", "no such model"));
        }
        let word = |value: &Option<String>| value.clone().unwrap_or_else(|| "null".to_owned());
        let (model, effort) = (word(&settings.model), word(&settings.effort));
        Ok(format!("claude --model {model} --effort {effort}"))
    }
}

/// The original tells of some exits with no word on whether they were meant to be.
fn with_every_value(mut calls: Vec<Value>) -> Vec<Value> {
    for entry in &mut calls {
        let entry = entry.as_array_mut().unwrap();
        if entry[1] == json!("event") && entry[2] == json!("exit") && entry.len() == 5 {
            entry.push(json!(false));
        }
    }
    calls
}

/// A report is sent and forgotten, by work that runs beside everything else. Nobody can tell what else happened
/// in the same moment before it, so within a moment the reports come last, in their own order.
///
/// In the random lists the answers to callers come after them. The original gives its queue and its caller a turn
/// after a start, and which of the two has fewer promises to go through says nothing about the app. The written
/// stories compare that order too.
fn with_reports_last(calls: Vec<Value>, are_lists: bool) -> Vec<Value> {
    let mut ordered = Vec::with_capacity(calls.len());
    let (mut reports, mut answers) = (Vec::new(), Vec::new());
    let mut moment = Value::Null;
    for entry in calls {
        if moment != entry[0] || entry[1] == json!("step") {
            ordered.append(&mut reports);
            ordered.append(&mut answers);
            moment = entry[0].clone();
        }
        if entry[1] == json!("report") {
            reports.push(entry);
        } else if are_lists && entry[1] == json!("settled") {
            answers.push(entry);
        } else {
            ordered.push(entry);
        }
    }
    ordered.append(&mut reports);
    ordered.append(&mut answers);
    ordered
}

/// `withNumberedIds` of the recorder.
fn with_numbered_ids(calls: Vec<Value>) -> Vec<Value> {
    let pattern = "[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}";
    let mut text = Value::Array(calls).to_string();
    let mut ids: IndexSet<String> = IndexSet::new();
    for id in regex::Regex::new(pattern).unwrap().find_iter(&text) {
        ids.insert(id.as_str().to_owned());
    }
    for (index, id) in ids.iter().enumerate() {
        let name = format!("random-{index}");
        text = text.replace(id, &name).replace(&id[..8], &name);
    }
    serde_json::from_str(&text).unwrap()
}

/// What the original did in each case: `{ calls, engine }`. The engine plays its part back.
fn outputs_of(name: &str) -> Vec<Value> {
    let file = format!("{}/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let recording: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let cases = recording["cases"].as_array().unwrap().iter();
    cases.map(|case| case["output"].clone()).collect()
}

/// Whether a wait for the agent's whole screen, or for its input, ended well here. The original looks for either every
/// 100 ms, and here the news ends the wait.
fn is_ready_answer(entry: &Value) -> bool {
    ["awaitAltScreen", "awaitInputReady"]
        .iter()
        .any(|name| entry[1] == "settled" && entry[2] == *name && entry[3] == true)
}

/// Whether the line that starts an agent is typed here. The original waits 100 ms before it, and here a shell that says
/// it reads gets it at once.
fn is_first_line(entry: &Value) -> bool {
    let line = entry[2]["data"].as_str().unwrap_or_default();
    entry[1] == "post"
        && entry[2]["type"] == "write"
        && line.starts_with("clear; ")
        && line.ends_with('\r')
}

/// Checks that what the news may bring sooner here than in the original did not come later, and not without the news.
fn assert_not_later(label: &str, played: &[Value], came: &[Value], recorded: &[Value]) {
    assert_eq!(came.len(), recorded.len(), "{label}");
    for (came, recorded) in came.iter().zip(recorded) {
        assert_eq!(
            came.as_array().unwrap()[1..],
            recorded.as_array().unwrap()[1..],
            "{label}"
        );
        let (at, recorded_at) = (came[0].as_f64().unwrap(), recorded[0].as_f64().unwrap());
        let sooner = recorded_at - at;
        assert!(
            (0.0..=100.0).contains(&sooner),
            "{label}: at {at} ms, recorded at {recorded_at} ms"
        );
        // Not at the next look, which is up to 100 ms later: in the step that brought the news, or that asked.
        let is_its_step = |entry: &Value| {
            entry[0].as_f64() == Some(at)
                && entry[1] == "step"
                && matches!(entry[2].as_str(), Some("host" | "call"))
        };
        assert!(
            sooner == 0.0 || played.iter().any(is_its_step),
            "{label}: no news at {at} ms"
        );
    }
}

fn assert_plays(label: &str, case: &Case, recorded: &Value, platform: Platform) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let story: Story = case.argument(0);
    let trace = serde_json::from_value(recorded["engine"].clone()).unwrap();
    let expected = with_every_value(serde_json::from_value(recorded["calls"].clone()).unwrap());
    // The engine is a crate of its own, and the one here only plays back what it did.
    let is_of_engine = |entry: &Value| {
        entry[2]
            .as_str()
            .is_some_and(|text| text.starts_with("[activity-engine]"))
    };
    let expected = expected
        .into_iter()
        .filter(|entry| !is_of_engine(entry))
        .collect();
    let are_lists = label.contains("manager-lists");
    let mut expected = with_reports_last(expected, are_lists);
    let local = LocalSet::new();
    let mut played = local.block_on(&runtime, async {
        let player = Player::new(&story, case.argument(1), platform, trace).await;
        // A failed step shows what came before it.
        let shown = ShownOnPanic(player.fake.log.clone());
        let log = player.fake.log.clone();
        let _lines = log.listen();
        for step in &story.steps {
            player.take(step).await;
        }
        player.manager.dispose();
        rest().await;
        player.engine.assert_all_played();
        std::mem::forget(shown);
        with_reports_last(with_numbered_ids(player.fake.log.take()), are_lists)
    });
    let mut take = |is_wanted: fn(&Value) -> bool| {
        [&mut played, &mut expected].map(|entries| -> Vec<Value> {
            entries.extract_if(.., |entry| is_wanted(entry)).collect()
        })
    };
    let ([answers, recorded_answers], [mut lines, recorded_lines]) =
        (take(is_ready_answer), take(is_first_line));
    if recorded_lines.is_empty() {
        // The original comes too late for a terminal that ended in its 100 ms.
        lines.retain(|line| {
            let at = line[0].as_f64().unwrap();
            let starts = |entry: &&Value| {
                entry[1] == "ask" && entry[2] == "spawn" && entry[3]["ptyId"] == line[2]["ptyId"]
            };
            let start = expected.iter().find(starts).unwrap();
            let ends = |entry: &Value| {
                (at..at + 100.0).contains(&entry[0].as_f64().unwrap())
                    && entry[1] == "event"
                    && entry[2] == "exit"
                    && entry[3] == start[3]["sessionId"]
            };
            !expected.iter().any(ends)
        });
    }
    assert_not_later(label, &played, &answers, &recorded_answers);
    assert_not_later(label, &played, &lines, &recorded_lines);
    for (index, (played, expected)) in played.iter().zip(&expected).enumerate() {
        let difference = first_difference(played, expected, "");
        assert!(
            difference.is_none(),
            "{label}, call {index}{}\n{played}\n{expected}",
            difference.unwrap()
        );
    }
    assert_eq!(played.len(), expected.len(), "{label}");
}

/// Where two values differ first, so that a long state shows only what is wrong with it.
fn first_difference(played: &Value, expected: &Value, at: &str) -> Option<String> {
    match (played, expected) {
        (Value::Array(left), Value::Array(right)) if left.len() == right.len() => {
            let mut pairs = left.iter().zip(right).enumerate();
            pairs.find_map(|(index, (left, right))| {
                first_difference(left, right, &format!("{at}[{index}]"))
            })
        }
        (Value::Object(left), Value::Object(right)) => {
            let names: IndexSet<&String> = left.keys().chain(right.keys()).collect();
            names
                .into_iter()
                .find_map(|name| match (left.get(name), right.get(name)) {
                    (Some(left), Some(right)) => {
                        first_difference(left, right, &format!("{at}.{name}"))
                    }
                    (left, right) => {
                        Some(format!("{at}.{name}: played {left:?}, recorded {right:?}"))
                    }
                })
        }
        _ => (played != expected).then(|| format!("{at}: played {played}, recorded {expected}")),
    }
}

struct ShownOnPanic(crate::testing::StoryLog);

impl Drop for ShownOnPanic {
    fn drop(&mut self) {
        let entries = self.0.take();
        for entry in &entries[entries.len().saturating_sub(6)..] {
            println!(
                "{}",
                entry.to_string().chars().take(400).collect::<String>()
            );
        }
    }
}

fn assert_all_play(name: &str, platform: Platform) {
    let mut failed = Vec::new();
    for (index, (case, recorded)) in super::load(name).iter().zip(outputs_of(name)).enumerate() {
        let label = format!("{name} case {index}");
        // Every case is played, so that a fault shows all it breaks.
        let play = AssertUnwindSafe(|| assert_plays(&label, case, &recorded, platform));
        if catch_unwind(play).is_err() {
            failed.push(index);
        }
    }
    assert!(failed.is_empty(), "{name}: cases {failed:?} differ");
}

#[test]
fn a_session_starts_works_and_ends_as_in_the_original() {
    assert_all_play("manager-first", Platform::Linux);
}

/// A prompt or a message that names another session is printed again by the agent. That id, or one of an earlier run
/// that is still on the screen, would let a later resume open somebody else's conversation.
#[test]
fn an_id_that_the_app_sent_is_never_taken_for_the_agents_own() {
    assert_all_play("newer/manager-sent-ids", Platform::Linux);
}

/// An agent that was expected to take the whole screen and draws without it may be typed to once its start is well past,
/// no question is open and its program is there. A text that goes out sooner answers a question or runs in the shell.
#[test]
fn types_to_an_agent_that_draws_without_the_whole_screen() {
    assert_all_play("newer/manager-input-ready", Platform::Linux);
}

/// Else the id that the task's earlier agent printed is taken for the one that is paused.
#[test]
fn a_pause_looks_for_an_id_in_what_its_own_run_printed() {
    assert_all_play("newer/manager-pauses", Platform::Linux);
    assert_all_play("newer/manager-lists-pauses", Platform::Linux);
    assert_all_play("newer/manager-pauses-windows", Platform::Windows);
}

/// A profile that takes longer than usual keeps its terminal. The start of an agent in it was ended after 30 s or two
/// minutes once, and the prompt was lost with it.
#[test]
fn a_shell_that_may_still_run_its_line_keeps_its_terminal() {
    assert_all_play("newer/manager-unrun-line", Platform::Linux);
    assert_all_play("newer/manager-slow-shells", Platform::Linux);
    assert_all_play("newer/manager-lists-slow-shells", Platform::Linux);
    assert_all_play("newer/manager-slow-shells-windows", Platform::Windows);
}

#[test]
fn what_the_terminal_host_tells_reaches_the_app() {
    assert_all_play("manager-host-events", Platform::Linux);
}

#[test]
fn an_agent_is_waited_for_and_stays_hidden_until_its_task_takes_it() {
    assert_all_play("manager-readiness", Platform::Linux);
}

/// The recordings allow both, at once and at the original's next look.
#[test]
fn what_the_host_tells_counts_in_that_moment_and_moves_no_look() {
    let case = &super::load("manager-readiness")[3];
    let trace = outputs_of("manager-readiness")[3]["engine"].clone();
    let mut story: Story = case.argument(0);
    story.steps.truncate(1);
    let reads =
        json!(["host", { "type": "pasteMode", "sessionId": "session-1", "bracketed": true }]);
    let steps = [
        json!(["wait", 40]),
        reads.clone(),
        json!(["call", "awaitInputReady", "session-1", 150]),
        json!(["call", "awaitAltScreen", "session-1", 150]),
        // Their time is over at 190 ms, and the original looks at 240.
        json!(["wait", 155]),
        reads,
        json!(["wait", 5]),
        json!(["host", { "type": "altScreen", "sessionId": "session-1", "inAltScreen": true }]),
    ];
    let steps = steps.map(|step| serde_json::from_value::<Step>(step).unwrap());
    story.steps.extend(steps);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let log = LocalSet::new().block_on(&runtime, async {
        let trace = serde_json::from_value(trace).unwrap();
        let player = Player::new(&story, case.argument(1), Platform::Linux, trace).await;
        for step in &story.steps {
            player.take(step).await;
        }
        rest().await;
        player.fake.log.take()
    });
    let times = |is_wanted: fn(&Value) -> bool| -> Vec<f64> {
        let wanted = log.iter().filter(|entry| is_wanted(entry));
        wanted.map(|entry| entry[0].as_f64().unwrap()).collect()
    };
    assert_eq!(times(is_first_line), [40.0]);
    assert_eq!(times(is_ready_answer), [200.0, 200.0]);
}

#[test]
fn an_agent_is_followed_through_its_own_files() {
    assert_all_play("manager-files", Platform::Linux);
}

#[test]
fn a_session_id_that_is_late_or_never_comes_is_looked_into() {
    assert_all_play("manager-late-ids", Platform::Linux);
}

/// The recorded stories of an agent that started with no prompt. A look for its conversation asks this before it takes
/// that of another session.
#[test]
fn a_session_had_a_prompt_once_somebody_typed_or_the_agent_told_of_one() {
    let name = "manager-late-ids";
    let mut told = Vec::new();
    for (case, recorded) in super::load(name).iter().zip(outputs_of(name)) {
        let raw: Value = case.argument(0);
        let start = &raw["steps"][0][1];
        if raw["agent"]["idAtFirstPrompt"] != true || start["openingPrompt"] != "none" {
            continue;
        }
        let story: Story = case.argument(0);
        let is_before_the_wait = |step: &&Step| step.name() != "wait";
        let steps: Vec<&Step> = story.steps.iter().take_while(is_before_the_wait).collect();
        let (starts, prompts) = steps.split_at(2);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        LocalSet::new().block_on(&runtime, async {
            let trace = serde_json::from_value(recorded["engine"].clone()).unwrap();
            let player = Player::new(&story, case.argument(1), Platform::Linux, trace).await;
            let link = Link(Rc::downgrade(&player.manager));
            let session = start["id"].as_str().unwrap();
            for step in starts {
                player.take(step).await;
            }
            assert!(!link.may_have_been_prompted(session));
            let mut is_prompted = false;
            for step in prompts {
                player.take(step).await;
                is_prompted = true;
            }
            assert_eq!(link.may_have_been_prompted(session), is_prompted);
            told.push(is_prompted);
        });
    }
    assert_eq!(told, [false, true, true, true]);
}

#[test]
fn a_launch_is_judged() {
    assert_all_play("manager-launches", Platform::Linux);
}

#[test]
fn a_terminal_has_the_size_that_who_shows_it_needs() {
    assert_all_play("manager-grids", Platform::Linux);
}

#[test]
fn a_turn_knows_where_its_conversation_began() {
    assert_all_play("manager-anchors", Platform::Linux);
}

#[test]
fn starts_wait_for_a_slot_and_a_place_in_their_column() {
    assert_all_play("manager-queue", Platform::Linux);
}

#[test]
fn what_is_typed_says_something_of_its_session() {
    assert_all_play("manager-typed", Platform::Linux);
}

#[test]
fn sessions_end_pause_and_leave() {
    assert_all_play("manager-endings", Platform::Linux);
}

#[test]
fn the_programs_of_a_task_are_found_and_ended() {
    assert_all_play("manager-programs", Platform::Linux);
}

#[test]
fn a_session_on_a_host_runs_there() {
    assert_all_play("manager-remote", Platform::Linux);
}

/// The task's next start waits for such a terminal or ends it. One that counts as let go and is not would end an
/// agent at work, and one that is missed holds the task for ever.
#[test]
fn a_terminal_on_a_host_that_was_let_go_is_known_and_ended() {
    assert_all_play("newer/manager-let-go", Platform::Linux);
}

/// A command that ended on a host and is still held keeps its task from moving on.
#[test]
fn a_background_shell_is_held_until_its_end_is_known() {
    assert_all_play("newer/manager-shells-held", Platform::Linux);
    assert_all_play("newer/manager-lists-shells-held", Platform::Linux);
}

#[test]
fn a_slow_start_is_judged_by_what_it_printed() {
    assert_all_play("manager-slow-starts", Platform::Linux);
}

#[test]
fn a_limit_counts_to_the_millisecond() {
    assert_all_play("manager-limits", Platform::Linux);
}

#[test]
fn a_start_is_refused_or_takes_over_as_in_the_original() {
    assert_all_play("manager-starts", Platform::Linux);
}

#[test]
fn sessions_on_windows_and_inside_wsl_go_as_in_the_original() {
    assert_all_play("manager-windows", Platform::Windows);
}

#[test]
fn long_lists_of_random_steps_end_as_in_the_original() {
    assert_all_play("manager-lists", Platform::Linux);
}

#[test]
fn an_answer_that_comes_late_still_counts() {
    assert_all_play("manager-late", Platform::Linux);
}

#[test]
fn a_late_answer_that_nobody_can_read_is_reported_once_and_told_to_nobody() {
    let task = json!({ "id": "00000001-0000-0000-0000-000000000000", "worktreePath": null });
    let options = json!({ "stop": true, "caller": "done_move" });
    for asks in [
        json!(["stops", 4242, "start-4242"]),
        json!([
            "call",
            "stopProcessByCreationTime",
            4242,
            1_700_000_000_000_i64
        ]),
        json!(["reap", "/project", [task], options]),
    ] {
        a_late_answer_is_reported_once(&asks);
    }
}

fn a_late_answer_is_reported_once(asks: &Value) {
    let timeout = json!([{ "fails": "timeout" }]);
    let late = json!(["late", "zebra-marker"]);
    let story = json!({
        "agent": null,
        "hostPid": 500,
        "answers": { "stopReportedProcess": timeout, "reapTaggedProcesses": timeout },
        "steps": [asks, late, asks, late],
    });
    let story: Story = serde_json::from_value(story).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let log = LocalSet::new().block_on(&runtime, async {
        let player = Player::new(&story, BTreeMap::new(), Platform::Linux, Vec::new()).await;
        for step in &story.steps {
            player.take(step).await;
        }
        player.fake.log.take()
    });
    let of_answer =
        |entry: &&Value| entry[1] == "report" && entry[5]["stage"] == "late_reap_answer";
    let reports: Vec<_> = log.iter().filter(of_answer).collect();
    assert_eq!(reports.len(), 1, "{log:?}");
    let report = reports[0].to_string();
    assert!(report.contains("session_manager"), "{report}");
    assert!(!report.contains("zebra-marker"), "{report}");
    let is_told = |entry: &Value| entry[1] == "late outcome" || entry[1] == "late entries";
    assert!(!log.iter().any(is_told), "{log:?}");
}
