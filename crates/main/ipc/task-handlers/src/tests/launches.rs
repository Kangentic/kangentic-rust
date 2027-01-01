//! `AppLaunches`: what the messages here ask of a start reaches the real starts of `kangentic-ipc-task-lifecycle`, with
//! what was asked. The agents and terminals are stand-ins, and no program runs.

use std::cell::RefCell;
use std::future::{Future, poll_fn, ready};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliTargets;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::node_path::ProcessDirectory;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;
use kangentic_agent_launch::launch::ShimLauncher;
use kangentic_agent_launch::plan_approval::PlanApprovalSpawns;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_automations::adapters::{RunScriptAdapter, WebhookAdapter};
use kangentic_automations::held_messages::{HeldMessages, HeldParts};
use kangentic_automations::turn_end::{
    AgentMessages, MessageParts, RecapTurns, TurnEndPasses, TypedMessages,
};
use kangentic_automations::{
    AbortController, AbortSignal, AutomationAgent, AutomationFailureNotices, AutomationRegistry,
    AutomationRunner, BackgroundCalls, ConditionCheckLimits, ConditionCheckResult, ConditionChecks,
    SentMessageRuns,
};
use kangentic_git_core::history::base_ref::BaseRef;
use kangentic_git_core::process::fetch_throttle::FetchedBranch;
use kangentic_i18n::Locale;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::{
    LaunchReports, PreflightFailure, SpawnFailureStep,
};
use kangentic_ipc_task_lifecycle::app::{TaskLock, TaskLocks};
use kangentic_ipc_task_lifecycle::automations::background_call_sink::BackgroundCallSink;
use kangentic_ipc_task_lifecycle::messages::auto_command_outcome::AutoCommandOutcomes;
use kangentic_ipc_task_lifecycle::projects::pending_conversation_expired::PendingConversationExpired;
use kangentic_ipc_task_lifecycle::tasks::task_profile::BoardProfileList;
use kangentic_ipc_task_lifecycle::worktrees::task_git::TaskGit;
use kangentic_ipc_task_lifecycle::worktrees::task_git::notices::SpawnNotices;
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::{
    Creation, EarlyStart, Held, LockRequest, OnProgress, ProjectWorktrees, TaskWorktrees, Work,
};
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_shared_types::{
    AutomationTrigger, BoardProfile, ColumnAutomation, LaunchStartPath, Swimlane, Task,
};
use kangentic_transition_engine::cleanup::cleanup_outside::SessionEnds;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_transition_engine_session_startup::StartupWorktrees;
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

use super::bench::Bench;
use super::fake_disk::FakeDisk;
use super::start_world::{
    APP, FakeGit, FakeUsage, FakeWorker, NoPrograms, NoReports, NoTags, NoWebhooks, Outside,
    is_slash_command,
};
use super::world::{FakeApp, World};
use crate::agents::agent_spawn::{
    AgentSpawns, AppStarts, AutoSpawns, ProjectEngines, ProjectVerifiers, StartServices,
};
use crate::app::{Background, Failure, McpConnection, ToolServer};
use crate::messages::owed_message_delivery::OwedMessages;
use crate::sessions::launches::{AgentLaunches, EntryStart, StartFailures, TaskProject};
use crate::sessions::launches_in_app::AppLaunches;

const TASK: &str = "task-1234567890";
const TO_DO: &str = "00000000-0000-4000-8000-000000000001";
const EXECUTING: &str = "00000000-0000-4000-8000-000000000003";
const PLATFORM: Platform = Platform::Linux;

impl BoardProfileList for FakeApp {
    fn list(&self, _: Option<&str>) -> Result<Vec<BoardProfile>, Failure> {
        Ok(Vec::new())
    }
}

impl LaunchReports for FakeApp {
    fn preflight(&self, failure: PreflightFailure<'_>) {
        self.bench.log(json!([
            "preflight",
            failure.cause,
            failure.error.to_string(),
            failure.agent,
            failure.start_path,
            failure.already_counted
        ]));
    }
}

impl TaskLocks for FakeApp {
    fn lock(&self, _: &str) -> LocalBoxFuture<'static, TaskLock> {
        Box::pin(ready(Box::new(()) as TaskLock))
    }
}

