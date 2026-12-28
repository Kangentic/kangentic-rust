//! `fixtures/record/spawns.ts`: the start of a task's agent, and a row that is run again. The engine, the runner of
//! the rows and the messages that are held are the real ones.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::CliTargets;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::node_path::ProcessDirectory;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;
use kangentic_agent_launch::launch::ShimLauncher;
use kangentic_agent_launch::plan_approval::PlanApprovalSpawns;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_automations::adapters::{RunScriptAdapter, WebhookAdapter};
use kangentic_automations::held_messages::{HeldMessages, HeldParts, HoldTaskMessage};
use kangentic_automations::turn_app::AgentMessage;
use kangentic_automations::turn_end::{
    AgentMessages, ColumnEngine, EngineCheck, EngineRun, EngineSubject, MessageParts, MoveFromRow,
    RecapKind, RecapTurns, TurnEndPasses, TypedMessages,
};
use kangentic_automations::{
    AbortController, AbortSignal, AutomationAgent, AutomationFailureNotices, AutomationRegistry,
    AutomationRunner, BackgroundCalls, ConditionChecks, SentMessageRuns,
    show_automation_notification,
};
use kangentic_i18n::Locale;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_shared_types::{AutomationTrigger, LaunchStartPath, SessionStatus, Swimlane, Task};
use kangentic_transition_engine::early_agent::EarlyAgentHandle;
use kangentic_transition_engine::session_disk::SessionDisk;
use kangentic_transition_engine::spawn_progress::SpawnProgress;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::runtime::Runtime;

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
use crate::agent_spawn::{
    AgentSpawns, AppStarts, AutoSpawnOptions, AutoSpawns, EarlyLauncher, ProjectEngines,
    ProjectVerifiers, SettingsLane, SpawnRequest, StartServices, resolve_init_script_mode,
    setup_still_running_for, setup_still_running_note,
};
use crate::app::Failure;
use crate::auto_command_outcome::AutoCommandOutcomes;
use crate::automation_run_again::AutomationsAgain;
use crate::background_call_sink::BackgroundCallSink;
use crate::owed_message_delivery::{BackgroundMessages, MessagesInBackground, OwedMessages};
use crate::pending_conversation_expired::PendingConversationExpired;
use crate::task_git::notices::SpawnNotices;
use crate::task_git::{InitScriptMode, TaskGit};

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

fn launches_nothing() -> crate::task_git::LaunchEarly {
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
