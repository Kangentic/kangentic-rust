//! `fixtures/record/spawns.ts`: the start of a task's agent, and a row that is run again. The engine, the runner of
//! the rows and the messages that are held are the real ones.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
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
use kangentic_automations::app::{InjectionOutcome, InjectionReport as SentReport};
use kangentic_automations::held_messages::{HeldMessages, HeldParts, HoldTaskMessage};
use kangentic_automations::turn_end::turn_app::{AgentMessage, InjectionVerifiers};
use kangentic_automations::turn_end::{
    AgentMessages, ColumnEngine, EngineCheck, EngineRun, EngineSubject, MessageParts, MoveFollowUp,
    MoveFromRow, RecapKind, RecapTurns, TurnEndPasses, TypedMessages,
};
use kangentic_automations::{
    AbortController, AbortSignal, AutomationAgent, AutomationFailureNotices, AutomationRegistry,
    AutomationRunner, BackgroundCalls, ConditionChecks, SentMessageRuns,
    show_automation_notification,
};
use kangentic_db_repositories::RepositoryError;
use kangentic_i18n::Locale;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::terminal_submit::{
    InjectionCommand, InjectionVerifyMode, SubmitKeystrokesOptions, SubmitKeystrokesResult,
};
use kangentic_shared_types::{
    ActivityState, AutoCommandMode, AutomationTrigger, LaunchStartPath, SessionStatus, Swimlane,
    Task,
};
use kangentic_transition_engine::main_thread::{Listening, MainThread};
use kangentic_transition_engine::messages::keystrokes::Keystrokes;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome,
};
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    ScheduleKeystrokesOptions, SchedulerSessions, StatusListener, TerminalSubmitScheduler,
};
use kangentic_transition_engine::messages::turn_completion::{
    ActivityListener, SessionListener, TurnSessions,
};
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_transition_engine::spawn::early_agent::EarlyAgentHandle;
use kangentic_transition_engine::spawn::spawn_progress::{SpawnPhase, SpawnProgress};
use kangentic_workflows::agent::agent_app::Background as _;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

use super::bench::{Answer, Bench, Values, replay};
use super::columns::{Report, as_recorded};
use super::fake_disk::FakeDisk;
use super::start_world::{
    APP, FakeGit, FakeUsage, FakeWorker, NoPrograms, NoReports, NoTags, NoWebhooks, Outside,
    is_slash_command, move_task,
};
use super::task_cleanup::{DiskWork, asks_disk};
use super::task_git::FakeWorktrees;
use super::world::{FakeApp, World};
use crate::agents::agent_spawn::{
    AgentSpawns, AppStarts, AutoSpawnOptions, AutoSpawns, EarlyLauncher, ProjectEngines,
    ProjectVerifiers, RowOptions, SettingsLane, SpawnRequest, StartServices,
    resolve_init_script_mode, setup_still_running_for, setup_still_running_note,
};
use crate::agents::idle_pause_lift::WorkflowHolds;
use crate::agents::program_update_sessions::{AppWork, PendingWork};
use crate::app::Failure;
use crate::automations::automation_run_again::AutomationsAgain;
use crate::automations::background_call_sink::BackgroundCallSink;
use crate::messages::auto_command_outcome::{AutoCommandOutcomes, MessagedTask};
use crate::messages::owed_message_delivery::{
    BackgroundMessages, KeystrokeScheduler, MessagesInBackground, OwedMessages,
};
use crate::projects::pending_conversation_expired::PendingConversationExpired;
use crate::worktrees::task_git::notices::SpawnNotices;
use crate::worktrees::task_git::{InitScriptMode, TaskGit};
use kangentic_port_fixtures::Log;

const TASK: &str = "task-1234567890";
const TO_DO: &str = "00000000-0000-4000-8000-000000000001";
const EXECUTING: &str = "00000000-0000-4000-8000-000000000003";
const PLATFORM: Platform = Platform::Linux;

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    from: Option<String>,
    to: Option<String>,
    skip: bool,
    signal: bool,
    start_path: Option<LaunchStartPath>,
    continuation: Option<String>,
    suppress: bool,
    carries: bool,
    explicit: bool,
    resumes: bool,
    lifts: bool,
    setup: Option<String>,
    /// `null` is none, and a missing one the default.
    #[serde(deserialize_with = "stated")]
    settings: Option<Option<String>>,
    #[serde(deserialize_with = "stated")]
    path: Option<Option<String>>,
}

fn stated<'de, D: serde::Deserializer<'de>>(value: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(value).map(Some)
}

impl Options {
    fn path(&self) -> Option<String> {
        self.path.clone().unwrap_or_else(|| Some("/p".to_owned()))
    }
}

struct App {
    outside: Rc<Outside>,
    runtime: Rc<Runtime>,
    spawns: AgentSpawns,
    autos: AutoSpawns,
    again: AutomationsAgain,
    worktrees: FakeWorktrees,
    caller: AbortController,
    early: Rc<RefCell<Option<Rc<EarlyAgentHandle>>>>,
}

fn cli_targets(off_main: &Arc<OffMain>) -> Arc<CliTargets> {
    let nothing_runs = Arc::new(|_args, _timeout| {
        let none = ExecOutput {
            stdout: String::new(),
            stderr: String::new(),
        };
        Box::pin(async move { Ok(none) }) as _
    });
    let distros = Arc::new(WslDistros::new(nothing_runs, Arc::new(SystemClock)));
    Arc::new(CliTargets::new(
        off_main.clone(),
        distros,
        Arc::new(NoTags),
        PLATFORM,
    ))
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    APP.set(Some(fake.clone()));
    let outside = Outside::new(&fake);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_time()
        .build()
        .unwrap();
    let runtime = Rc::new(runtime);
    let background = Rc::new(DiskWork::new(bench, &runtime));
    let disk = Arc::new(FakeDisk::default());
    disk.put("/p/.git/HEAD", "");
    let off_main = Arc::new(OffMain::new(Arc::new(NoPrograms), PLATFORM, None));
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
                off_main.clone(),
                disk.clone(),
                Arc::new(Environment::default),
                PLATFORM,
            )),
            cli_targets: cli_targets(&off_main),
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
    let moving = fake.clone();
    let again = AutomationsAgain {
        engines: engines.clone(),
        verifiers: verifiers.clone(),
        locks: fake.clone(),
        replies: outside.clone(),
        messages: outside.clone(),
        outcomes: outcomes.clone(),
        notices: outside.clone(),
        progress: progress.clone(),
        reports: fake.clone(),
        move_task: Rc::new(move |moved| move_task(&moving, &moved)),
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
    let worktrees = FakeWorktrees::of(&fake);
    let git = TaskGit {
        repos: fake.repos(),
        settings: outside.clone(),
        profiles: fake.clone(),
        sessions: outside.clone(),
        worktrees: Rc::new(worktrees.clone()),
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
        git,
        locks: fake,
        resumes: outside.clone(),
    };
    App {
        outside,
        runtime,
        spawns,
        autos,
        again,
        worktrees,
        caller: AbortController::new(),
        early: Rc::default(),
    }
}