impl SessionEnds for FakeApp {
    fn kill(&self, _: &str) -> Result<(), Caught> {
        unreachable!()
    }

    fn await_exit(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        unreachable!()
    }

    fn remove(&self, _: &str) -> Result<(), Caught> {
        unreachable!()
    }
}

impl ToolServer for FakeApp {
    fn connection(&self, _: &str) -> Option<McpConnection> {
        None
    }
}

/// A folder that is no git repository, so a start asks git for nothing more. A worktree that is asked for is not made.
struct NoRepository;

impl StartupWorktrees for NoRepository {
    fn is_taken<'a>(&'a self, _: &'a str, _: &'a Task) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        unreachable!()
    }

    fn may_have_worktree<'a>(
        &'a self,
        _: &'a Task,
        _: &'a str,
        _: bool,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(ready(false))
    }

    fn local_branch_sha<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Option<String>> {
        unreachable!()
    }
}

impl TaskWorktrees for NoRepository {
    fn is_on_host(&self, _: &str) -> bool {
        false
    }

    fn is_creation_in_flight(&self, _: &str) -> bool {
        false
    }

    fn run_creation(
        &self,
        _: &str,
        _: Option<CancellationToken>,
        _: Creation,
    ) -> Work<'static, EarlyStart> {
        Box::pin(ready(Ok(None)))
    }

    fn register_background_setup(&self, _: &str, _: CancellationToken) -> Held {
        unreachable!()
    }

    fn avoid_folder_of_another_task<'a>(
        &'a self,
        _: &'a mut Task,
        _: &'a str,
    ) -> LocalBoxFuture<'a, ()> {
        unreachable!()
    }

    fn prepare_stale_worktree<'a>(
        &'a self,
        _: &'a Task,
        _: &'a str,
        _: bool,
        _: Option<OnProgress>,
    ) -> LocalBoxFuture<'a, ()> {
        unreachable!()
    }

    fn manager<'a>(&'a self, _: &'a str) -> Work<'a, Rc<dyn ProjectWorktrees>> {
        unreachable!()
    }

    fn lock(&self, _: &str, _: LockRequest) -> Work<'static, Held> {
        unreachable!()
    }

    fn is_git_repo<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(ready(false))
    }

    fn has_commits<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, bool> {
        unreachable!()
    }

    fn classify_base_ref<'a>(&'a self, _: &'a str, _: &'a str) -> LocalBoxFuture<'a, BaseRef> {
        unreachable!()
    }

    fn fetch<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<CancellationToken>,
    ) -> LocalBoxFuture<'a, FetchedBranch> {
        unreachable!()
    }

    fn ref_resolves_locally<'a>(&'a self, _: &'a str, _: &'a str) -> LocalBoxFuture<'a, bool> {
        unreachable!()
    }

    fn preferred_start_point<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<String>,
    ) -> LocalBoxFuture<'a, Option<String>> {
        unreachable!()
    }

    fn git<'a>(&'a self, _: &'a str, _: &'a [&'a str]) -> Work<'a, String> {
        unreachable!()
    }

    fn git_briefly<'a>(
        &'a self,
        _: &'a str,
        _: &'a [&'a str],
        _: Option<CancellationToken>,
    ) -> Work<'a, String> {
        unreachable!()
    }
}

/// Work that may ask the disk, which tokio does on a thread of its own. Here is only one, so what is put behind a
/// question ends after it.
fn after_the_disk<Done: 'static>(
    runtime: &Rc<Runtime>,
    mut work: LocalBoxFuture<'static, Done>,
) -> LocalBoxFuture<'static, Done> {
    let runtime = runtime.clone();
    Box::pin(poll_fn(move |context| {
        let _entered = runtime.enter();
        let (over, is_over) = mpsc::channel::<()>();
        runtime.spawn_blocking(move || is_over.recv());
        let polled = work.poll_unpin(context);
        drop(over);
        if polled.is_pending() {
            let (asked, answered) = mpsc::channel();
            runtime.spawn_blocking(move || asked.send(()).unwrap());
            answered.recv().unwrap();
        }
        polled
    }))
}

struct AsksTheDisk {
    bench: Rc<Bench>,
    runtime: Rc<Runtime>,
}

impl Background for AsksTheDisk {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.bench.spawn(after_the_disk(&self.runtime, work));
    }
}

