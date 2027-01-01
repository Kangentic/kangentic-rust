//! `fixtures/record/delivery.ts`

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::ToolBreakdownReplayResult;
use kangentic_agent_common::Platform;
use kangentic_automations::held_messages::{HoldOutcome, HoldTaskMessage};
use kangentic_automations::turn_end::turn_app::AgentMessage;
use kangentic_automations::{AbortController, AbortSignal};
use kangentic_git_core::error::{Cause, PlainError};
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::create::spare_worktree::{
    ReferencedFolders, SpareInputs, SpareProjectHooks,
};
use kangentic_git_worktrees::removal::project_ownership::{DatabaseFailure, OwnerDatabase};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::{
    AppConfigGit, LeftoverProcessOutcome, LeftoverProcessPlace, LeftoverProcessReport, Number,
    PerToolStat, Task,
};
use kangentic_transition_engine::messages::injection_plan::InjectionRestartReason;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay, sorted};
use super::cases;
use super::world::{FakeApp, World};
use crate::app::{Failure, MainWindow};
use crate::cleanup::leftover_process_reports::{
    LeftoverProcessReports, REPORT_MAX_WAIT, REPORT_QUIET, ReapInFlight, ReportSender,
};
use crate::files::session_file_delivery::capture_name;
use crate::messages::exit_message_carry::{
    CarriedExitMessage, CarriedExitMessages, CarriedTo, CarryingFate, MessageHolder,
    carry_exit_message,
};
use crate::messages::exit_message_delivery::deliver_through;
use crate::projects::tool_breakdown_repair::ToolBreakdownRepair;
use crate::worktrees::default_base_branch::first_named;
use crate::worktrees::spare_worktrees::{
    SparePool, SpareSweeps, inputs_of, is_unplaced, spare_inputs, worktree_folders_of,
};
use kangentic_port_fixtures::Log;

impl MessageHolder for FakeApp {
    fn hold(&self, message: &HoldTaskMessage) -> Result<HoldOutcome, Failure> {
        let asked = json!([message.project_id, message.task_id, message.message]);
        Ok(match self.ask("hold", asked)?.as_str() {
            Some(error) => HoldOutcome::Refused {
                error: error.to_owned(),
            },
            None => HoldOutcome::Held {
                display_id: Number::from(1_u32),
                row_id: String::new(),
            },
        })
    }
}

fn inputs_as_recorded(inputs: Option<&SpareInputs>) -> Value {
    json!(inputs.map(|inputs| json!({
        "baseBranch": inputs.base_branch, "initScript": inputs.init_script,
        "linkNodeModules": inputs.link_node_modules, "copyFiles": inputs.copy_files, "linkFolders": inputs.link_folders,
    })))
}

fn in_order(folders: HashSet<String>) -> BTreeSet<String> {
    folders.into_iter().collect()
}

impl SparePool for FakeApp {
    fn stop(&self, project_path: &str) -> LocalBoxFuture<'static, ()> {
        let stopped = self.later("stop-spares", json!([project_path]));
        Box::pin(async { drop(stopped.await) })
    }

    fn sweep(
        &self,
        project_path: &str,
        inputs: Option<SpareInputs>,
        referenced: ReferencedFolders,
    ) -> LocalBoxFuture<'static, Result<(), WorktreeError>> {
        let folders = in_order(referenced().unwrap());
        let asked = json!([project_path, inputs_as_recorded(inputs.as_ref()), folders]);
        let swept = self.later("sweep-spares", asked);
        Box::pin(async {
            swept
                .await
                .map(drop)
                .map_err(|error| PlainError::new(error.to_string()).into())
        })
    }
}

/// What a project says of its spares, or why it cannot.
struct KnownProject {
    is_on_host: bool,
    git: Result<AppConfigGit, String>,
    branch_of_board: Option<String>,
    tasks: Result<Vec<Task>, String>,
}