fn launches_nothing() -> crate::worktrees::task_git::LaunchEarly {
    Rc::new(|_| Box::pin(async { Ok(None) }))
}

impl App {
    fn fake(&self) -> &Rc<FakeApp> {
        &self.outside.fake
    }

    /// What may ask the disk, which runs on a thread of its own.
    fn later(&self, work: impl Future<Output = Result<Value, Failure>> + 'static) -> Answer {
        Answer::Later(asks_disk(&self.runtime, Box::pin(work)))
    }

    fn lane(&self, id: &str) -> Swimlane {
        let repos = self.fake().repos();
        let repos = repos.of(Some("p")).unwrap();
        repos.swimlanes().get_by_id(id).unwrap().unwrap()
    }

    fn settings_lane(&self, options: &Options) -> SettingsLane {
        match &options.settings {
            None => SettingsLane::Destination,
            Some(None) => SettingsLane::Nowhere,
            Some(Some(id)) => SettingsLane::Of(Box::new(self.lane(id))),
        }
    }

    fn signal(&self, options: &Options) -> AbortSignal {
        if options.signal {
            self.caller.signal().clone()
        } else {
            AbortSignal::default()
        }
    }

    fn task(&self) -> Task {
        let repos = self.fake().repos();
        let repos = repos.of(Some("p")).unwrap();
        repos.tasks().get_by_id(TASK).unwrap().unwrap()
    }

    fn spawn(&self, options: Options) -> Answer {
        let task = self.task();
        let to_lane = self.lane(options.to.as_deref().unwrap_or(EXECUTING));
        let from = options.from.clone().unwrap_or_else(|| TO_DO.to_owned());
        let request = SpawnRequest {
            from_swimlane_id: Some(from).filter(|from| from != "*"),
            settings_lane: self.settings_lane(&options),
            skip_prompt_template: options.skip,
            signal: self.signal(&options),
            start_path: options.start_path,
            suppress_auto_command: options.suppress,
            move_carries_message: options.carries,
            explicit_start: options.explicit,
            resumes_entry: options.resumes,
            lifts_idle_pause: options.lifts,
            early_agent: self.early.borrow().clone(),
            setup_still_running: options.setup.as_deref().map(setup_still_running_note),
            continuation_prompt: options.continuation.clone(),
            ..SpawnRequest::new("p", options.path().as_deref(), task, to_lane)
        };
        let spawns = self.spawns.clone();
        self.later(async move { spawns.spawn(request).await.map(|()| Value::Null) })
    }

    fn start_early(&self, options: &Options) -> Answer {
        let launch = EarlyLauncher {
            spawns: self.spawns.clone(),
            task_id: TASK.to_owned(),
            to_lane: self.lane(options.to.as_deref().unwrap_or(EXECUTING)),
            settings_lane: self.settings_lane(options),
            project_id: "p".to_owned(),
            project_path: options.path(),
            explicit_start: options.explicit,
            start_path: options.start_path,
            signal: self.signal(options),
        };
        let (launch, kept) = (launch.into_launch(), self.early.clone());
        self.later(async move {
            let started = launch("/p/.kangentic/worktrees/12").await?;
            let session_id = started
                .as_ref()
                .map(|started| started.agent.session_id.clone());
            *kept.borrow_mut() = started;
            Ok(json!(session_id))
        })
    }

    fn start_task(&self, values: &Values<'_>) -> Answer {
        #[derive(Deserialize, Default)]
        #[serde(default, rename_all = "camelCase")]
        struct Given {
            explicit_start: bool,
            start_path: Option<LaunchStartPath>,
        }
        let given = values.get::<Option<Given>>(1).unwrap_or_default();
        let options = AutoSpawnOptions {
            explicit_start: given.explicit_start,
            start_path: given.start_path,
        };
        let (autos, swimlane_id, project_id) = (self.autos.clone(), values.text(0), values.text(2));
        self.later(async move {
            let started = autos.start(&project_id, TASK, "Fix it", &swimlane_id, options);
            started.await.map(|()| Value::Null)
        })
    }

    fn mode(&self, path: Option<&str>) -> Option<InitScriptMode> {
        resolve_init_script_mode(&*self.outside, path, launches_nothing())
    }

    fn look(&self) -> Value {
        let queries = [
            (
                "tasks",
                "SELECT session_id, agent, agent_override, model_override, auto_command_state, auto_command_text, \
                 auto_command_error FROM tasks ORDER BY id",
            ),
            (
                "sessions",
                "SELECT id, session_type, isolated_swimlane_id, prompt, status, owed_messages FROM sessions \
                 ORDER BY rowid",
            ),
            (
                "runs",
                "SELECT automation_name, status, detail FROM automation_runs ORDER BY rowid",
            ),
            (
                "held",
                "SELECT message, session_id, status, error FROM session_messages_sent ORDER BY rowid",
            ),
            (
                "handoffs",
                "SELECT from_session_id, to_session_id, from_agent, to_agent, session_history_path FROM handoffs",
            ),
        ];
        let tables = queries.map(|(name, query)| (name.to_owned(), self.fake().rows("p", query)));
        super::world::short(Value::Object(Map::from_iter(tables)))
    }

    /// Sends a message with the real one, which every other list has a stand-in for.
    fn message(&self, values: &Values<'_>) {
        let messages = MessagesInBackground {
            scheduler: self.outside.clone(),
            messages: self.spawns.typing.clone(),
        };
        let message = AgentMessage {
            task_id: TASK.to_owned(),
            session_id: values.text(0),
            message: values.text(1),
            mode: values.get(2),
            verifier: None,
            freshly_spawned: values.get(3),
        };
        let telling = self.fake().clone();
        let on_outcome = move |report| {
            telling.tell::<()>("told", json!([as_recorded(&report)]));
            Ok(())
        };
        messages.send(message, Rc::new(on_outcome));
    }

