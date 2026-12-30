//! `fixtures/record/columns.ts`

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use kangentic_automations::SentMessageRuns;
use kangentic_automations::app::{InjectionOutcome, InjectionReport as SentReport};
use kangentic_automations::turn_app::AgentMessage;
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{BoardProfile, Project, SessionUsage, Swimlane, Task};
use kangentic_transition_engine::column_capacity::ColumnHolder;
use kangentic_transition_engine::injection_plan::{EffortReports, InjectionRestartReason};
use kangentic_transition_engine::spawn_progress::{SpawnPhase, SpawnProgress};
use kangentic_transition_engine::terminal_submit_scheduler::{InjectionReport, ReportOutcome};
use serde::Deserialize;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay, sorted};
use super::cases;
use super::terminals::FakeAgents;
use super::world::{FakeApp, World};
use crate::app::{ColumnSlots, Failure, QueuedStart};
use crate::auto_command_outcome::{AutoCommandOutcomes, MessagedTask};
use crate::column_run_groups::{RunGroups, positions_in_run_order};
use crate::live_session_fate::{
    LiveMove, LiveSessionFate, LiveSessionFateFacts, LiveSessionFates, SessionChange,
};
use crate::move_ends_agent::{MoveEndsAgent, exit_agent_ending_reason, move_ends_agent};
use crate::owed_message_delivery::{
    BackgroundMessages, OnMessageOutcome, OwedDelivery, OwedMessages, report_of_paste, sent_report,
};
use crate::plan_exit_target::plan_exit_target_for;
use crate::queue_snapshot::read_queue_snapshot;
use crate::task_profile::{BoardProfileList, load_task_profile};

const TASK: &str = "task-1234567890";

impl BoardProfileList for FakeApp {
    fn list(&self, project_path: Option<&str>) -> Result<Vec<BoardProfile>, Failure> {
        let profiles = self.ask("profiles", json!([project_path]))?;
        Ok(serde_json::from_value::<Option<_>>(profiles)?.unwrap_or_default())
    }
}