struct Started {
    bench: Rc<Bench>,
    fake: Rc<FakeApp>,
    runtime: Rc<Runtime>,
    launches: AppLaunches,
}

/// A project `p` at `/p` whose columns have only the rows a test gives them, and one task in the column the agent
/// works in. The app is put together as `crates/app` puts it together.
fn a_world(rows: &[String], answers: Value) -> Started {
    let card = format!(
        "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id) \
         VALUES ('{TASK}', 'Fix it', '{EXECUTING}', 0, 't', 't', 12)"
    );
    let mut statements = vec!["DELETE FROM column_automations".to_owned(), card];
    statements.extend_from_slice(rows);
    let world: World = serde_json::from_value(json!({
        "open": { "id": "p", "path": "/p" },
        "projects": [{ "id": "p", "path": "/p" }],
        "sql": { "p": statements },
        "answers": answers,
    }))
    .unwrap();

    let bench = Bench::new();
    let fake = FakeApp::new(&bench, world);
    APP.set(Some(fake.clone()));
    let outside = Outside::new(&fake);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_time()
        .build()
        .unwrap();
    let runtime = Rc::new(runtime);
    let background = Rc::new(AsksTheDisk {
        bench: bench.clone(),
        runtime: runtime.clone(),
    });
    let disk = Arc::new(FakeDisk::default());
    disk.put("/p/.git/HEAD", "");
    let off_main = Arc::new(OffMain::new(Arc::new(NoPrograms), PLATFORM, None));
    let nothing_runs = Arc::new(|_args, _timeout| {
        let none = ExecOutput {
            stdout: String::new(),
            stderr: String::new(),
        };
        Box::pin(async move { Ok(none) }) as _
    });
    let distros = Arc::new(WslDistros::new(nothing_runs, Arc::new(SystemClock)));
    let cli_targets = Arc::new(CliTargets::new(
        off_main.clone(),
        distros,
        Arc::new(NoTags),
        PLATFORM,
    ));
    let timers = &bench.timers;
    let recaps = RecapTurns::new(timers.clone());
    let passes = TurnEndPasses::new(Rc::default());
    let typed = TypedMessages::new(fake.clone(), outside.clone(), bench.clone());
    typed.set_observer(Some(outside.clone()));
    let typing = AgentMessages::new(MessageParts {
        sessions: outside.clone(),
        turns: outside.clone(),
        keys: outside.clone(),
        terminal: outside.clone(),
        paste_errors: outside.clone(),
        rules: outside.clone(),
        passes: passes.clone(),
        timers: timers.clone(),
        background: background.clone(),
    });
    let held = HeldMessages::new(HeldParts {
        databases: fake.clone(),
        stamps: bench.clone(),
        variables: outside.clone(),
        reports: fake.clone(),
        messages: typing.clone(),
        recaps: recaps.clone(),
    });
    let notices = Rc::new(SpawnNotices {
        state: fake.clone(),
        window: fake.clone(),
        open: fake.clone(),
        launches: fake.clone(),
        timers: timers.clone(),
        expired: Rc::new(PendingConversationExpired::default()),
        warned: RefCell::default(),
    });
    let sent_runs = Rc::new(SentMessageRuns::new(fake.clone()));
    let log = fake.clone();
    let progress = SpawnProgress::new(
        timers.clone(),
        Rc::new(move |task_id, label| {
            log.tell("send", json!(["task:spawnProgress", task_id, label]))
        }),
    );
    let calls = BackgroundCalls::new(
        Rc::new(BackgroundCallSink {
            repos: fake.repos(),
            reports: fake.clone(),
        }),
        background.clone(),
        bench.clone(),
        timers.clone(),
    );
    let agent = AutomationAgent::new(outside.clone(), outside.clone(), outside.clone(), calls);
    let engines = ProjectEngines {
        repos: fake.repos(),
        settings: outside.clone(),
        board: outside.clone(),
        tools: fake.clone(),
        starts: StartServices {
            timers: timers.clone(),
            agents: outside.clone(),
            sessions: outside.clone(),
            accounts: outside.clone(),
            hosts: outside.clone(),
            apps: Rc::new(AppStarts {
                host: outside.clone(),
                worker: Arc::new(FakeWorker),
                git: FakeGit,
                notices: notices.clone(),
                recaps: recaps.clone(),
                typed,
            }),
            holds: Rc::new(CommandHolds {
                plan_approvals: Arc::new(PlanApprovalSpawns::new()),
                reporter: Arc::new(ChokepointReporter::new("handler_step", Arc::new(NoReports))),
                settle_host_files: Box::new(|_| {}),
            }),
            is_slash_command: Rc::new(is_slash_command),
            shims: Arc::new(ShimLauncher::new(
                off_main,
                disk.clone(),
                Arc::new(Environment::default),
                PLATFORM,
            )),
            cli_targets,
            disk: SessionDisk {
                files: disk.clone(),
                platform: PLATFORM,
            },
            app_folder: Rc::new(ProcessDirectory),
        },
        runner: AutomationRunner {
            registry: Rc::new(AutomationRegistry::with_all(
                RunScriptAdapter {
                    find_helper: Rc::new(|| None),
                    off_main: Arc::new(OffMain::new(Arc::new(NoPrograms), PLATFORM, None)),
                    platform: PLATFORM,
                    timers: timers.clone(),
                    background: background.clone(),
                },
                WebhookAdapter {
                    webhooks: Rc::new(NoWebhooks),
                },
            )),
            databases: fake.clone(),
            timers: timers.clone(),
            stamps: bench.clone(),
            sent_runs: sent_runs.clone(),
            paste_errors: outside.clone(),
            reports: fake.clone(),
        },
        checks: ConditionChecks::new(Rc::new(agent)),
    };
    let verifiers = ProjectVerifiers {
        repos: fake.repos(),
        agents: outside.clone(),
        timers: timers.clone(),
    };
    let outcomes = AutoCommandOutcomes {
        repos: fake.repos(),
        window: fake.clone(),
        reports: fake.clone(),
    };
    let spawns = AgentSpawns {
        engines,
        verifiers,
        variables: outside.clone(),
        profiles: fake.clone(),
        workflows: fake.clone(),
        sessions: outside.clone(),
        held,
        typing,
        messages: outside.clone(),
        owed: OwedMessages {
            repos: fake.repos(),
            sessions: outside.clone(),
            outcomes,
            sent_runs,
            messages: outside.clone(),
        },
        passes,
        recaps,
        replies: outside.clone(),
        commits: outside.clone(),
        notices: outside.clone(),
        failures: Rc::new(AutomationFailureNotices::new(timers.clone())),
        failure_window: fake.clone(),
        blocked: notices.clone(),
        launches: fake.clone(),
        usage: Arc::new(FakeUsage),
        progress: progress.clone(),
        background: background.clone(),
        reports: fake.clone(),
    };
    let git = TaskGit {
        repos: fake.repos(),
        settings: outside.clone(),
        profiles: fake.clone(),
        sessions: outside.clone(),
        worktrees: Rc::new(NoRepository),
        spares: None,
        files: disk,
        platform: PLATFORM,
        progress,
        notices,
        messages: Rc::new(spawns.held.clone()),
        timers: timers.clone(),
        background,
        reports: fake.clone(),
        locale: Rc::new(Locale::default),
    };
    let autos = AutoSpawns {
        spawns: spawns.clone(),
        git: git.clone(),
        locks: fake.clone(),
        resumes: outside,
    };
    Started {
        bench,
        fake,
        runtime,
        launches: AppLaunches { spawns, git, autos },
    }
}