    /// What the end of a turn asks of the engine.
    fn end_turn(
        &self,
        reply: Option<String>,
        hold_moves: Option<String>,
        only: Option<Vec<String>>,
    ) -> Answer {
        let rows = {
            let repos = self.fake().repos();
            let repos = repos.of(Some("p")).unwrap();
            let rows = repos
                .automations()
                .get_for_trigger(EXECUTING, AutomationTrigger::TurnEnd);
            rows.unwrap()
        };
        let subject = EngineSubject {
            project_id: "p".to_owned(),
            project_path: Some("/p".to_owned()),
            task: Rc::new(self.task()),
            column: Rc::new(self.lane(EXECUTING)),
        };
        let only_ids = only.unwrap_or_else(|| rows.iter().map(|row| row.id.clone()).collect());
        let check = EngineCheck {
            subject: subject.clone(),
            rows: rows
                .into_iter()
                .filter(|row| row.condition.is_some())
                .collect(),
            extra: Vec::new(),
            agent_reply: reply.clone(),
            signal: self.caller.signal().clone(),
        };
        let (delivering, progress, moving) = (
            self.fake().clone(),
            self.fake().clone(),
            self.fake().clone(),
        );
        let (notices, moved) = (self.outside.clone(), subject.clone());
        let run = EngineRun {
            subject,
            signal: self.caller.signal().clone(),
            only_ids: only_ids.into_iter().collect(),
            agent_reply: reply,
            user_message: None,
            reports_user_messages: None,
            condition_answers: IndexMap::new(),
            condition_unavailable_reason: None,
            condition_unavailable_call_id: None,
            deliver_to_agent: Rc::new(move |delivery| {
                delivering.tell::<()>("deliver", json!([delivery.message, delivery.mode]));
                Box::pin(async { Ok(None) })
            }),
            move_task: Rc::new(move |request| {
                let moved = MoveFromRow {
                    project_id: moved.project_id.clone(),
                    project_path: moved.project_path.clone(),
                    task: (*moved.task).clone(),
                    from_column: (*moved.column).clone(),
                    request,
                    from_turn_end_group: true,
                };
                move_task(&moving, &moved)
            }),
            show_notification: Rc::new(move |input| {
                show_automation_notification(&*notices, &input)
            }),
            on_progress: Rc::new(move |label| progress.tell("progress", json!([label]))),
            hold_moves,
            release_held_moves: HashSet::new(),
        };
        let engines = self.spawns.engines.clone();
        self.later(async move {
            let checked = engines.check(check).await?;
            let run = match &checked {
                Ok(answers) => EngineRun {
                    condition_answers: answers.answers.clone(),
                    ..run
                },
                Err(gap) => EngineRun {
                    condition_unavailable_reason: Some(gap.reason.clone()),
                    condition_unavailable_call_id: gap.call_id.clone(),
                    ..run
                },
            };
            let summary = engines.run(run).await?;
            let checked = match checked {
                Ok(answers) => json!(answers.answers.iter().collect::<Vec<_>>()),
                Err(gap) => json!(gap.reason),
            };
            let outcomes = summary.outcomes.iter();
            let outcomes = outcomes.map(|one| json!([one.name, one.status, one.detail]));
            let outcomes: Vec<Value> = outcomes.collect();
            Ok(json!({ "checked": checked, "held": summary.held_move_row_id, "outcomes": outcomes }))
        })
    }

    /// What became of a message.
    fn report_outcome(&self, values: &Values<'_>) -> Answer {
        let (session_id, on_outcome) = self.outside.sent(values.get(0));
        let (outcome, was_sent) = (values.text(1), ["What was sent"]);
        let unconfirmed = &was_sent[usize::from(outcome == "confirmed")..];
        let mut report = json!({
            "taskId": TASK, "sessionId": session_id, "commands": was_sent, "outcome": outcome,
            "unconfirmedCommands": unconfirmed, "discardedDraft": null, "interruptedTurn": false,
            "escalated": false,
        });
        let more: Option<Map<String, Value>> = values.get(2);
        report
            .as_object_mut()
            .unwrap()
            .extend(more.unwrap_or_default());
        let report: Report = serde_json::from_value(report).unwrap();
        match on_outcome(report.into()) {
            Ok(()) => Answer::Nothing,
            Err(error) => Answer::Now(Err(error)),
        }
    }
}

/// `undefined` is not written down.
fn text_or_nothing(text: Option<String>) -> Answer {
    text.map_or(Answer::Nothing, |text| Answer::Now(Ok(json!(text))))
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let _entered = app.runtime.enter();
    let (fake, spawns) = (app.fake(), &app.spawns);
    let optional = |index: usize| values.get::<Option<String>>(index);
    let options = || values.get::<Option<Options>>(0).unwrap_or_default();
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "sql" => fake.execute("p", &values.text(0)),
        "close" => fake.close("p"),
        "look" => return Answer::Now(Ok(app.look())),
        "again" => {
            let (again, project_id, automation_id) =
                (app.again.clone(), values.text(0), values.text(1));
            return app.later(async move {
                Ok(json!(again.run(&project_id, TASK, &automation_id).await?))
            });
        }
        "spawn" => return app.spawn(options()),
        "early" => return app.start_early(&options()),
        "auto" => return app.start_task(values),
        "mode" => {
            let mode = app.mode(optional(0).as_deref()).map(|mode| match mode {
                InitScriptMode::Background => "background",
                InitScriptMode::HoldPrompt(_) => "hold-prompt",
            });
            return text_or_nothing(mode.map(str::to_owned));
        }
        "setup-note" => {
            let (path, created) = (optional(0), optional(1));
            let mode = app.mode(path.as_deref());
            return text_or_nothing(setup_still_running_for(
                &*app.outside,
                &app.worktrees,
                path.as_deref(),
                mode.as_ref(),
                created.as_deref(),
            ));
        }
        "abort" => app.caller.abort(),
        "abort-resume" => app.outside.abort_resume(),
        "supersede" => spawns.passes.supersede_deliveries(TASK),
        "hold" => {
            let message = HoldTaskMessage {
                project_id: "p".to_owned(),
                task_id: TASK.to_owned(),
                message: values.text(0),
                ..HoldTaskMessage::default()
            };
            spawns.held.hold(&message, None).unwrap();
        }
        "changed" => {
            let (id, status): (String, SessionStatus) = (values.text(0), values.get(1));
            let session = app.outside.change(&id, status);
            spawns.held.session_changed(&id, &session);
            spawns.typing.session_changed(&id, status);
        }
        "gone" => {
            let id = values.text(0);
            app.outside.end(&id);
            spawns.held.session_gone(&id);
            spawns.typing.session_gone(&id);
        }
        "agent-ran" => spawns.held.agent_ran(&values.text(0)),
        "recap" => {
            let kind = spawns.recaps.kind(&values.text(0)).map(|kind| match kind {
                RecapKind::Expired => "expired",
                RecapKind::Return => "return",
            });
            return Answer::Now(Ok(json!(kind)));
        }
        "recap-ends" => spawns.recaps.forget(&values.text(0), values.get(1)),
        "outcome" => return app.report_outcome(values),
        "message" => app.message(values),
        "turn-ends" => return app.end_turn(optional(0), optional(1), values.get(2)),
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn runs_a_row_again() {
    replay("automations-again", app, call);
}

#[test]
fn starts_the_agent_of_a_task() {
    replay("agent-starts", app, call);
}

#[test]
fn sends_what_was_held_for_the_agent() {
    replay("starts-with-held", app, call);
}

#[test]
fn types_a_long_first_message() {
    replay("starts-typed", app, call);
}

#[test]
fn tells_an_agent_what_happened_while_it_was_away() {
    replay("starts-with-recap", app, call);
}

#[test]
fn hands_a_task_to_another_agent() {
    replay("agent-handoffs", app, call);
}

#[test]
fn starts_an_agent_during_the_setup_script() {
    replay("early-agents", app, call);
}

#[test]
fn sends_a_message_in_the_background() {
    replay("agent-messages", app, call);
}

#[test]
fn runs_the_rows_of_a_turn_that_ended() {
    replay("turn-end-rows", app, call);
}

#[test]
fn starts_the_agent_of_a_task_that_waits() {
    replay("auto-starts", app, call);
}

/// A terminal that waits for its turn to start, so that keys for it are held back.
struct QueuedTerminal;

impl TurnSessions for QueuedTerminal {
    fn activity(&self, _: &str) -> Option<ActivityState> {
        None
    }

    fn is_turn_held_by_background_work(&self, _: &str) -> bool {
        false
    }

    fn on_activity(&self, _: ActivityListener) -> Listening {
        Box::new(())
    }

    fn on_output_seen(&self, _: SessionListener) -> Listening {
        Box::new(())
    }

    fn on_exit(&self, _: SessionListener) -> Listening {
        Box::new(())
    }
}

impl SchedulerSessions for QueuedTerminal {
    fn status(&self, _: &str) -> Option<SessionStatus> {
        Some(SessionStatus::Queued)
    }

    fn is_agent_launching(&self, _: &str) -> bool {
        false
    }

    fn await_agent_launched(
        &self,
        _: &str,
        _: Duration,
        _: CancellationToken,
    ) -> LocalBoxFuture<'static, bool> {
        Box::pin(std::future::pending())
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        Box::pin(std::future::pending())
    }

    fn on_session_changed(&self, _: StatusListener) -> Listening {
        Box::new(())
    }
}

