//! Whole stories of the session manager, over a terminal host that the story plays.

mod calls;
mod events;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_activity_tracking::background_shell::{OutputFileSample, OutputFiles};
use kangentic_activity_tracking::{ActivityEngine, CommandReader, TraceFiles, TraceRecorder};
use kangentic_agent_common::agent::cli_identity::CliIdentities;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::hooks::HookNode;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_port_fixtures::Case;
use kangentic_pty_host::client::PtyHostClient;
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::{
    HookBridges, HookEvent, PlanApproval, PlanApprovalQuestion, WslHooks,
};
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::{McpRelay, RelayAnswer, RelayHttp, RelayPost};
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use kangentic_pty_output::process_tag::tag::WslShellSpec;
use kangentic_pty_output::process_tag::wsl::{WslReap, WslReapTask};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::task::LocalSet;

use self::calls::{Reply, call, failure};
use crate::agent::SessionAgent;
use crate::events::Subscription;
use crate::manager::{
    DistroReaper, ManagerParts, RESTING_GRID_DELAY, SessionManager, StartInput, TaskFoldersOnDisk,
};
use crate::reports::history_view::HistoryViewReports;
use crate::reports::launch::{LaunchParts, LaunchReporter, describe_timeout};
use crate::reports::task_reap::TaskReapReporter;
use crate::terminal_trace::TerminalTrace;
use crate::testing::agent::FakeAgent;
use crate::testing::disk::MemoryDisk;
use crate::testing::engine_replay::ReplayedEngine;
use crate::testing::host::{PlayedAnswers, PlayedHost};
use crate::testing::outside::{FakeOutside, Step};
use crate::testing::shutdown::FakeShutdown;
use crate::testing::{FakeMain, ManualClock, rest};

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

impl DistroReaper for Unused {
    fn reap(
        &self,
        _: WslShellSpec,
        _: Vec<WslReapTask>,
        _: Rc<dyn Fn(&str) -> bool>,
    ) -> futures_util::future::LocalBoxFuture<'static, WslReap> {
        panic!("no distro is looked at here")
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

impl OutputFiles for Unused {
    fn sample(&self, _: &std::path::Path) -> Option<OutputFileSample> {
        None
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

struct Player {
    fake: FakeMain,
    outside: FakeOutside,
    host: Arc<PlayedHost>,
    processes: Arc<PlayedProcesses>,
    manager: Rc<SessionManager>,
    engine: Rc<ReplayedEngine>,
    agent: Option<FakeAgent>,
    _listening: Vec<Subscription>,
}

impl Player {
    async fn new(
        story: &Story,
        files: BTreeMap<String, String>,
        platform: Platform,
        trace: Vec<Vec<Value>>,
    ) -> Self {
        let disk = Arc::new(MemoryDisk::new(files));
        let fake = FakeMain::on_local_set(disk.clone());
        let outside = FakeOutside::new(&fake);
        let main = fake.main();
        let host = PlayedHost::new(
            fake.log.clone(),
            fake.timers.clone(),
            story.answers.clone(),
            story.host_pid,
        );
        let processes = Arc::<PlayedProcesses>::default();
        let off_main = Arc::new(OffMain::new(processes.clone(), platform, None));
        let hook_node = Arc::new(HookNode::new(
            off_main.clone(),
            disk.clone(),
            Arc::new(|_| no_program()),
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
        let log = fake.log.clone();
        let parts = ManagerParts {
            host: client,
            host_gap: outside.gap(),
            report_host_error: Box::new(move |code, error| {
                log.note(json!(["host error", code, error]));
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
            reaps: TaskReapReporter::new(
                main.clone(),
                outside.errors(),
                outside.usage(),
                outside.gap(),
                platform,
            ),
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
            distros: Rc::new(Unused),
            task_folders: Arc::new(TaskFoldersOnDisk(disk)),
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
            shell_output_files: Rc::new(Unused),
            debug_snapshots: None,
            platform,
            arch: "x64",
            home: "/home/dev".to_owned(),
            main_pid: 1000,
            resting_grid_delay: RESTING_GRID_DELAY,
            main,
        };
        let engine: RefCell<Option<Rc<ReplayedEngine>>> = RefCell::default();
        let manager = SessionManager::new(parts, |owner| {
            let replayed = ReplayedEngine::new(trace, fake.timers.clone(), owner);
            engine.replace(Some(replayed.clone()));
            replayed as Rc<dyn ActivityEngine>
        });
        manager.set_shell(Some("/bin/bash".to_owned()));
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
            agent: story.agent.clone().map(|agent| agent.with_log(&fake.log)),
            engine: engine.take().unwrap(),
            fake,
            outside,
            host,
            processes,
            manager,
            _listening: listening,
        }
    }

    /// `inputOf` of the recorder.
    fn start_input(&self, given: Map<String, Value>) -> StartInput {
        let mut input = json!({
            "taskId": "task-0001", "projectId": "project-1", "cwd": "/project", "startPath": "board",
            "command": "claude --resume abc",
        });
        let fields = input.as_object_mut().unwrap();
        fields.extend(given);
        let is_bare = fields.shift_remove("bare").is_some();
        let agent = self.agent.clone().filter(|_| !is_bare);
        StartInput {
            agent: agent.map(|agent| Rc::new(agent) as Rc<dyn SessionAgent>),
            input: serde_json::from_value(input).unwrap(),
            rebuild_command: None,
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
            "gone" => {
                let gone = step
                    .values()
                    .iter()
                    .map(|pid| u32::try_from(pid.as_u64().unwrap()).unwrap());
                self.processes.0.lock().unwrap().extend(gone);
            }
            "down" => self.host.go_down(),
            "up" => self.host.come_up(step.get(1)),
            "late" => self.host.answer_late(step.get(1)),
            "answers" => self.host.set_answers(step.text(1), step.get(2)),
            "call" => self.answered(step.text(1), call(manager, step, 1)),
            "wait" => self.fake.advance_on_local_set(step.get(1)).await,
            other => panic!("{other} is not a step here"),
        }
        rest().await;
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

/// What the original did in each case: `{ calls, engine }`. The engine plays its part back.
fn outputs_of(name: &str) -> Vec<Value> {
    let file = format!("{}/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let recording: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let cases = recording["cases"].as_array().unwrap().iter();
    cases.map(|case| case["output"].clone()).collect()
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
    let local = LocalSet::new();
    let played = local.block_on(&runtime, async {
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
        player.fake.log.take()
    });
    for (index, (played, expected)) in played.iter().zip(&expected).enumerate() {
        assert_eq!(played, expected, "{label}, call {index}");
    }
    assert_eq!(played.len(), expected.len(), "{label}");
}

struct ShownOnPanic(crate::testing::StoryLog);

impl Drop for ShownOnPanic {
    fn drop(&mut self) {
        for entry in self.0.take() {
            println!("{entry}");
        }
    }
}

fn assert_all_play(name: &str, platform: Platform) {
    for (index, (case, recorded)) in super::load(name).iter().zip(outputs_of(name)).enumerate() {
        assert_plays(&format!("{name} case {index}"), case, &recorded, platform);
    }
}

#[test]
fn a_session_starts_works_and_ends_as_in_the_original() {
    assert_all_play("manager-first", Platform::Linux);
}