impl Started {
    /// What the work answers, once nothing more can go on.
    fn answer_of<Done: 'static>(&self, work: impl Future<Output = Done> + 'static) -> Done {
        let answer: Rc<RefCell<Option<Done>>> = Rc::default();
        let heard = answer.clone();
        let work = after_the_disk(&self.runtime, Box::pin(work));
        self.bench.spawn(Box::pin(async move {
            *heard.borrow_mut() = Some(work.await);
        }));
        self.bench.settle();
        answer.take().expect("the work has not ended")
    }

    fn task(&self) -> Task {
        let repos = self.fake.repos();
        let repos = repos.of(Some("p")).unwrap();
        repos.tasks().get_by_id(TASK).unwrap().unwrap()
    }

    fn lane(&self) -> Swimlane {
        let repos = self.fake.repos();
        let repos = repos.of(Some("p")).unwrap();
        repos.swimlanes().get_by_id(EXECUTING).unwrap().unwrap()
    }

    fn rows(&self) -> Vec<ColumnAutomation> {
        let repos = self.fake.repos();
        let repos = repos.of(Some("p")).unwrap();
        let rows = repos
            .automations()
            .get_for_trigger(EXECUTING, AutomationTrigger::Enter);
        rows.unwrap()
    }
}

fn project() -> TaskProject {
    TaskProject {
        id: "p".to_owned(),
        path: Some("/p".to_owned()),
    }
}