impl Keystrokes for QueuedTerminal {
    fn submit_keystrokes(
        &self,
        _: &str,
        _: Vec<InjectionCommand>,
        _: SubmitKeystrokesOptions,
    ) -> LocalBoxFuture<'static, Result<SubmitKeystrokesResult, Caught>> {
        Box::pin(std::future::pending())
    }
}

struct Recovering;

impl WorkflowHolds for Recovering {
    fn is_workflow_paused(&self, _: &Task, _: &str) -> Result<bool, Failure> {
        Ok(false)
    }

    fn is_under_recovery(&self, task_id: &str) -> bool {
        task_id == "recovering"
    }
}

/// An agent with something on its way is not restarted. Each kind of it is seen, and only for its own task.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn work_on_its_way_to_an_agent_is_seen_for_its_task() {
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &[], json!({})));
    let scheduler = TerminalSubmitScheduler::new(
        MainThread {
            timers: bench.timers.clone(),
            spawn: Rc::new(|_| {}),
        },
        Rc::new(QueuedTerminal),
        Rc::new(QueuedTerminal),
    );
    let passes = app.spawns.passes.clone();
    let work = AppWork {
        held: app.spawns.held.clone(),
        passes: passes.clone(),
        keystrokes: scheduler.clone(),
        starts: app.spawns.progress.clone(),
        workflows: Rc::new(Recovering),
    };
    let asked = |task: &str| {
        [
            work.has_held_message("session", Some(task)),
            work.has_message(task),
            work.has_keystrokes(task),
            work.has_move_follow_up(task),
            work.has_turn_end_group(task),
            work.is_under_recovery(task),
        ]
    };
    assert_eq!(asked("none"), [false; 6]);
    assert!(work.starting().is_empty());

    call(&app, "hold", &Values::of(&[json!("Wait")]));
    // Until something carries it to an agent, it is on no way.
    assert_eq!(asked(TASK), [false; 6]);
    let _claim = app.spawns.held.claim("p", TASK).unwrap();
    let controller = AbortController::new();
    let _delivery = passes.track_delivery("message", &controller);
    let _group = passes.track_group("group", &controller);
    let follow_up = MoveFollowUp {
        message: "Next".to_owned(),
        report: Rc::new(|_| {}),
    };
    let _follow_up = passes.track_follow_up("follow", &controller, follow_up);
    let command = InjectionCommand {
        text: "/test".to_owned(),
        verify: InjectionVerifyMode::Submitted,
        escalatable: None,
    };
    scheduler.schedule_keystrokes(
        "keys",
        "session",
        &[command],
        ScheduleKeystrokesOptions::default(),
    );
    app.spawns
        .progress
        .emit("starting", SpawnPhase::StartingAgent);

    for (task, seen) in [
        (TASK, 0),
        ("message", 1),
        ("keys", 2),
        ("follow", 3),
        ("group", 4),
        ("recovering", 5),
    ] {
        let mut only = [false; 6];
        only[seen] = true;
        assert_eq!(asked(task), only, "{task}");
    }
    assert_eq!(work.starting(), ["starting"]);
    app.spawns.held.defer_until_turn_end("session");
    assert!(work.has_held_message("session", None));
}

/// Why a start did less than a person expects is only in the log. The recordings hold what was done.
#[test]
fn says_why_a_start_did_not_go_the_usual_way() {
    let log = Log::listen();
    replay("agent-starts", app, call);
    log.assert_says(
        &[
            "INFO",
            "Skipping auto-spawn for task task-123 (paused until the user resumes it)",
        ],
        &[],
    );
    log.assert_says(&["INFO", "so the task's command is not sent."], &[]);

    replay("starts-with-recap", app, call);
    log.assert_says(
        &[
            "INFO",
            "Task task-123 returns to its main conversation",
            "opens the resume (prefix).",
        ],
        &[],
    );
    log.assert_says(&["INFO", "opens the resume (before-command)."], &[]);
    log.assert_says(&["INFO", "opens the resume (acknowledge)."], &[]);
}

#[test]
fn says_why_an_agent_was_not_started_ahead_of_its_task() {
    let log = Log::listen();
    replay("early-agents", app, call);
    log.assert_says(
        &[
            "WARN",
            "Could not start the agent of task task-123 during its setup script",
            "It is broken",
        ],
        &[],
    );
}

#[test]
fn says_why_a_task_that_waited_got_no_agent() {
    let log = Log::listen();
    replay("auto-starts", app, call);
    log.assert_says(&["INFO", "Aborted in-flight spawn for task task-123"], &[]);
    log.assert_says(
        &[
            "INFO",
            "Task task-123: a spawn gate changed during the git phase",
        ],
        &[],
    );
}

#[test]
fn says_that_a_column_message_with_a_limit_is_left_out_of_a_handoff() {
    let log = Log::listen();
    replay("agent-handoffs", app, call);
    log.assert_says(
        &[
            "INFO",
            "Handoff for task task-123",
            "has a Condition or Frequency limit",
        ],
        &[],
    );
    log.assert_says(
        &[
            "INFO",
            "Handoff for task task-123",
            "so the column's message is not sent.",
        ],
        &[],
    );
}