impl KnownProject {
    fn of(fake: &FakeApp) -> Self {
        let read = |name: &str| -> Result<Value, String> {
            let answer: Option<Value> = fake.quiet(name, "");
            let answer = answer.unwrap_or(Value::Null);
            match answer["$throws"].as_str() {
                Some(message) => Err(message.to_owned()),
                None => Ok(answer),
            }
        };
        let rows = |value: Value| -> Vec<Task> {
            serde_json::from_value::<Option<_>>(value)
                .unwrap()
                .unwrap_or_default()
        };
        Self {
            is_on_host: fake.quiet("remote", "").unwrap_or_default(),
            git: read("git").map(|git| serde_json::from_value(git).unwrap()),
            branch_of_board: fake.quiet("board-branch", ""),
            tasks: read("tasks").and_then(|tasks| {
                let mut tasks = rows(tasks);
                tasks.extend(rows(read("archived")?));
                Ok(tasks)
            }),
        }
    }
}

impl OwnerDatabase for KnownProject {
    fn token(&self) -> Result<Option<String>, DatabaseFailure> {
        unreachable!()
    }

    fn set_token(&self, _: &str) -> Result<(), DatabaseFailure> {
        unreachable!()
    }

    fn tasks(&self) -> Result<Vec<Task>, DatabaseFailure> {
        self.tasks.clone().map_err(DatabaseFailure::from)
    }

    fn session_ids(&self) -> Result<Vec<String>, DatabaseFailure> {
        unreachable!()
    }
}

impl SpareProjectHooks for KnownProject {
    fn inputs(&self) -> Result<Option<SpareInputs>, Cause> {
        let failed = |message: &String| Arc::new(PlainError::new(message.clone())) as Cause;
        inputs_of(
            self.is_on_host,
            || self.git.as_ref().map_err(failed).cloned(),
            || self.branch_of_board.clone(),
        )
    }

    fn referenced_folders(&self) -> Result<HashSet<String>, Cause> {
        crate::worktrees::spare_worktrees::referenced_worktree_folders(self)
    }
}

type OnOutcome = Rc<dyn Fn(InjectionReport)>;

struct Delivery {
    fake: Rc<FakeApp>,
    carrying: CarriedExitMessages,
    carried: RefCell<Vec<CarriedExitMessage>>,
    on_outcome: Rc<RefCell<Option<OnOutcome>>>,
    abort: RefCell<AbortController>,
    reports: Rc<LeftoverProcessReports>,
    reaps: RefCell<Vec<Option<ReapInFlight>>>,
    repair: ToolBreakdownRepair,
    spares: SpareSweeps,
}

fn app(bench: &Rc<Bench>, world: World) -> Delivery {
    let fake = FakeApp::new(bench, world);
    let reports = LeftoverProcessReports::new(
        bench.timers.clone(),
        bench.clone(),
        fake.clone(),
        REPORT_QUIET,
        REPORT_MAX_WAIT,
    );
    Delivery {
        carrying: CarriedExitMessages {
            holder: fake.clone(),
            repos: fake.repos(),
            reports: fake.clone(),
        },
        carried: RefCell::default(),
        on_outcome: Rc::default(),
        abort: RefCell::default(),
        reports,
        reaps: RefCell::default(),
        repair: ToolBreakdownRepair {
            databases: fake.clone(),
            stamps: bench.clone(),
            reports: fake.clone(),
        },
        spares: SpareSweeps {
            pool: fake.clone(),
            background: bench.clone(),
            reports: fake.clone(),
        },
        fake,
    }
}

#[derive(Deserialize)]
struct Fate {
    kind: String,
    reason: Option<String>,
}