fn a_row(id: &str, kind: &str, config: &Value, condition: Option<&str>) -> String {
    let condition = condition.map_or_else(|| "NULL".to_owned(), |text| format!("'{text}'"));
    format!(
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, config_json, condition, \
         created_at, updated_at) VALUES ('{id}', '{EXECUTING}', 'Row {id}', '{kind}', 'enter', 0, '{config}', \
         {condition}, 't', 't')"
    )
}

/// The session of the task, which was paused and has a conversation to go on with.
fn a_paused_session() -> String {
    format!(
        "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, status, suspended_at, \
         suspended_by, agent_session_id, permission_mode) VALUES ('old', '{TASK}', 'claude_agent', 'claude', \
         '/p', '2026-12-01T00:00:00.000Z', 'suspended', '2026-12-02T00:00:00.000Z', 'system', \
         'conversation-1', 'default')"
    )
}

fn named<'a>(events: &'a [Value], name: &str) -> Vec<&'a Value> {
    events.iter().filter(|event| event[0] == name).collect()
}

/// The conditions of the rows a task would meet are asked of the agent the settings name. When it cannot answer, the
/// caller hears why nothing was checked.
// runs-here: every agent and terminal is a stand-in that writes down what it was asked.
#[test]
fn the_conditions_of_a_column_are_asked_of_its_agent() {
    for can_answer in [true, false] {
        let answers = json!({
            "agents": { "claude": { "answers": can_answer } },
            "config": { "automation": { "agent": "claude" } },
            "answer": "C1: yes - it is",
        });
        let notice = json!({ "title": "Look", "body": "here" });
        let world = a_world(
            &[a_row("told", "notify", &notice, Some("It is Friday"))],
            answers,
        );
        let check = world
            .launches
            .condition_check(&project(), &world.task(), &world.lane());
        let rows = world.rows();
        let checked: Result<ConditionCheckResult, Failure> =
            world.answer_of(async move { check(rows, ConditionCheckLimits::default()).await });
        let checked = checked.unwrap();
        let events = world.bench.events();
        if can_answer {
            assert!(checked.unwrap().contains_key("told"));
            assert_eq!(named(&events, "answer").len(), 1, "{events:?}");
        } else {
            assert!(!checked.unwrap_err().reason.is_empty());
            assert!(named(&events, "answer").is_empty(), "{events:?}");
        }
    }
}

/// `spawnAgent` for a task that came to its column while it was paused: its conversation goes on with what was
/// given to go on with, and a column's message takes that place unless it is to be left out.
// runs-here: every agent and terminal is a stand-in that writes down what it was asked.
#[test]
fn a_paused_task_that_enters_a_column_goes_on_with_what_was_asked() {
    for suppress_auto_command in [false, true] {
        let message = json!({ "message": "Look", "mode": "immediate" });
        let world = a_world(
            &[
                a_paused_session(),
                a_row("sent", "send_message", &message, None),
            ],
            json!({}),
        );
        let start = EntryStart {
            project: project(),
            task: world.task(),
            from_swimlane_id: Some(TO_DO.to_owned()),
            to_lane: world.lane(),
            suppress_auto_command,
            continuation_prompt: Some("Go on".to_owned()),
            start_path: Some(LaunchStartPath::Board),
            signal: AbortSignal::default(),
        };
        let launches = world.launches.clone();
        world
            .answer_of(async move { launches.enter(start).await })
            .unwrap();
        let events = world.bench.events();
        let built = named(&events, "build");
        assert_eq!(built.len(), 1, "{events:?}");
        assert_eq!(built[0][2], "resume", "{events:?}");
        let opens_on = if suppress_auto_command {
            "Go on"
        } else {
            "Look"
        };
        assert_eq!(built[0][4], opens_on, "{events:?}");
    }
}