/// With no project to record it in, what became of a command is still logged under its task.
#[test]
fn an_outcome_that_cannot_be_recorded_is_logged_under_its_task() {
    let log = Log::listen();
    let bench = Bench::new();
    let app = app(&bench, World::default());
    let task = MessagedTask {
        project_id: None,
        id: TASK,
        title: "Fix it",
    };
    let report = InjectionReport {
        task_id: TASK.to_owned(),
        session_id: "s".to_owned(),
        commands: vec!["/test".to_owned()],
        outcome: ReportOutcome::Cancelled,
        unconfirmed_commands: vec!["/test".to_owned()],
        discarded_draft: None,
        interrupted_turn: false,
        escalated: false,
        reason: None,
        text_reached_agent: false,
        reached_permission_prompt: false,
    };
    app.spawns.owed.outcomes.report(task, &report).unwrap();
    log.assert_says(
        &[
            "ERROR",
            "Failed to record outcome for task task-123:",
            "No project is currently open",
        ],
        &[],
    );
}

/// A project `p` at `/p` whose columns have only the rows that a test gives them, and one task in the column the
/// agent works in.
fn a_world(task_columns: &[(&str, &str)], rows: &[String], answers: Value) -> World {
    let (mut names, mut values) = (String::new(), String::new());
    for (name, value) in task_columns {
        names = format!("{names}, {name}");
        values = format!("{values}, '{value}'");
    }
    let card = format!(
        "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id{names}) \
         VALUES ('{TASK}', 'Fix it', '{EXECUTING}', 0, 't', 't', 12{values})"
    );
    let mut statements = vec!["DELETE FROM column_automations".to_owned(), card];
    statements.extend_from_slice(rows);
    serde_json::from_value(json!({
        "open": { "id": "p", "path": "/p" },
        "projects": [{ "id": "p", "path": "/p" }],
        "sql": { "p": statements },
        "answers": answers,
    }))
    .unwrap()
}

/// A row of the column that runs when a task enters it.
fn a_row(id: &str, kind: &str, position: u32, config: &Value, condition: Option<&str>) -> String {
    let condition = condition.map_or_else(|| "NULL".to_owned(), |text| format!("'{text}'"));
    format!(
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, config_json, condition, \
         created_at, updated_at) VALUES ('{id}', '{EXECUTING}', 'Row {id}', '{kind}', 'enter', {position}, \
         '{config}', {condition}, 't', 't')"
    )
}

fn a_message(id: &str, text: &str, position: u32) -> String {
    let config = json!({ "message": text, "mode": "immediate" });
    a_row(id, "send_message", position, &config, None)
}

/// Makes each call, lets the app do what it can, and gives all that was asked of it and answered.
fn run_calls(bench: &Rc<Bench>, app: &App, calls: &[Value]) -> Vec<Value> {
    let mut events = Vec::new();
    let answers: Rc<RefCell<Vec<Value>>> = Rc::default();
    for one in calls {
        let step = one.as_array().unwrap();
        let values = Values::of(&step[1..]);
        match step[0].as_str().unwrap() {
            "tick" => bench.tick(values.get(0)),
            method => match call(app, method, &values) {
                Answer::Nothing => {}
                Answer::Now(result) => drop(result.unwrap()),
                Answer::Later(work) => {
                    let answers = answers.clone();
                    bench.spawn(Box::pin(async move {
                        let answer = match work.await {
                            Ok(_) => json!(["done"]),
                            Err(error) => json!(["threw", error.to_string()]),
                        };
                        answers.borrow_mut().push(answer);
                    }));
                }
            },
        }
        bench.settle();
        events.extend(bench.events());
        events.extend(answers.take());
    }
    events
}

/// The events of one name.
fn named<'a>(events: &'a [Value], name: &str) -> Vec<&'a Value> {
    events.iter().filter(|event| event[0] == name).collect()
}

/// `deliverToAgent` of `spawn-agent.ts` sends nothing for a task that has no session. A later row of the column
/// must not reach a terminal that the task let go of while the rows ran.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_task_that_loses_its_terminal_between_two_rows_is_sent_no_more_of_them() {
    for lets_go in [false, true] {
        let notice = json!({ "title": "Look", "body": "{{title}}" });
        let mut rows = vec![
            a_message("one", "One", 0),
            a_row("told", "notify", 1, &notice, None),
            a_message("two", "Two", 2),
        ];
        if lets_go {
            rows.push(
                "CREATE TRIGGER lets_go AFTER INSERT ON automation_runs WHEN NEW.automation_name = 'Row told' \
                 BEGIN UPDATE tasks SET session_id = NULL; END"
                    .to_owned(),
            );
        }
        let bench = Bench::new();
        let app = app(&bench, a_world(&[], &rows, json!({})));
        let events = run_calls(&bench, &app, &[json!(["spawn", {}])]);
        let second = named(&events, "message")
            .into_iter()
            .filter(|event| event[4] == "Two")
            .count();
        assert_eq!(second, usize::from(!lets_go), "{events:?}");
    }
}

/// `spawnAgent` sends a task's own command only when there is something left of it once it is filled in. An empty
/// message would press Enter in the agent.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_task_command_that_fills_in_to_nothing_is_not_sent() {
    let columns = [("auto_command", "{{description}}"), ("description", "")];
    let bench = Bench::new();
    let app = app(&bench, a_world(&columns, &[], json!({})));
    let events = run_calls(&bench, &app, &[json!(["spawn", {}])]);
    assert_eq!(named(&events, "spawn").len(), 1, "{events:?}");
    assert!(named(&events, "message").is_empty(), "{events:?}");
    assert!(named(&events, "schedule").is_empty(), "{events:?}");
}

/// A move that is called off while the column's rows are still being decided starts no agent.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_start_that_is_called_off_while_a_row_is_decided_starts_no_agent() {
    let config = json!({ "message": "Look", "mode": "immediate" });
    let rows = [a_row(
        "sent",
        "send_message",
        0,
        &config,
        Some("It is Friday"),
    )];
    let answers = json!({
        "agents": { "claude": { "answers": true } },
        "config": { "automation": { "agent": "claude" } },
        "answer": { "$after": 20, "$value": "C1: yes - it is" },
    });
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, answers));
    let calls = [
        json!(["spawn", { "signal": true }]),
        json!(["abort"]),
        json!(["tick", 20]),
    ];
    let events = run_calls(&bench, &app, &calls);
    assert_eq!(named(&events, "answer").len(), 1, "{events:?}");
    assert!(named(&events, "spawn").is_empty(), "{events:?}");
    assert_eq!(named(&events, "threw").len(), 1, "{events:?}");
}

/// A column can name an agent that this app does not have, such as from a team's board file. Nothing starts, and
/// the card says so.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_column_that_names_an_agent_the_app_does_not_have_starts_nothing_and_says_so() {
    let rows = [
        format!("UPDATE swimlanes SET agent_override = 'gone' WHERE id = '{EXECUTING}'"),
        a_message("sent", "Look", 0),
    ];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, json!({})));
    let events = run_calls(&bench, &app, &[json!(["spawn", {}])]);
    assert!(named(&events, "spawn").is_empty(), "{events:?}");
    assert!(named(&events, "message").is_empty(), "{events:?}");
    let told = named(&events, "send");
    let blocked = told.iter().any(|event| event[1] == "task:spawnBlocked");
    assert!(blocked, "{events:?}");
}