fn fate(values: &Values<'_>, index: usize) -> CarryingFate {
    let fate: Fate = values.get(index);
    match (fate.kind.as_str(), fate.reason.as_deref()) {
        ("yield", _) => CarryingFate::Yield,
        (_, Some("model")) => CarryingFate::Restart(InjectionRestartReason::Model),
        (_, Some("effort")) => CarryingFate::Restart(InjectionRestartReason::Effort),
        (_, Some("plan-mode")) => CarryingFate::Restart(InjectionRestartReason::PlanMode),
        (kind, reason) => panic!("no fate {kind} {reason:?}"),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    outcome: String,
    reached_permission_prompt: bool,
    reason: Option<String>,
}

fn report_of(values: &Values<'_>) -> InjectionReport {
    let ended: Outcome = values.get(0);
    InjectionReport {
        task_id: "t".to_owned(),
        session_id: "s".to_owned(),
        commands: Vec::new(),
        outcome: match ended.outcome.as_str() {
            "confirmed" => ReportOutcome::Confirmed,
            "unconfirmed" => ReportOutcome::Unconfirmed,
            "failed" => ReportOutcome::Failed,
            _ => ReportOutcome::Cancelled,
        },
        unconfirmed_commands: Vec::new(),
        discarded_draft: None,
        interrupted_turn: false,
        escalated: false,
        reason: ended.reason,
        text_reached_agent: false,
        reached_permission_prompt: ended.reached_permission_prompt,
    }
}

fn deliver(app: &Delivery, values: &Values<'_>) -> Answer {
    let message = AgentMessage {
        task_id: "t".to_owned(),
        session_id: "s".to_owned(),
        message: values.text(0),
        mode: values.get(1),
        verifier: None,
        freshly_spawned: false,
    };
    let reason: Option<String> = values.get(2);
    let signal: AbortSignal = app.abort.borrow().signal().clone();
    let (fake, on_outcome) = (app.fake.clone(), app.on_outcome.clone());
    let delivered = deliver_through(
        move |message, commands, options| {
            let commands: Vec<Value> = commands
                .iter()
                .map(|command| json!([command.text, command.verify]))
                .collect();
            let has_verifier = options.verifier.is_some();
            let asked = json!([
                message.task_id,
                message.session_id,
                commands,
                options.mode,
                has_verifier
            ]);
            fake.tell::<()>("schedule", asked);
            *on_outcome.borrow_mut() = options.on_outcome;
        },
        &message,
        &signal,
        reason.as_deref(),
        Rc::new(|| "The keys reached a permission prompt, so they may have answered it.".into()),
    );
    Answer::later(async move { delivered.await.map(|()| Value::Null) })
}

#[derive(Deserialize)]
struct Replayed {
    breakdowns: IndexMap<String, Vec<PerToolStat>>,
    unreadable: Vec<String>,
}

fn repair(app: &Delivery, project_id: String) -> Answer {
    let (repair, fake) = (app.repair.clone(), app.fake.clone());
    Answer::later(async move {
        let replay = |folder: &str, ids: &[String]| -> LocalBoxFuture<'static, _> {
            let replayed = fake.later("replay", json!([folder, ids]));
            Box::pin(async {
                let replayed: Replayed = serde_json::from_value(replayed.await?)?;
                Ok(ToolBreakdownReplayResult {
                    breakdowns: replayed.breakdowns,
                    unreadable: replayed.unreadable,
                })
            })
        };
        let result = repair.repair(&project_id, "/p/sessions", &replay).await?;
        Ok(json!(result))
    })
}

fn identity_of(identity: &ProcessIdentity) -> Value {
    json!({ "pid": identity.pid, "startKey": identity.start_key })
}