impl EffortReports for FakeApp {
    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        let usage: Value = self.quiet("usage", "")?;
        serde_json::from_value(usage[session_id].clone()).unwrap()
    }

    fn first_reported_effort(&self, session_id: &str) -> Option<String> {
        self.quiet("first-effort", session_id)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Holder {
    project_id: String,
    task_id: String,
    session_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Queued {
    id: String,
    project_id: String,
    task_id: String,
    #[serde(default)]
    transient: bool,
}

impl ColumnSlots for FakeApp {
    fn blocks(&self, project_id: &str, task_id: &str) -> bool {
        self.tell::<Option<bool>>("blocks", json!([project_id, task_id]))
            .unwrap_or_default()
    }

    fn holders(&self) -> Vec<ColumnHolder> {
        let holders: Option<Vec<Holder>> = self.tell("holders", json!([]));
        let holders = holders.unwrap_or_default().into_iter();
        holders
            .map(|holder| ColumnHolder {
                project_id: holder.project_id,
                task_id: holder.task_id,
                session_id: holder.session_id,
            })
            .collect()
    }

    fn claims(&self, project_id: &str) -> HashSet<String> {
        self.tell::<Option<_>>("claims", json!([project_id]))
            .unwrap_or_default()
    }

    fn queued(&self) -> Vec<QueuedStart> {
        let queued: Vec<Queued> = self.quiet("queued", "").unwrap_or_default();
        let queued = queued.into_iter();
        queued
            .map(|start| QueuedStart {
                id: start.id,
                project_id: start.project_id,
                task_id: start.task_id,
                column_exempt: start.transient,
            })
            .collect()
    }
}

/// Keeps who hears of the last message.
struct Sender(Rc<FakeApp>, RefCell<Option<OnMessageOutcome>>);

impl BackgroundMessages for Sender {
    fn send(&self, message: AgentMessage, on_outcome: OnMessageOutcome) {
        let AgentMessage {
            task_id,
            session_id,
            message,
            mode,
            verifier,
            freshly_spawned,
        } = message;
        let asked = json!([
            task_id,
            session_id,
            message,
            mode,
            verifier.is_some(),
            freshly_spawned
        ]);
        self.0.tell::<()>("message", asked);
        *self.1.borrow_mut() = Some(on_outcome);
    }
}

struct Columns {
    fake: Rc<FakeApp>,
    fates: LiveSessionFates,
    progress: Rc<SpawnProgress>,
    sender: Rc<Sender>,
    owed: OwedMessages,
}

fn app(bench: &Rc<Bench>, world: World) -> Columns {
    let fake = FakeApp::new(bench, world);
    let sender = Rc::new(Sender(fake.clone(), RefCell::default()));
    Columns {
        fates: LiveSessionFates {
            repos: fake.repos(),
            sessions: fake.clone(),
            efforts: fake.clone(),
            slots: fake.clone(),
            agents: Rc::new(FakeAgents(fake.clone())),
            timers: bench.timers.clone(),
        },
        progress: SpawnProgress::new(bench.timers.clone(), Rc::new(|_, _| {})),
        owed: OwedMessages {
            repos: fake.repos(),
            sessions: fake.clone(),
            outcomes: AutoCommandOutcomes {
                repos: fake.repos(),
                window: fake.clone(),
                reports: fake.clone(),
            },
            sent_runs: Rc::new(SentMessageRuns::new(fake.clone())),
            messages: sender.clone(),
        },
        sender,
        fake,
    }
}

const fn reason_name(reason: InjectionRestartReason) -> &'static str {
    match reason {
        InjectionRestartReason::Model => "model",
        InjectionRestartReason::Effort => "effort",
        InjectionRestartReason::PlanMode => "plan-mode",
    }
}

fn fate_as_recorded(fate: &LiveSessionFate) -> Value {
    match fate {
        LiveSessionFate::Switch => json!({ "kind": "switch" }),
        LiveSessionFate::Handoff { target_agent } => {
            json!({ "kind": "handoff", "targetAgent": target_agent })
        }
        LiveSessionFate::Restart(reason) => {
            json!({ "kind": "restart", "reason": reason_name(*reason) })
        }
        LiveSessionFate::Yield => json!({ "kind": "yield" }),
        LiveSessionFate::Keep => json!({ "kind": "keep" }),
    }
}

fn restart_reason(name: &str) -> InjectionRestartReason {
    match name {
        "model" => InjectionRestartReason::Model,
        "effort" => InjectionRestartReason::Effort,
        "plan-mode" => InjectionRestartReason::PlanMode,
        other => panic!("no reason {other}"),
    }
}

fn read_fate(app: &Columns, values: &Values<'_>) -> Result<Value, Failure> {
    let project_id = values.text(0);
    let project: Option<Project> = values.get(3);
    let to_lane: Option<Swimlane> = values.get(2);
    let fate = app.fates.read(LiveMove {
        project_id: &project_id,
        project: project.as_ref(),
        task: &values.get::<Task>(1),
        live_session_id: "s",
        to_lane: to_lane.as_ref(),
        global_permission_mode: &|| app.fake.tell("global-mode", json!([])),
    })?;
    Ok(fate_as_recorded(&fate))
}

const fn group_name(group: RunGroup) -> &'static str {
    match group {
        RunGroup::Holding => "holding",
        RunGroup::InLine => "inLine",
        RunGroup::Parked => "parked",
    }
}

/// A report as the original writes it, where what is left out has a meaning.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report {
    task_id: String,
    session_id: String,
    commands: Vec<String>,
    outcome: String,
    unconfirmed_commands: Vec<String>,
    discarded_draft: Option<String>,
    interrupted_turn: bool,
    escalated: bool,
    reason: Option<String>,
    text_reached_agent: Option<bool>,
}

impl From<Report> for InjectionReport {
    fn from(report: Report) -> Self {
        Self {
            task_id: report.task_id,
            session_id: report.session_id,
            commands: report.commands,
            outcome: match report.outcome.as_str() {
                "confirmed" => ReportOutcome::Confirmed,
                "unconfirmed" => ReportOutcome::Unconfirmed,
                "failed" => ReportOutcome::Failed,
                "cancelled" => ReportOutcome::Cancelled,
                other => panic!("no outcome {other}"),
            },
            unconfirmed_commands: report.unconfirmed_commands,
            discarded_draft: report.discarded_draft,
            interrupted_turn: report.interrupted_turn,
            escalated: report.escalated,
            reason: report.reason,
            text_reached_agent: report.text_reached_agent.unwrap_or(true),
            reached_permission_prompt: false,
        }
    }
}