/// A message is looked up in the conversation of the task's own session. When that row cannot be read, the message
/// is sent without the look, and the log says why.
#[test]
fn a_delivery_whose_session_cannot_be_read_is_not_looked_up_and_is_logged() {
    let columns = "id, task_id, session_type, command, cwd, started_at, status";
    let session = format!(
        "INSERT INTO sessions ({columns}) VALUES ('s', '{TASK}', 'claude_agent', 'claude', '/p', 't', 'running')"
    );
    let answers = json!({ "agents": { "claude": { "verifies": true } } });
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &[session], answers));
    let looked_up = |agent| app.spawns.verifiers.for_agent("p", agent, TASK).is_some();
    assert!(looked_up(Some("claude")));
    assert!(!looked_up(Some("gone")));
    assert!(!looked_up(None));

    let log = Log::listen();
    app.fake().execute("p", "DROP TABLE sessions");
    assert!(!looked_up(Some("claude")));
    log.assert_says(
        &[
            "ERROR",
            "[spawnAgent] A message's delivery cannot be looked up:",
        ],
        &[],
    );
}

/// `recordTaskHeld`: a message that went out with the move and then failed is shown as failed, also when its run is
/// only written down after the outcome came.
#[test]
fn a_message_that_failed_before_its_run_was_written_down_shows_as_failed() {
    let disabled = [("automations_disabled", "1")];
    let rows = [a_message("sent", "Look", 0)];
    let bench = Bench::new();
    let app = app(&bench, a_world(&disabled, &rows, json!({})));
    let failed = SentReport {
        session_id: "s".to_owned(),
        outcome: InjectionOutcome::Failed,
        reason: Some("It said no.".to_owned()),
        may_have_reached_agent: false,
    };
    {
        let repos = app.fake().repos();
        let repos = repos.of(Some("p")).unwrap();
        let runs = repos.automation_runs();
        app.spawns.owed.sent_runs.revise(&runs, "run-1", &failed);
    }
    let rest = RowOptions::new(
        AbortSignal::default(),
        Rc::new(|_| Box::pin(async { Ok(None) })),
        Rc::new(|_| Ok(())),
    );
    let options = kangentic_transition_engine::transition_engine::GroupOptions {
        already_delivered: HashMap::from([("sent".to_owned(), "run-1".to_owned())]),
        ..kangentic_transition_engine::transition_engine::GroupOptions::new(rest)
    };
    let engine = app.spawns.engines.of("p", Some("/p"));
    let (task, column) = (app.task(), app.lane(EXECUTING));
    let trigger = AutomationTrigger::Enter;
    let ran = engine.automations.run(&task, &column, trigger, options);
    ran.now_or_never().unwrap().unwrap();
    let runs = app
        .fake()
        .rows("p", "SELECT id, status FROM automation_runs");
    assert_eq!(runs, json!([{ "id": "run-1", "status": "failed" }]));
}

/// `autoSpawnForTask`: the start is looked at once more when it has the task's lock back. One that was taken over
/// while it waited for the lock starts no agent. It writes no agent into the task either, which is the first thing
/// that a first start does.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_start_taken_over_while_it_waits_for_the_tasks_lock_starts_no_agent() {
    for is_taken_over in [false, true] {
        let tree = json!({
            "worktreePath": "/p/.kangentic/worktrees/12", "branchName": "fix-it-task-123",
            "worktreeFolder": "12", "baseBranch": "trunk", "forkPointSha": "f00d",
        });
        let answers = json!({ "ensure": tree, "lock-task": { "$each": [null, { "$after": 20 }] } });
        let bench = Bench::new();
        let columns = [("run_mode", "agent_override")];
        let app = app(&bench, a_world(&columns, &[], answers));
        let mut calls = vec![json!(["auto", EXECUTING, {}, "p"])];
        if is_taken_over {
            calls.push(json!(["abort-resume"]));
        }
        calls.push(json!(["tick", 20]));
        let events = run_calls(&bench, &app, &calls);
        let started = named(&events, "spawn").len();
        assert_eq!(started, usize::from(!is_taken_over), "{events:?}");
        let settled = app.fake().rows("p", "SELECT agent_override FROM tasks");
        let agent = (!is_taken_over).then_some("claude");
        assert_eq!(settled, json!([{ "agent_override": agent }]));
    }
}

/// `inBackground` of `spawn-agent.ts`: a first prompt that waits for the agent's first screen, and then fails, is
/// reported and logged. Nobody waits for it, so nothing else would say so.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_first_prompt_that_fails_while_it_waits_is_reported() {
    let rows = [
        "UPDATE tasks SET description = replace(hex(zeroblob(65000)), '0', 'x')".to_owned(),
        format!(
            "UPDATE swimlanes SET first_message = '{{{{title}}}} {{{{description}}}}' WHERE id = '{EXECUTING}'"
        ),
    ];
    let answers = json!({
        "agents": { "claude": { "inputBox": true, "verifies": true } },
        "input": { "$each": [false, { "$after": 50, "$value": false }] },
    });
    let log = Log::listen();
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, answers));
    let calls = [
        json!(["spawn", {}]),
        json!(["sql", "ALTER TABLE tasks RENAME TO gone"]),
        json!(["tick", 50]),
    ];
    let events = run_calls(&bench, &app, &calls);
    let steps: Vec<&Value> = named(&events, "report")
        .into_iter()
        .map(|report| &report[3]["step"])
        .collect();
    assert_eq!(steps, [&json!("opening_prompt")], "{events:?}");
    log.assert_says(
        &["ERROR", "the deferred opening prompt failed:", "tasks"],
        &[],
    );
}

/// A message goes to the terminal as keys or as a paste. Either way, what hears of the outcome may fail, and that
/// is logged.
#[test]
fn a_message_whose_outcome_cannot_be_handled_is_logged() {
    for (text, said) in [
        (
            "/review",
            "[TerminalSubmitScheduler] onOutcome handler threw:",
        ),
        (
            "one\ntwo",
            "[agent-message] Outcome handler threw for task task-123:",
        ),
    ] {
        let log = Log::listen();
        let bench = Bench::new();
        let app = app(&bench, World::default());
        let _entered = app.runtime.enter();
        let messages = MessagesInBackground {
            scheduler: app.outside.clone(),
            messages: app.spawns.typing.clone(),
        };
        let message = AgentMessage {
            task_id: TASK.to_owned(),
            session_id: "s".to_owned(),
            message: text.to_owned(),
            mode: AutoCommandMode::Immediate,
            verifier: None,
            freshly_spawned: false,
        };
        messages.send(message, Rc::new(|_| Err("The card is gone".into())));
        bench.settle();
        log.assert_says(&["ERROR", said, "The card is gone"], &[]);
    }
}