fn call(app: &Delivery, method: &str, values: &Values<'_>) -> Answer {
    let fake = &app.fake;
    let optional = |index: usize| values.get::<Option<String>>(index);
    match method {
        "carry" => {
            let message = CarriedExitMessage {
                message: values.text(0),
                run_id: values.text(1),
            };
            let mut carried = app.carried.borrow_mut();
            let detail = carry_exit_message(&mut carried, message, fate(values, 2), "Review");
            return Answer::Now(detail.map(Value::from).map_err(Failure::from));
        }
        "hold-carried" => {
            let project_id = values.text(0);
            let to = CarriedTo {
                project_id: &project_id,
                task_id: "task-1234567890",
                column_name: "Review",
                restart_failed: values.get::<Option<bool>>(1).unwrap_or_default(),
            };
            let mut carried = app.carried.borrow_mut();
            app.carrying.hold(&mut carried, to);
            return Answer::Now(Ok(json!(carried.len())));
        }
        "runs" => return Answer::Now(Ok(fake.rows("p", "SELECT id, detail FROM automation_runs"))),
        "deliver" => return deliver(app, values),
        "outcome" => {
            let on_outcome = app.on_outcome.borrow().clone();
            if let Some(on_outcome) = on_outcome {
                on_outcome(report_of(values));
            }
        }
        "abort" => app.abort.borrow().abort(),
        "new-signal" => *app.abort.borrow_mut() = AbortController::new(),
        "begin" => app.reaps.borrow_mut().push(Some(app.reports.begin_reap())),
        "release" => drop(app.reaps.borrow_mut()[values.get::<usize>(0)].take()),
        "add" => {
            let (name, showing) = (values.text(0), fake.clone());
            let send = Rc::new(move |report: &LeftoverProcessReport| {
                showing.ask(&name, json!([report])).map(drop)
            });
            let entries: Vec<LeftoverEntry> = values.get(1);
            let titles: HashMap<String, String> = values.get(2);
            app.reports.add(
                send,
                &entries,
                &titles,
                values.get(3),
                optional(4).as_deref(),
            );
        }
        "remember" => app
            .reports
            .remember_left(&values.get::<Vec<LeftoverEntry>>(0), &values.text(1)),
        "left" => {
            let left = app
                .reports
                .left_in_worktree(&values.text(0), &values.text(1));
            return Answer::Now(Ok(left.iter().map(identity_of).collect()));
        }
        "resolve" => {
            let resolved = app.reports.resolve(&values.text(0)).map(|identity| {
                json!({
                    "pid": identity.process.pid, "startKey": identity.process.start_key, "taskId": identity.task_id,
                    "projectPath": identity.project_path, "place": identity.place, "outcome": identity.outcome,
                })
            });
            return Answer::Now(Ok(json!(resolved)));
        }
        "listen" => {
            let hearing = fake.clone();
            app.reports.set_report_listener(Some(Rc::new(move |report| {
                hearing.tell("heard", json!([report.id]))
            })));
        }
        "unlisten" => app.reports.set_report_listener(None),
        "publish" => {
            let window: Rc<dyn MainWindow> = fake.clone();
            let entries: Vec<LeftoverEntry> = values.get(0);
            let project = optional(1);
            app.reports
                .publish(&window, &entries, &HashMap::new(), true, project.as_deref());
        }
        "repair" => return repair(app, values.text(0)),
        "close" => fake.close(&values.text(0)),
        "breakdowns" => {
            let query = "SELECT id, tool_breakdown FROM sessions WHERE tool_breakdown LIKE '%:1,%' ORDER BY id";
            return Answer::Now(Ok(fake.rows("p", query)));
        }
        "saved" => {
            let query =
                "SELECT key, value FROM schema_meta WHERE key LIKE 'tool_breakdown%' ORDER BY key";
            return Answer::Now(Ok(fake.rows("p", query)));
        }
        "sweep-at-open" => app
            .spares
            .sweep_at(&values.text(0), Arc::new(KnownProject::of(fake))),
        "discard-spares" => {
            let (spares, path) = (app.spares.clone(), values.text(0));
            let known = values.get::<bool>(1).then(|| KnownProject::of(fake));
            return Answer::later(async move {
                let database = known.as_ref().map(|known| known as &dyn OwnerDatabase);
                spares.discard(&path, database).await?;
                Ok(Value::Null)
            });
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn replays_what_reaches_an_agent_or_the_user() {
    let fixtures = [
        "carried-exit-messages",
        "exit-deliveries",
        "leftover-reports",
        "tool-breakdown-repairs",
        "spare-sweeps",
    ];
    for fixture in fixtures {
        replay(fixture, app, call);
    }
}

#[test]
fn says_what_a_spare_is_made_with() {
    let mut without_script = 0;
    for case in cases("spare-inputs") {
        let git: AppConfigGit = case.argument(0);
        let of_settings = git.default_base_branch.clone();
        let has_script = git
            .init_script
            .as_deref()
            .is_some_and(|script| !script.trim().is_empty());
        let is_ours = git.worktrees_enabled && !has_script;
        let inputs = spare_inputs(git.clone(), || {
            first_named(case.argument(1), || of_settings)
        });
        if is_ours {
            // Better than the original, which makes none without a script.
            case.assert_returns(&Value::Null);
            let expected = SpareInputs {
                base_branch: "trunk".to_owned(),
                init_script: String::new(),
                link_node_modules: git.link_node_modules,
                copy_files: git.copy_files,
                link_folders: git.link_folders,
            };
            assert_eq!(inputs, Some(expected));
            without_script += 1;
        } else {
            case.assert_returns(&sorted(inputs_as_recorded(inputs.as_ref())));
        }
    }
    assert_eq!(without_script, 2);
}

#[test]
fn knows_the_worktree_folders_that_tasks_name() {
    for case in cases("worktree-folders") {
        case.assert_returns(&in_order(worktree_folders_of(
            &case.argument::<Vec<Task>>(0),
        )));
    }
    for case in cases("spare-unplaced") {
        case.assert_returns(&is_unplaced(&case.argument(0)));
    }
}

#[test]
fn names_the_copy_of_a_file() {
    let now: jiff::Timestamp = super::bench::NOW.parse().unwrap();
    #[expect(clippy::cast_precision_loss, reason = "a date fits")]
    let now = now.as_millisecond() as f64;
    for (system, platform) in [("windows", Platform::Windows), ("linux", Platform::Linux)] {
        for case in cases(&format!("capture-names-{system}")) {
            case.assert_returns(&capture_name(platform, &case.argument::<String>(0), now));
        }
    }
}

/// The original forgets the oldest one past 500 (`MAX_RETAINED_PROCESS_IDS`).
#[test]
fn keeps_only_the_newest_ids_of_processes() {
    let bench = Bench::new();
    let app = app(&bench, World::default());
    let entries: Vec<LeftoverEntry> = (0..=500)
        .map(|pid| LeftoverEntry {
            task_id: "t".to_owned(),
            pid,
            start_key: String::new(),
            label: "node".to_owned(),
            outcome: LeftoverProcessOutcome::Kept,
            reason: None,
            because: None,
            place: LeftoverProcessPlace::Worktree,
        })
        .collect();
    app.reports.add(
        Rc::new(|_| Ok(())),
        &entries,
        &HashMap::new(),
        true,
        Some("/p"),
    );
    let left = app.reports.left_in_worktree("/p", "t");
    assert_eq!(left.len(), 500);
    assert_eq!(left[0].pid, 1);
}

/// `flush` of `leftover-process-reports.ts`: a report the window does not take is written to the log, and who
/// listens for reports still hears it.
#[test]
fn a_report_of_left_processes_that_cannot_be_sent_is_still_heard() {
    let log = Log::listen();
    let bench = Bench::new();
    let delivery = app(&bench, World::default());
    let heard = Rc::new(RefCell::new(0));
    let hearing = heard.clone();
    delivery
        .reports
        .set_report_listener(Some(Rc::new(move |_| *hearing.borrow_mut() += 1)));
    let entry: LeftoverEntry = serde_json::from_value(json!({
        "taskId": "t", "pid": 7, "startKey": "k", "label": "node", "outcome": "stopped",
        "reason": null, "because": null, "place": "worktree",
    }))
    .unwrap();
    let send: ReportSender = Rc::new(|_| Err(Failure::from("the window went away")));
    delivery
        .reports
        .add(send, &[entry], &HashMap::new(), true, None);
    bench.tick(REPORT_MAX_WAIT.as_secs_f64() * 1000.0);
    assert_eq!(*heard.borrow(), 1);
    let said =
        "[TASK-REAP] Could not send the leftover-process report (non-fatal): the window went away";
    log.assert_says(&[said], &[]);
}