/// A move that was called off before the start reaches the agent starts none.
// runs-here: every agent and terminal is a stand-in that writes down what it was asked.
#[test]
fn a_paused_task_whose_move_was_called_off_gets_no_agent() {
    let world = a_world(&[a_paused_session()], json!({}));
    let controller = AbortController::new();
    controller.abort();
    let start = EntryStart {
        project: project(),
        task: world.task(),
        from_swimlane_id: None,
        to_lane: world.lane(),
        suppress_auto_command: false,
        continuation_prompt: None,
        start_path: None,
        signal: controller.signal().clone(),
    };
    let launches = world.launches.clone();
    let entered = world.answer_of(async move { launches.enter(start).await });
    assert!(entered.is_err());
    let events = world.bench.events();
    for start in ["build", "spawn"] {
        assert!(named(&events, start).is_empty(), "{events:?}");
    }
}

/// A start that the user asked for starts the agent in a column that starts none by itself.
// runs-here: every agent and terminal is a stand-in that writes down what it was asked.
#[test]
fn a_start_the_user_asked_for_reaches_the_column_that_starts_none_by_itself() {
    let rows = [format!(
        "UPDATE swimlanes SET auto_spawn = 0 WHERE id = '{EXECUTING}'"
    )];
    let world = a_world(&rows, json!({}));
    let task = world.task();
    let launches = world.launches.clone();
    world
        .answer_of(async move {
            launches
                .start_explicitly("p", &task, EXECUTING, LaunchStartPath::Board)
                .await
        })
        .unwrap();
    let events = world.bench.events();
    assert_eq!(named(&events, "spawn").len(), 1, "{events:?}");
}

/// An agent that works on another computer gets no worktree here, and the card says so.
// runs-here: every agent and terminal is a stand-in that writes down what it was asked.
#[test]
fn a_task_of_an_agent_elsewhere_gets_no_worktree() {
    let elsewhere = json!({ "claude": { "mode": "remote", "workingDirectory": null } });
    let answers = json!({ "config": { "agent": { "execution": elsewhere } } });
    let world = a_world(&[], answers);
    let (task, launches) = (world.task(), world.launches.clone());
    world
        .answer_of(async move {
            let signal = AbortSignal::default();
            launches
                .ensure_worktree(&project(), &task, Rc::new(|_: &str| {}), &signal)
                .await
        })
        .unwrap();
    let task = serde_json::to_value(world.task()).unwrap();
    assert_eq!(task["worktree_skip_reason"], "remote-agent");
}

/// What failed before an agent started is counted with its cause, its agent and where it was started from.
// runs-here: every agent and terminal is a stand-in that writes down what it was asked.
#[test]
fn a_failure_before_a_start_is_counted_with_what_was_said_of_it() {
    let world = a_world(&[], json!({}));
    let error = std::io::Error::other("It is gone");
    world
        .launches
        .preflight("agent_start", &error, Some("codex"), LaunchStartPath::Board);
    let events = world.bench.events();
    let counted = json!([
        "preflight",
        "agent_start",
        "It is gone",
        "codex",
        LaunchStartPath::Board,
        false
    ]);
    assert_eq!(events, [counted]);
}

/// The card of the task says why its agent did not start.
// runs-here: every agent and terminal is a stand-in that writes down what it was asked.
#[test]
fn a_start_that_is_blocked_shows_on_the_card_of_its_task() {
    let world = a_world(&[], json!({}));
    let error = std::io::Error::other("No room");
    world
        .launches
        .spawn_blocked(
            &world.task(),
            SpawnFailureStep::Agent,
            &error,
            "p",
            LaunchStartPath::Board,
        )
        .unwrap();
    let events = world.bench.events();
    let told = named(&events, "send");
    let blocked = told.iter().find(|event| event[1] == "task:spawnBlocked");
    let blocked = blocked.unwrap_or_else(|| panic!("{events:?}"));
    assert_eq!(blocked[2], TASK, "{events:?}");
    assert_eq!(blocked[4], "No room", "{events:?}");
    assert_eq!(blocked[5], "p", "{events:?}");
}