/// `scheduleKeystrokes`: the keys wait under their task, which is what a restart of its agent asks about.
#[test]
fn keys_for_a_queued_agent_wait_under_their_task() {
    let bench = Bench::new();
    let scheduler = TerminalSubmitScheduler::new(
        MainThread {
            timers: bench.timers.clone(),
            spawn: Rc::new(|_| {}),
        },
        Rc::new(QueuedTerminal),
        Rc::new(QueuedTerminal),
    );
    let command = InjectionCommand {
        text: "/test".to_owned(),
        verify: InjectionVerifyMode::Submitted,
        escalatable: None,
    };
    KeystrokeScheduler::schedule(
        &*scheduler,
        "task",
        "session",
        command,
        ScheduleKeystrokesOptions::default(),
    );
    assert!(scheduler.has_pending("task"));
    assert!(!scheduler.has_pending("session"));
}

/// Without its project a start would run in the wrong folder, so there is none.
#[test]
fn a_project_that_cannot_be_read_fails_what_asks_for_it() {
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &[], json!({})));
    let (task, column) = (app.task(), app.lane(EXECUTING));
    let asked = |project_id: &str| {
        let engine = app.spawns.engines.of(project_id, Some("/p"));
        let call = engine.automations.condition_call(&task, &column);
        call.unwrap_err()
    };
    assert_eq!(asked("broken").to_string(), "The projects cannot be read");
    // A refusal stays one, so that nobody reports it as a defect.
    assert!(matches!(asked("refused"), RepositoryError::Refused(_)));
}

/// `runOnHost` of `transition-engine.ts`: the script of a project on a host runs there or not at all. It never runs
/// on this computer in its place.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_script_of_a_project_on_an_unreachable_host_does_not_run_here() {
    let config = json!({ "script": "echo hello" });
    let rows = [a_row("script", "run_script", 0, &config, None)];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, json!({ "script-host": true })));
    run_calls(&bench, &app, &[json!(["spawn", {}]), json!(["tick", 100])]);
    let runs = app
        .fake()
        .rows("p", "SELECT status, detail FROM automation_runs");
    assert_eq!(runs[0]["status"], "failed", "{runs}");
    let said = "This project's host is not available, so the script did not run.";
    assert!(runs[0]["detail"].as_str().unwrap().contains(said), "{runs}");
}

/// `runRowAgain`: a row that the runner leaves out, here because the task has none of its labels, answers that it
/// did not run.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_row_that_is_not_for_the_task_is_not_run_again_and_says_so() {
    let notice = json!({ "title": "Look", "body": "here" });
    let lines = json!({ "labels": ["urgent"] });
    let rows = [
        a_row("told", "notify", 0, &notice, None),
        format!("UPDATE column_automations SET filter_json = '{lines}'"),
    ];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, json!({})));
    let values = [json!("p"), json!("told")];
    let Answer::Later(work) = call(&app, "again", &Values::of(&values)) else {
        unreachable!()
    };
    let answer: Rc<RefCell<Option<Value>>> = Rc::default();
    let heard = answer.clone();
    bench.spawn(Box::pin(async move {
        *heard.borrow_mut() = Some(work.await.unwrap());
    }));
    bench.settle();
    let answer = answer.take().unwrap();
    assert_eq!(answer["ok"], false, "{answer}");
    let said = "The automation did not run. It may be switched off";
    assert!(answer.to_string().contains(said), "{answer}");
    let runs = app.fake().rows("p", "SELECT status FROM automation_runs");
    assert_eq!(runs, json!([]));
}

/// The agent that answers a condition, a little late, so that a test can act while it is asked.
fn answers_late() -> Value {
    json!({
        "agents": { "claude": { "answers": true } },
        "config": { "automation": { "agent": "claude" } },
        "answer": { "$after": 20, "$value": "C1: yes - it is" },
    })
}

/// The steps that were reported.
fn reported_steps(events: &[Value]) -> Vec<String> {
    named(events, "report")
        .into_iter()
        .filter_map(|report| report[3]["step"].as_str().map(str::to_owned))
        .collect()
}

/// The task's own conversation, which was paused, and one that a column ran apart from it afterwards.
fn a_conversation_away_from_a_column() -> [String; 2] {
    [
        format!(
            "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, status, suspended_at, \
             suspended_by, agent_session_id, permission_mode, prompt) VALUES ('old', '{TASK}', 'claude_agent', \
             'claude', '/p', '2026-12-01T00:00:00.000Z', 'suspended', '2026-12-02T00:00:00.000Z', 'system', \
             'conversation-1', 'default', 'Asked')"
        ),
        format!(
            "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, status, \
             isolated_swimlane_id, agent_session_id, start_head_sha) VALUES ('review', '{TASK}', 'claude_agent', \
             'claude', '/p', '2026-12-03T00:00:00.000Z', 'exited', '00000000-0000-4000-8000-000000000002', \
             'conversation-2', 'c0ffee')"
        ),
    ]
}

/// A start that cannot read the task's conversations starts nothing, and the run of the row that asked for it says why.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_start_that_cannot_read_the_tasks_conversations_fails_the_row_that_asked_for_it() {
    let config = json!({ "message": "Look", "mode": "immediate" });
    let rows = [a_row(
        "sent",
        "send_message",
        0,
        &config,
        Some("It is Friday"),
    )];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, answers_late()));
    let calls = [
        json!(["spawn", {}]),
        json!(["sql", "DROP TABLE sessions"]),
        json!(["tick", 20]),
    ];
    let events = run_calls(&bench, &app, &calls);
    assert!(named(&events, "spawn").is_empty(), "{events:?}");
    let runs = app
        .fake()
        .rows("p", "SELECT status, detail FROM automation_runs");
    let detail = runs[0]["detail"].as_str().unwrap();
    assert!(detail.contains("no such table: sessions"), "{runs:?}");
    assert_ne!(runs[0]["status"], "succeeded", "{runs:?}");
}

/// `readReturnRecap`: a recap that cannot be read is left out, and somebody hears of it.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_recap_whose_column_sessions_cannot_be_read_is_reported_and_logged() {
    let mut rows = vec![format!(
        "UPDATE swimlanes SET first_message = 'Do it', first_message_condition = 'It is Friday' \
         WHERE id = '{EXECUTING}'"
    )];
    rows.extend(a_conversation_away_from_a_column());
    let log = Log::listen();
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, answers_late()));
    let calls = [
        json!(["spawn", {}]),
        json!(["sql", "ALTER TABLE sessions RENAME TO gone"]),
        json!(["tick", 20]),
    ];
    let events = run_calls(&bench, &app, &calls);
    let steps = reported_steps(&events);
    assert!(
        steps.iter().any(|step| step == "return_recap_read"),
        "{events:?}"
    );
    log.assert_says(
        &[
            "WARN",
            "Could not read the column sessions task task-123 ran",
            "sessions",
        ],
        &[],
    );
}