/// The report of a message as the original writes it.
pub(super) fn as_recorded(report: &InjectionReport) -> Value {
    let mut recorded = json!({
        "taskId": report.task_id, "sessionId": report.session_id, "commands": report.commands,
        "outcome": report.outcome, "unconfirmedCommands": report.unconfirmed_commands,
        "discardedDraft": report.discarded_draft, "interruptedTurn": report.interrupted_turn,
        "escalated": report.escalated, "textReachedAgent": report.text_reached_agent,
    });
    if let Some(reason) = &report.reason {
        recorded["reason"] = json!(reason);
    }
    recorded
}

fn nothing_or(result: Result<(), Failure>) -> Answer {
    match result {
        Ok(()) => Answer::Nothing,
        Err(error) => Answer::Now(Err(error)),
    }
}

fn call(app: &Columns, method: &str, values: &Values<'_>) -> Answer {
    let fake = &app.fake;
    let optional = |index: usize| values.get::<Option<String>>(index);
    let rows = |query: &str| Answer::Now(Ok(fake.rows("p", query)));
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "sql" => fake.execute(&values.text(0), &values.text(1)),
        "profile" => {
            let profile = load_task_profile(
                &**fake,
                TASK,
                optional(0).as_deref(),
                optional(1).as_deref(),
            );
            return Answer::Now(Ok(json!(profile.map(|profile| profile.name))));
        }
        "plan-exit" => {
            let repos = fake.repos();
            let columns = repos.of(Some("p")).unwrap();
            let (task, from, path) = (values.get(0), values.text(1), optional(2));
            let target =
                plan_exit_target_for(&**fake, &task, &from, &columns.swimlanes(), path.as_deref())
                    .unwrap();
            return Answer::Now(Ok(json!(target.map(|column| column.name))));
        }
        "fate" => return Answer::Now(read_fate(app, values)),
        "starting" => app
            .progress
            .emit(&values.text(0), SpawnPhase::StartingAgent),
        "groups" => {
            let groups = RunGroups::read(&**fake, &app.progress, &values.text(0));
            let task_ids: Vec<String> = values.get(1);
            let names = task_ids.iter().map(|id| json!(group_name(groups.of(id))));
            return Answer::Now(Ok(names.collect()));
        }
        "positions" => {
            let read = || RunGroups::read(&**fake, &app.progress, "p");
            let cards: Vec<Task> = values.get(0);
            let placed = positions_in_run_order(cards, &values.get::<Vec<Swimlane>>(1), read);
            let placed = placed.iter().map(|task| json!([task.id, task.position]));
            return Answer::Now(Ok(placed.collect()));
        }
        "queue" => {
            let snapshot = read_queue_snapshot(&fake.repos(), &**fake);
            return Answer::Now(snapshot.map(|snapshot| json!(snapshot)));
        }
        "report" => {
            let project_id = optional(0);
            let task = MessagedTask {
                project_id: project_id.as_deref(),
                id: TASK,
                title: "Fix it",
            };
            return nothing_or(
                app.owed
                    .outcomes
                    .report(task, &values.get::<Report>(1).into()),
            );
        }
        "recorded" => {
            return rows(
                "SELECT id, auto_command_state, auto_command_text, auto_command_error, auto_command_at FROM tasks",
            );
        }
        "owe" => {
            let (project_id, session_id, swimlane_id) =
                (values.text(0), values.text(1), values.text(2));
            let messages: Vec<_> = values.get(3);
            let owed = app
                .owed
                .owe_while_queued(&project_id, &session_id, &swimlane_id, &messages);
            return Answer::Now(owed.map(Value::from));
        }
        "owed" => return rows("SELECT id, owed_messages FROM sessions ORDER BY id"),
        "deliver" => {
            let verifies: bool = values.get(3);
            return nothing_or(app.owed.deliver(OwedDelivery {
                project_id: values.text(0),
                task_id: values.text(1),
                session_id: "s".to_owned(),
                messages: values.get(2),
                verifier: verifies.then(any_verifier),
            }));
        }
        "outcome" => {
            let on_outcome = app.sender.1.borrow().clone().unwrap();
            return nothing_or(on_outcome(values.get::<Report>(0).into()));
        }
        "runs" => return rows("SELECT id, status, detail FROM automation_runs ORDER BY id"),
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

fn any_verifier() -> CommandVerifier {
    Rc::new(|_, _, _| Box::pin(async { Ok(true) }))
}

#[test]
fn replays_what_a_column_does_to_an_agent() {
    let fixtures = [
        "plan-exits",
        "live-session-fates",
        "run-groups",
        "queue-snapshots",
        "auto-command-outcomes",
        "owed-messages",
    ];
    for fixture in fixtures {
        replay(fixture, app, call);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Facts {
    has_destination: bool,
    active_isolated_swimlane_id: Option<String>,
    target_isolated_swimlane_id: Option<String>,
    target_force_fresh: bool,
    target_agent: String,
    is_agent_change: bool,
    restart_reason: Option<String>,
    session_running: bool,
    column_blocks: bool,
}

#[test]
fn decides_what_a_move_does_to_a_session() {
    for case in cases("decided-fates") {
        let facts: Facts = case.argument(0);
        let decided = LiveSessionFateFacts {
            sessions: facts.has_destination.then_some(SessionChange {
                active_isolated_swimlane_id: facts.active_isolated_swimlane_id,
                target_isolated_swimlane_id: facts.target_isolated_swimlane_id,
                target_force_fresh: facts.target_force_fresh,
            }),
            target_agent: facts.target_agent,
            is_agent_change: facts.is_agent_change,
            restart_reason: facts.restart_reason.as_deref().map(restart_reason),
            is_held_back: facts.session_running && facts.column_blocks,
        };
        case.assert_returns(&fate_as_recorded(&decided.decide()));
    }
}

#[test]
fn says_why_a_message_is_not_sent() {
    for case in cases("moves-that-end-agents") {
        let to_lane: Option<Swimlane> = case.argument(0);
        let fate: Option<Value> = case.argument(1);
        let fate = fate.map(|fate| match fate["kind"].as_str().unwrap() {
            "switch" => LiveSessionFate::Switch,
            "handoff" => LiveSessionFate::Handoff {
                target_agent: fate["targetAgent"].as_str().unwrap().to_owned(),
            },
            "restart" => LiveSessionFate::Restart(restart_reason(fate["reason"].as_str().unwrap())),
            "yield" => LiveSessionFate::Yield,
            _ => LiveSessionFate::Keep,
        });
        let ending = move_ends_agent(to_lane.as_ref());
        let name = ending.map(|ending| match ending {
            MoveEndsAgent::Todo => "todo",
            MoveEndsAgent::Done => "done",
            MoveEndsAgent::Parked => "parked",
        });
        let reason = exit_agent_ending_reason(ending, to_lane.as_ref(), fate.as_ref());
        case.assert_returns(&json!([name, reason]));
    }
}

/// `runBackgroundPaste` of `agent-message-delivery.ts`: a paste that was called off is reported as cancelled, with
/// its message among those that did not arrive.
#[test]
fn a_paste_that_was_called_off_is_reported_as_cancelled() {
    for outcome in [InjectionOutcome::Aborted, InjectionOutcome::Cancelled] {
        let sent = SentReport {
            session_id: "s".to_owned(),
            outcome,
            reason: None,
            may_have_reached_agent: false,
        };
        let report = report_of_paste("t", "run the tests", &sent);
        assert_eq!(sent_report(&report).outcome, InjectionOutcome::Cancelled);
        assert_eq!(report.unconfirmed_commands, ["run the tests"]);
        assert!(!report.text_reached_agent);
    }
}

/// The report of a paste says less than the one that a card shows.
#[test]
fn fills_in_the_report_of_a_paste() {
    for case in cases("paste-reports") {
        let (message, status): (String, String) = (case.argument(0), case.argument(1));
        let failure: Option<String> = case.argument(2);
        let is_live = status == "running";
        let (outcome, reason) = match &failure {
            _ if !is_live => {
                let gone = "The session was no longer running.";
                (InjectionOutcome::Failed, Some(gone.to_owned()))
            }
            Some(failure) => {
                let reason = format!("The message could not be pasted: {failure}");
                (InjectionOutcome::Failed, Some(reason))
            }
            None => (InjectionOutcome::Unconfirmed, None),
        };
        let sent = SentReport {
            session_id: "s".to_owned(),
            outcome,
            reason,
            may_have_reached_agent: is_live,
        };
        let report = report_of_paste("t", &message, &sent);
        assert_eq!(sent_report(&report), sent);
        case.assert_returns(&sorted(as_recorded(&report)));
    }
}