/// A message that waits for the turn of a recap, and then cannot find its task, is not sent. The log says so.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_message_that_cannot_be_sent_after_its_recap_is_logged() {
    let mut rows = a_conversation_away_from_a_column().to_vec();
    rows.push(a_message("sent", "/review", 0));
    let commits = json!({ "head": "f00d", "commits": [{ "sha": "beef", "subject": "fix: it" }], "omitted": 0 });
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, json!({ "commits": commits })));
    let started = run_calls(&bench, &app, &[json!(["spawn", {}])]);
    let session = named(&started, "spawn")[0][1].clone();
    let log = Log::listen();
    let calls = [
        json!(["sql", "ALTER TABLE tasks RENAME TO gone"]),
        json!(["recap-ends", session, true]),
    ];
    let events = run_calls(&bench, &app, &calls);
    assert!(named(&events, "message").is_empty(), "{events:?}");
    log.assert_says(
        &[
            "ERROR",
            "[spawnAgent] Task task-123: a message after its recap was not sent:",
            "tasks",
        ],
        &[],
    );
}

/// `spawnAgent`: a start whose terminal the task let go of at once sends no message of its own. What was held goes to
/// the agent, which still runs.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn what_was_held_reaches_an_agent_whose_task_let_go_of_its_terminal() {
    let rows = [
        "CREATE TRIGGER lets_go AFTER UPDATE OF session_id ON tasks WHEN NEW.session_id IS NOT NULL \
                 BEGIN UPDATE tasks SET session_id = NULL; END"
            .to_owned(),
    ];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, json!({})));
    let calls = [json!(["hold", "By the way."]), json!(["spawn", {}])];
    let events = run_calls(&bench, &app, &calls);
    let started = named(&events, "spawn");
    assert_eq!(started.len(), 1, "{events:?}");
    assert!(named(&events, "message").is_empty(), "{events:?}");
    assert!(named(&events, "schedule").is_empty(), "{events:?}");
    let pasted = named(&events, "paste");
    assert_eq!(pasted.len(), 1, "{events:?}");
    assert_eq!(pasted[0][1], started[0][1]);
    assert_eq!(pasted[0][2], "By the way.");
    let told = named(&events, "send");
    let blocked = told.iter().any(|event| event[1] == "task:spawnBlocked");
    assert!(!blocked, "{events:?}");
}

/// `deliverLeftover` of a handoff: what a queued agent is owed is written down before it is sent. A start that cannot
/// write it down says so to its caller, and sends nothing that would be lost without a trace.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_handoff_whose_owed_message_cannot_be_written_down_is_told_to_its_caller() {
    let rows = [
        a_conversation_away_from_a_column()[0].clone(),
        format!(
            "UPDATE swimlanes SET agent_override = 'codex', handoff_context = 1 WHERE id = '{EXECUTING}'"
        ),
        a_message("sent", "/review", 0),
        "CREATE TRIGGER refused BEFORE UPDATE OF owed_messages ON sessions WHEN NEW.owed_messages IS NOT NULL \
         BEGIN SELECT RAISE(ABORT, 'No room'); END"
            .to_owned(),
    ];
    let columns = [("agent", "claude")];
    let bench = Bench::new();
    let app = app(
        &bench,
        a_world(&columns, &rows, json!({ "spawns": "queued" })),
    );
    let events = run_calls(&bench, &app, &[json!(["spawn", {}])]);
    assert_eq!(named(&events, "spawn").len(), 1, "{events:?}");
    assert!(named(&events, "message").is_empty(), "{events:?}");
    assert_eq!(named(&events, "threw").len(), 1, "{events:?}");
}

/// A task that is deleted while the column's rows run gets no agent, and the move does not fail.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_task_deleted_while_its_columns_rows_run_gets_no_agent() {
    let notice = json!({ "title": "Look", "body": "here" });
    let rows = [
        a_row("told", "notify", 0, &notice, None),
        "CREATE TRIGGER deleted AFTER INSERT ON automation_runs BEGIN DELETE FROM tasks; END"
            .to_owned(),
    ];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, json!({})));
    let events = run_calls(&bench, &app, &[json!(["spawn", {}])]);
    assert!(named(&events, "spawn").is_empty(), "{events:?}");
    assert!(named(&events, "threw").is_empty(), "{events:?}");
    assert_eq!(named(&events, "done").len(), 1, "{events:?}");
}

/// The task keeps the agent it was started with. A start that cannot write it down is shown on the card.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_start_that_cannot_record_its_agent_is_shown_on_the_card() {
    let rows = [
        "CREATE TRIGGER refused BEFORE UPDATE OF agent ON tasks BEGIN SELECT RAISE(ABORT, 'No room'); END"
            .to_owned(),
    ];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, json!({})));
    let events = run_calls(&bench, &app, &[json!(["spawn", {}])]);
    let told = named(&events, "send");
    let blocked = told.iter().find(|event| event[1] == "task:spawnBlocked");
    assert_eq!(blocked.unwrap()[4], "No room", "{events:?}");
    let counted = named(&events, "track");
    let failed = counted.iter().any(|event| event[1] == "spawn_failed");
    assert!(failed, "{events:?}");
}

/// The column a task left only says what its rows are told. One that cannot be read does not stop the start.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_column_left_that_cannot_be_read_is_reported_and_the_agent_still_starts() {
    let rows = [
        a_message("sent", "Look", 0),
        format!("UPDATE swimlanes SET name = x'00' WHERE id = '{TO_DO}'"),
    ];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, json!({})));
    let events = run_calls(&bench, &app, &[json!(["spawn", {}])]);
    let steps = reported_steps(&events);
    assert!(
        steps.iter().any(|step| step == "from_column_read"),
        "{events:?}"
    );
    assert_eq!(named(&events, "spawn").len(), 1, "{events:?}");
}

/// `runEnterRowsWithAgentPaused`: a move that is called off while the rows of a paused task are decided says so to
/// its caller, and does not pass for one that ran them.
// runs-here: every agent, terminal and script is a fake that writes down what it was asked.
#[test]
fn a_move_called_off_over_a_paused_task_is_told_to_its_caller() {
    let notice = json!({ "title": "Look", "body": "here" });
    let rows = [
        a_row("told", "notify", 0, &notice, Some("It is Friday")),
        format!(
            "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, status, suspended_by, \
             agent_session_id) VALUES ('old', '{TASK}', 'claude_agent', 'claude', '/p', 't', 'suspended', 'user', \
             'conversation-1')"
        ),
    ];
    let bench = Bench::new();
    let app = app(&bench, a_world(&[], &rows, answers_late()));
    let calls = [
        json!(["spawn", { "lifts": true, "signal": true }]),
        json!(["abort"]),
        json!(["tick", 20]),
    ];
    let events = run_calls(&bench, &app, &calls);
    assert!(named(&events, "spawn").is_empty(), "{events:?}");
    assert_eq!(named(&events, "threw").len(), 1, "{events:?}");
}
