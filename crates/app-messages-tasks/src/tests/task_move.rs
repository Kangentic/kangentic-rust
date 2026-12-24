//! `fixtures/record/task-move.ts`

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::prompt::{TemplateMove, TemplateVars};
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::umami::UmamiProps;
use kangentic_analytics_push::analytics::usage::OnboardingMilestone;
use kangentic_app_services::app::{Agents, ServiceAgent};
use kangentic_app_services::exit_message_carry::CarriedExitMessages;
use kangentic_app_services::pending_conversation_expired::PendingConversationExpired;
use kangentic_app_services::reap_verdict::ReapVerdict;
use kangentic_automations::app::{AutomationNotices, ErrorFacts, StoppedTasks, TaskStop};
use kangentic_automations::turn_app::AgentMessage;
use kangentic_automations::turn_end::Tracked;
use kangentic_automations::{
    AbortController, AbortListener, AbortSignal, AutomationFailureNotices, AutomationRunOutcome,
    AutomationRunSummary, FailureWindow, MessageDelivery, SentMessageRuns, StoppedMarks,
};
use kangentic_db_repositories::TaskRepository;
use kangentic_git_core::worktree_errors::ProjectFolderMissingError;
use kangentic_git_worktrees::git_queue::GitWaitProgress;
use kangentic_git_worktrees::remote_worktree::WorktreeNotOursError;
use kangentic_pty_lifecycle::terminal_submit::{InjectionCommand, InjectionVerifyMode};
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{
    AutomationRunFailure, NotificationInput, OrUnknown, SessionRecord, SessionUsage, StopScriptFailedEvent,
    Swimlane, SwimlaneRole, Task, TaskMoveInput, WorkflowState,
};
use kangentic_transitions::early_agent::{EarlyAgent, EarlyAgentHandle};
use kangentic_transitions::injection_plan::{EffortReports, InjectionRestartReason};
use kangentic_transitions::session_lifecycle::BrowserHolds;
use kangentic_transitions::spawn_progress::SpawnProgress;
use kangentic_transitions::terminal_submit_scheduler::{
    EscalationHandler, InjectionReport, ReportOutcome, ScheduleKeystrokesOptions,
};
use kangentic_workflow_core::agent_app::Background;
use kangentic_workflow_core::app::{Databases, Projects};
use kangentic_workflow_core::{ReopenRecord, WorkflowMove};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::bench::{Answer, Bench, Values, replay};
use super::resumes::{
    HeldOnes, Launches, RowTasks, Terminals, TestRules, held_message, held_ones, throw_if_called_off,
};
use super::sessions::{FakeTasks, FakeTurns, Signals};
use super::world::{FakeApp, World};
use crate::app::{Failure, Held, MainThread, MainWindow, SenderPage, TaskWriteAnnouncer};
use crate::launches::TaskProject;
use crate::own_call_turn_wait::{OwnCalls, OwnTurns};
use crate::task_move::outside::{
    AgentFates, BackgroundMessages, ColumnGroup, ColumnGroups, CommandOutcomes, EarlyLaunch, EarlyStart,
    InitScriptMode, Keystrokes, LiveMove, LiveSessionFate, MoveAnalytics, MoveEndsAgent, MovePush,
    MoveSessions, MoveStart, MoveStarts, MoveVariables, MoveWindow, MoveWorkflows, OnMessageOutcome,
    SessionNumbers, SettingsRestarts, SharedTask, StaleWorktrees, StartTold, TaskBelongings, TaskCleanups,
    Work,
};
use crate::task_move::{MoveOptions, MoveParts, MoveRequest, TaskMover};
use crate::task_move_controllers::MovesInFlight;

/// Asks, waits, and lets the answer change the board.
fn later(fake: &Rc<FakeApp>, name: &str, values: Value) -> Work<'static, Value> {
    let (answer, fake) = (fake.later(name, values), fake.clone());
    Box::pin(async move {
        let answer = answer.await?;
        if let Some(statements) = answer["runs"].as_str() {
            fake.execute("p", statements);
        }
        Ok(answer)
    })
}

impl MoveWorkflows for FakeApp {
    fn task_for_precheck(&self, project_id: &str, task_id: &str) -> Option<Task> {
        let has_answer: Option<bool> = self.tell("precheck", json!([project_id, task_id]));
        if !has_answer.unwrap_or_default() {
            return None;
        }
        let database = Databases::get(self, project_id).unwrap();
        TaskRepository::new(&database, &*self.bench)
            .get_by_id(task_id)
            .unwrap()
    }

    fn check_move(&self, asked: WorkflowMove<'_>) -> Result<Option<String>, Failure> {
        let answer = self.ask(
            "check",
            json!([
                asked.project_id,
                asked.task.id,
                asked.to_swimlane_id,
                asked.origin,
                asked.mover_is_task_agent
            ]),
        )?;
        Ok(serde_json::from_value(answer)?)
    }

    fn is_reopen_move(
        &self,
        project_id: &str,
        task: &Task,
        to_swimlane_id: &str,
        origin: WorkflowMoveOrigin,
    ) -> bool {
        let asked = json!([project_id, task.id, to_swimlane_id, origin]);
        self.tell::<Option<bool>>("reopens", asked).unwrap_or_default()
    }

    fn pause_for_reopen<'a>(&'a self, project_id: &'a str, task: &'a Task) -> Work<'a, Vec<ReopenRecord>> {
        let records = self.later("pause-for-reopen", json!([project_id, task.id]));
        Box::pin(async move {
            let records = records.await?;
            let records = records.as_array().into_iter().flatten();
            Ok(records
                .map(|record| ReopenRecord {
                    home_project_id: record["homeProjectId"].as_str().unwrap().to_owned(),
                    workflow_id: record["workflowId"].as_str().unwrap().to_owned(),
                    entries: Vec::new(),
                })
                .collect())
        })
    }

    fn undo_reopen<'a>(&'a self, project_id: &'a str, records: &'a [ReopenRecord]) -> LocalBoxFuture<'a, ()> {
        let records = records.iter().map(|record| {
            json!({ "homeProjectId": record.home_project_id, "workflowId": record.workflow_id, "entries": [] })
        });
        let undone = self.later("undo-reopen", json!([project_id, records.collect::<Value>()]));
        Box::pin(async move { drop(undone.await.unwrap()) })
    }

    fn state_of(&self, task: &Task, project_id: &str) -> Option<OrUnknown<WorkflowState>> {
        self.tell("workflow-state", json!([task.id, project_id]))
    }

    fn notify_of_task(&self, task: &Task, project_id: Option<&str>) {
        self.tell("workflow-changed", json!([task.id, project_id]))
    }
}

impl MoveSessions for FakeApp {
    fn drain_queue(&self) {
        self.tell("drain", json!([]))
    }

    fn kill_by_task(&self, task_id: &str) -> Result<(), Failure> {
        self.ask("kill-by-task", json!([task_id])).map(drop)
    }

    fn remove_by_task(&self, task_id: &str) -> Result<(), Failure> {
        self.ask("remove-by-task", json!([task_id])).map(drop)
    }
}

impl StoppedTasks for FakeApp {
    fn set_stopped(&self, task_id: &str, stop: Option<TaskStop>) {
        let stop = stop.map(|stop| match stop {
            TaskStop::Turn => "turn",
            TaskStop::Visit => "visit",
        });
        self.tell("stopped", json!([task_id, stop]))
    }
}

impl SessionNumbers for FakeApp {
    fn capture(&self, _: &str, session_id: &str, record: &SessionRecord) -> Result<(), Failure> {
        let asked = json!([session_id, record.id, record.started_at, record.session_type]);
        self.ask("capture", asked).map(drop)
    }

    fn refine_tokens(&self, _: &str, session_id: &str, record_id: &str) {
        self.tell("refine-tokens", json!([session_id, record_id]))
    }

    fn refine_tool_counts(&self, _: &str, session_id: &str, record_id: &str) {
        self.tell("refine-tool-counts", json!([session_id, record_id]))
    }

    fn capture_churn(&self, project: &TaskProject, task: &Task, record_id: &str, base_branch: &str) {
        self.tell("churn", json!([task.id, record_id, project.path, base_branch]))
    }
}

impl BrowserHolds for FakeApp {
    fn destroy_lanes(&self, session_id: &str) -> Result<(), Caught> {
        let destroyed = self.ask("destroy-lanes", json!([session_id]));
        destroyed.map(drop).map_err(|error| self.caught(&*error))
    }

    fn clear_pane_reasons(&self, session_id: &str) {
        self.tell("clear-pane-reasons", json!([session_id]))
    }

    fn release_overrides(&self, session_id: &str) {
        self.tell("release-overrides", json!([session_id]))
    }
}

/// What types into the terminals.
struct Keys {
    fake: Rc<FakeApp>,
    outcomes: RefCell<Vec<OnMessageOutcome>>,
    escalations: RefCell<Vec<Option<EscalationHandler>>>,
}

impl Keys {
    fn typed(&self, event: Value, on_outcome: OnMessageOutcome, escalate: Option<EscalationHandler>) {
        let index = self.outcomes.borrow().len();
        let mut keys = vec![json!("keys"), json!(index)];
        keys.extend(event.as_array().unwrap().clone());
        self.fake.bench.log(Value::Array(keys));
        self.outcomes.borrow_mut().push(on_outcome);
        self.escalations.borrow_mut().push(escalate);
    }
}

impl Keystrokes for Keys {
    fn cancel(&self, task_id: &str) {
        self.fake.tell("cancel-keys", json!([task_id]))
    }

    fn schedule(
        &self,
        task_id: &str,
        session_id: &str,
        commands: &[InjectionCommand],
        options: ScheduleKeystrokesOptions,
    ) {
        let commands = commands.iter().map(|command| {
            let verify = match command.verify {
                InjectionVerifyMode::CommandMatch => "command-match",
                InjectionVerifyMode::Submitted => "submitted",
                InjectionVerifyMode::None => "none",
            };
            json!([command.text, verify])
        });
        let event = json!([
            task_id,
            session_id,
            commands.collect::<Value>(),
            options.mode,
            options.verifier.is_some(),
            options.freshly_spawned
        ]);
        let heard = options.on_outcome.unwrap();
        let on_outcome: OnMessageOutcome = Rc::new(move |report| {
            heard(report);
            Ok(())
        });
        self.typed(event, on_outcome, options.escalate);
    }
}

impl BackgroundMessages for Keys {
    fn send(&self, message: AgentMessage, on_outcome: OnMessageOutcome) {
        let event = json!([
            message.task_id,
            message.session_id,
            [[message.message, "submitted"]],
            message.mode,
            message.verifier.is_some(),
            message.freshly_spawned
        ]);
        self.typed(event, on_outcome, None);
    }
}

impl CommandOutcomes for FakeApp {
    fn report(&self, project_id: &str, task: &Task, report: &InjectionReport) -> Result<(), Failure> {
        let asked = json!([project_id, task.id, report.outcome, report.reason]);
        self.ask("outcome", asked).map(drop)
    }
}

/// Runs no rows. An answer says what they would have done.
struct Groups(Rc<FakeApp>);

fn outcome(ran: &Value) -> AutomationRunOutcome {
    let text = |name: &str| ran[name].as_str().unwrap().to_owned();
    AutomationRunOutcome {
        run_id: text("runId"),
        automation_id: text("automationId"),
        name: text("name"),
        r#type: serde_json::from_value(ran["type"].clone()).unwrap(),
        column_name: text("columnName"),
        status: serde_json::from_value(ran["status"].clone()).unwrap(),
        detail: text("detail"),
    }
}

fn rows_of<'a>(answer: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    answer[name].as_array().into_iter().flatten()
}

impl ColumnGroups for Groups {
    fn run(&self, group: ColumnGroup) -> Work<'static, AutomationRunSummary> {
        let column = |lane: &Option<Swimlane>| lane.as_ref().map(|lane| lane.id.clone());
        let options = json!({
            "ending": group.agent_ending_reason,
            "delivered": group.already_delivered.iter().collect::<Vec<_>>(),
            "paused": group.agent_paused,
            "from": column(&group.from_column),
            "to": column(&group.to_column),
        });
        let asked = json!([
            group.trigger,
            group.project.id,
            group.project.path,
            group.task.id,
            group.task.swimlane_id,
            group.lane.id,
            options
        ]);
        let (answer, log) = (later(&self.0, "group", asked), self.0.bench.clone());
        Box::pin(async move {
            let answer = answer.await?;
            if let Some(progress) = answer["progress"].as_str() {
                (group.on_progress)(progress);
            }
            for says in rows_of(&answer, "says") {
                let run = &says["run"];
                let told = (group.deliver_to_agent)(MessageDelivery {
                    message: says["message"].as_str().unwrap().to_owned(),
                    mode: serde_json::from_value(says["mode"].clone()).unwrap(),
                    signal: group.signal.clone(),
                    run_id: run.as_str().unwrap().to_owned(),
                });
                log.log(match told.await {
                    Ok(detail) => json!(["told", run, detail]),
                    Err(error) => json!(["not-told", run, error.to_string()]),
                });
            }
            if let Some(notice) = answer.get("notice") {
                (group.show_notification)(serde_json::from_value(notice.clone())?)?;
            }
            log.log(json!(["group-over", group.signal.is_aborted()]));
            let has_failed = |ran: &&Value| ran["status"] == "failed";
            Ok(AutomationRunSummary {
                outcomes: rows_of(&answer, "outcomes").map(outcome).collect(),
                failures: rows_of(&answer, "outcomes")
                    .filter(has_failed)
                    .map(outcome)
                    .collect(),
                ..AutomationRunSummary::default()
            })
        })
    }
}

impl AutomationNotices for FakeApp {
    fn show_desktop(&self, input: &NotificationInput) -> Result<(), Failure> {
        self.ask("desktop-notification", json!([input])).map(drop)
    }

    fn notify_phones(&self, input: &NotificationInput) -> Result<(), Failure> {
        self.ask("phone-notification", json!([input])).map(drop)
    }
}

impl FailureWindow for FakeApp {
    fn is_destroyed(&self) -> bool {
        MainWindow::is_destroyed(self)
    }

    fn automation_run_failed(&self, failure: &AutomationRunFailure) {
        self.tell("send", json!(["automation:runFailed", failure]))
    }

    fn stop_script_failed(&self, _: &StopScriptFailedEvent) {
        unreachable!()
    }
}

/// The original's own answers, until the crate that has them is there.
impl AgentFates for FakeApp {
    fn ends_agent(&self, to_lane: Option<&Swimlane>) -> Option<MoveEndsAgent> {
        let lane = to_lane?;
        match &lane.role {
            Some(role) if *role == SwimlaneRole::Todo => Some(MoveEndsAgent::Todo),
            Some(role) if *role == SwimlaneRole::Done => Some(MoveEndsAgent::Done),
            _ => (!lane.auto_spawn).then_some(MoveEndsAgent::Parked),
        }
    }

    fn exit_ending_reason(
        &self,
        ending: Option<MoveEndsAgent>,
        to_lane: Option<&Swimlane>,
        fate: Option<&LiveSessionFate>,
    ) -> Option<String> {
        let name = &to_lane?.name;
        let why = match (ending, fate) {
            (Some(MoveEndsAgent::Todo), _) => {
                format!("moving to {name} ends the agent, so it could not act on the message.")
            }
            (Some(MoveEndsAgent::Done), _) => {
                format!("moving to {name} stops the agent, so it could not act on the message.")
            }
            (Some(MoveEndsAgent::Parked), _) => {
                format!("{name} starts no agent and stops this one, so it could not act on the message.")
            }
            (None, Some(LiveSessionFate::Switch)) => {
                format!("moving to {name} starts a new session, so this one could not act on the message.")
            }
            (None, Some(LiveSessionFate::Handoff { .. })) => format!(
                "moving to {name} hands the task to another agent, so this one could not act on the message."
            ),
            (None, _) => return None,
        };
        Some(format!("Not sent: {why}"))
    }

    fn read(&self, live: LiveMove<'_>) -> Result<LiveSessionFate, Failure> {
        let answer = self.ask(
            "fate",
            json!([
                live.project_id,
                live.task.id,
                live.live_session_id,
                live.to_lane.map(|lane| &lane.id),
                live.to_lane.and_then(|lane| lane.model_override.as_ref()),
                live.project.map(|project| &project.id),
                (live.global_permission_mode)()
            ]),
        )?;
        Ok(match answer["kind"].as_str() {
            Some("switch") => LiveSessionFate::Switch,
            Some("handoff") => LiveSessionFate::Handoff {
                target_agent: answer["targetAgent"].as_str().unwrap().to_owned(),
            },
            Some("restart") => LiveSessionFate::Restart(match answer["reason"].as_str().unwrap() {
                "model" => InjectionRestartReason::Model,
                "effort" => InjectionRestartReason::Effort,
                _ => InjectionRestartReason::PlanMode,
            }),
            Some("yield") => LiveSessionFate::Yield,
            _ => LiveSessionFate::Keep,
        })
    }
}

impl Agents for FakeApp {
    fn get(&self, _: &str) -> Option<Rc<dyn ServiceAgent>> {
        None
    }

    fn names(&self) -> Vec<String> {
        unreachable!()
    }
}

impl EffortReports for FakeApp {
    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        let known: Value = self.quiet("usage", "")?;
        serde_json::from_value(known[session_id].clone()).unwrap()
    }

    fn first_reported_effort(&self, session_id: &str) -> Option<String> {
        self.quiet("first-effort", session_id)
    }
}

impl MoveVariables for FakeApp {
    fn default_base_branch(&self, project_path: Option<&str>) -> String {
        let branch: Option<String> = self.tell("base-branch", json!([project_path]));
        branch.unwrap_or_else(|| "main".to_owned())
    }

    fn of_move(
        &self,
        project: &TaskProject,
        task: &Task,
        attachment_paths: &[String],
        base_branch: &str,
        task_move: Option<&TemplateMove>,
    ) -> Result<TemplateVars, Failure> {
        let task_move = task_move.unwrap();
        let columns = json!({
            "column": task_move.column, "fromColumn": task_move.from_column, "toColumn": task_move.to_column,
            "trigger": task_move.trigger,
        });
        // The original is handed the name.
        let name = Projects::get(self, &project.id)?.map(|project| project.name);
        self.ask(
            "vars",
            json!([
                task.id,
                attachment_paths,
                base_branch,
                project.path,
                name,
                columns
            ]),
        )?;
        let vars = [
            ("title", task.title.clone()),
            ("column", task_move.column.clone()),
            ("attachments", attachment_paths.join(" ")),
        ];
        Ok(vars
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect())
    }

    fn with_attachments_on_host<'a>(
        &'a self,
        project_path: Option<&'a str>,
        attachment_paths: &'a [String],
        mut vars: TemplateVars,
        _: &'a CancellationToken,
    ) -> Work<'a, TemplateVars> {
        let there = self.later("attachments-on-host", json!([project_path, attachment_paths]));
        Box::pin(async move {
            if let Some(there) = there.await?.as_str() {
                vars.insert("attachments".to_owned(), there.to_owned());
            }
            Ok(vars)
        })
    }
}

impl SettingsRestarts for FakeApp {
    fn resend<'a>(
        &'a self,
        project: &'a TaskProject,
        task_id: &'a str,
        resume_prompt: String,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        let asked = json!([project.id, project.path, task_id, resume_prompt]);
        let restarted = self.later("restart", asked);
        Box::pin(async move {
            let restarted = restarted.await.map_err(|error| self.caught(&*error))?;
            Ok(restarted.as_bool().unwrap_or_default())
        })
    }
}

struct Cleanups(Rc<FakeApp>);

impl TaskCleanups for Cleanups {
    fn clean_up<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        _: &'a AbortSignal,
        keep_shell_panes: bool,
    ) -> Work<'a, ()> {
        let asked = json!([project.id, project.path, task.id, keep_shell_panes]);
        let cleaned = later(&self.0, "clean-up", asked);
        Box::pin(async move { cleaned.await.map(drop) })
    }

    fn reap<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        _: &'a AbortSignal,
    ) -> Work<'a, ReapVerdict> {
        let left = self.0.later("reap", json!([project.path, task.id]));
        Box::pin(async move {
            let left: Option<_> = serde_json::from_value(left.await?)?;
            Ok(ReapVerdict {
                tasks_left_running_in_worktree: left.unwrap_or_default(),
            })
        })
    }

    fn delete_worktree<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        reap_left_running: bool,
    ) -> Work<'a, bool> {
        let asked = json!([project.path, task.id, reap_left_running]);
        let deleted = self.0.later("delete-worktree", asked);
        Box::pin(async move { Ok(deleted.await?.as_bool().unwrap_or(true)) })
    }

    fn retry_removal(&self, project_path: Option<&str>, task_id: &str, reap_left_running: bool) {
        let asked = json!([project_path, task_id, reap_left_running]);
        self.0.tell("retry-removal", asked)
    }
}

struct Worktrees(Rc<FakeApp>);

/// Says that the git work is over.
struct GitLocked(Rc<FakeApp>, String);

impl Drop for GitLocked {
    fn drop(&mut self) {
        self.0.bench.log(json!(["git-unlock", self.1]));
    }
}

impl StaleWorktrees for Worktrees {
    fn exists(&self, path: &str) -> bool {
        self.0.quiet("exists", path).unwrap_or_default()
    }

    fn is_creation_in_flight(&self, worktree_path: &str) -> bool {
        self.0.quiet("creating", worktree_path).unwrap_or_default()
    }

    fn is_marked_for_another_task<'a>(
        &'a self,
        worktree_path: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, bool> {
        let marked = self.0.later("marked", json!([worktree_path, task_id]));
        Box::pin(async move { marked.await.unwrap().as_bool().unwrap_or_default() })
    }

    fn lock<'a>(&'a self, _: &'a str, label: String) -> Work<'a, Held> {
        let free = self.0.later("git-lock", json!([label]));
        Box::pin(async move {
            free.await?;
            Ok(Box::new(GitLocked(self.0.clone(), label)) as Held)
        })
    }

    fn remove<'a>(
        &'a self,
        _: &'a str,
        worktree_path: &'a str,
        task_id: &'a str,
        branch: &'a str,
    ) -> Work<'a, ()> {
        let asked = json!([worktree_path, task_id, branch]);
        let removed = self.0.later("remove-worktree", asked);
        Box::pin(async move { removed.await.map(drop) })
    }

    fn prune<'a>(&'a self, _: &'a str) -> Work<'a, ()> {
        let pruned = self.0.later("prune", json!([]));
        Box::pin(async move { pruned.await.map(drop) })
    }

    fn remove_branch_if_nothing_lost<'a>(&'a self, _: &'a str, branch: &'a str) -> Work<'a, bool> {
        let removed = self.0.later("remove-branch", json!([branch]));
        Box::pin(async move { Ok(removed.await?.as_bool().unwrap_or(true)) })
    }

    fn schedule_prune(&self, project_path: &str) {
        self.0.tell("prune-later", json!([project_path]))
    }
}

struct Starts(Rc<FakeApp>);

const fn mode_name(mode: Option<&InitScriptMode>) -> Option<&'static str> {
    match mode {
        Some(InitScriptMode::HoldPrompt(_)) => Some("hold-prompt"),
        Some(InitScriptMode::Background) => Some("background"),
        None => None,
    }
}

fn early_agent(fake: &Rc<FakeApp>, session_id: &str, task_id: &str) -> EarlyAgentHandle {
    let (agent, fake) = (session_id.to_owned(), fake.clone());
    EarlyAgentHandle::new(
        EarlyAgent {
            session_id: session_id.to_owned(),
            task_id: task_id.to_owned(),
            agent_name: "claude".to_owned(),
            agent_session_id: None,
            command: "claude".to_owned(),
            cwd: "/w".to_owned(),
            launch_key: "key".to_owned(),
            launched_at: 0,
        },
        Box::new(move || {
            let discarded = fake.later("discard-early", json!([agent]));
            Box::pin(async move { discarded.await.map(drop).map_err(|error| fake.caught(&*error)) })
        }),
    )
}

impl MoveStarts for Starts {
    fn init_script_mode(&self, launch: EarlyLaunch) -> Result<Option<InitScriptMode>, Failure> {
        let lane = launch.settings_source_lane.map(|lane| lane.id);
        let project = launch.project;
        let asked = json!([project.id, project.path, launch.task_id, launch.to_lane.id, lane]);
        let mode = self.0.ask("init-script", asked)?;
        Ok(mode.as_str().map(|mode| match mode {
            "background" => InitScriptMode::Background,
            _ => InitScriptMode::HoldPrompt(Rc::new(|_| unreachable!())),
        }))
    }

    fn ensure_worktree(
        &self,
        project: &TaskProject,
        task: &SharedTask,
        init_script: Option<InitScriptMode>,
        told: StartTold,
    ) -> Work<'static, EarlyStart> {
        (told.on_progress)("creating-worktree");
        let mode = mode_name(init_script.as_ref());
        let asked = json!([project.id, project.path, task.borrow().id, mode]);
        let (making, fake, task) = (later(&self.0, "worktree", asked), self.0.clone(), task.clone());
        Box::pin(async move {
            let made = making.await?;
            if let Some(waits) = made.get("waits") {
                (told.on_wait_progress)(GitWaitProgress {
                    jobs_ahead: serde_json::from_value(waits["jobsAhead"].clone())?,
                    running_label: serde_json::from_value(waits["runningLabel"].clone())?,
                    running_elapsed_ms: serde_json::from_value(waits["runningElapsedMs"].clone())?,
                });
            }
            if let Some(path) = made["path"].as_str() {
                task.borrow_mut().worktree_path = Some(path.to_owned());
            }
            if made["missing"] == true {
                return Err(ProjectFolderMissingError::new(None).into());
            }
            if let Some(why) = made["foreign"].as_str() {
                return Err(WorktreeNotOursError::new(why).into());
            }
            throw_if_called_off(&told.signal)?;
            let early = made["early"].as_str();
            Ok(early.map(|session| Rc::new(early_agent(&fake, session, &task.borrow().id))))
        })
    }

    fn setup_still_running(
        &self,
        project_path: Option<&str>,
        init_script: Option<&InitScriptMode>,
        new_worktree: Option<&str>,
    ) -> Option<String> {
        let asked = json!([project_path, mode_name(init_script), new_worktree]);
        self.0.tell("setup-runs", asked)
    }

    fn ensure_branch(&self, project: &TaskProject, task: &SharedTask, told: StartTold) -> Work<'static, ()> {
        let asked = json!([project.id, project.path, task.borrow().id]);
        let checked_out = later(&self.0, "checkout", asked);
        Box::pin(async move {
            checked_out.await?;
            throw_if_called_off(&told.signal)
        })
    }

    fn start(&self, start: MoveStart) -> Work<'static, ()> {
        let asked = json!([start.task.id, {
            "project": start.project.id, "path": start.project.path, "from": start.from_swimlane_id,
            "to": start.to_lane.id, "model": start.to_lane.model_override, "taskModel": start.task.model_override,
            "settings": start.settings_source_lane.map(|lane| lane.id), "skips": start.skip_prompt_template,
            "prompt": start.continuation_prompt, "suppresses": start.suppress_auto_command,
            "carries": start.move_carries_message,
            "early": start.early_agent.as_ref().map(|early| &early.agent.session_id),
            "setup": start.setup_still_running, "lifts": start.lifts_idle_pause,
        }]);
        let starting = later(&self.0, "start", asked);
        Box::pin(async move {
            let started = starting.await?;
            if started["adopts"] == true {
                assert!(start.early_agent.unwrap().mark_adopted());
            }
            throw_if_called_off(&start.signal)?;
            started["fails"].as_str().map_or(Ok(()), |why| Err(why.into()))
        })
    }

    fn report_failure(&self, task: &Task, error: &(dyn Error + 'static)) {
        let asked = json!([task.id, task.worktree_path, error.to_string()]);
        self.0.tell("spawn-failure", asked)
    }
}

impl TaskBelongings for FakeApp {
    fn abort_promotion(&self, task_id: &str) {
        self.tell("abort-promotion", json!([task_id]))
    }

    fn forget_design_browser(&self, task_id: &str) {
        self.tell("forget-design-browser", json!([task_id]))
    }

    fn stop_design_serve(&self, task_id: &str, to_swimlane_id: &str) -> Work<'static, ()> {
        let stopped = self.later("stop-design-serve", json!([task_id, to_swimlane_id]));
        Box::pin(async move { stopped.await.map(drop) })
    }

    fn end_design_agent<'a>(&'a self, project_id: &'a str, task_id: &'a str) -> Work<'a, ()> {
        let ended = self.later("end-design-agent", json!([project_id, task_id]));
        Box::pin(async move { ended.await.map(drop) })
    }

    fn close_windows(&self, project_id: &str, task_id: &str) {
        self.tell("close-windows", json!([project_id, task_id]))
    }

    fn end_shell_panes<'a>(&'a self, task_id: &'a str) -> Work<'a, ()> {
        let ended = self.later("end-shell-panes", json!([task_id]));
        Box::pin(async move { ended.await.map(drop) })
    }

    fn close_artifacts_view(&self, project_id: &str, task_id: &str) -> Result<(), Failure> {
        self.ask("close-artifacts", json!([project_id, task_id]))
            .map(drop)
    }

    fn remove_artifacts(&self, project: &TaskProject, task_id: &str) {
        self.tell("remove-artifacts", json!([project.id, project.path, task_id]))
    }

    fn forget_pr_link(&self, project_id: &str, snapshot: &Task) -> Result<(), Failure> {
        self.ask("forget-pr", json!([project_id, snapshot.id])).map(drop)
    }

    fn auto_link_pr(&self, project_id: &str, task_id: &str) {
        self.tell("link-pr", json!([project_id, task_id]))
    }
}

impl MoveAnalytics for FakeApp {
    fn track_event(&self, name: &str, props: UmamiProps) {
        self.tell("track", json!([name, props]))
    }

    fn track_milestone(&self, step: OnboardingMilestone) {
        self.tell("milestone", json!([step.as_str()]))
    }
}

impl MoveWindow for FakeApp {
    fn push(&self, project_id: &str, push: MovePush<'_>) -> Result<(), Failure> {
        if MainWindow::is_destroyed(self) {
            return Ok(());
        }
        let sent = match push {
            MovePush::UpdatedByAgent { task_id, title } => {
                json!(["task:updatedByAgent", task_id, title, project_id])
            }
            MovePush::MovedByMobile => json!(["task:movedByMobile", project_id]),
            MovePush::AutoMoved {
                task_id,
                to_swimlane_id,
                title,
            } => {
                json!(["task:autoMoved", task_id, to_swimlane_id, title, project_id])
            }
            MovePush::MovedByAutomation => json!(["task:movedByAutomation", project_id]),
            MovePush::Reload => json!(["task:sessionResync", project_id]),
        };
        self.ask("send", sent).map(drop)
    }
}

struct App {
    fake: Rc<FakeApp>,
    mover: TaskMover,
    signals: Rc<Signals>,
    terminals: Rc<Terminals>,
    keys: Rc<Keys>,
    tracked: RefCell<Vec<(Tracked, AbortListener)>>,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    let signals = Rc::new(Signals::default());
    let HeldOnes {
        terminals,
        passes,
        to_agents,
        messages,
        ..
    } = held_ones(&fake);
    let keys = Rc::new(Keys {
        fake: fake.clone(),
        outcomes: RefCell::default(),
        escalations: RefCell::default(),
    });
    let (spawner, window) = (bench.clone(), fake.clone());
    let parts = MoveParts {
        repos: fake.repos(),
        app: fake.clone(),
        settings: fake.clone(),
        timers: bench.timers.clone(),
        platform: Platform::Linux,
        background: bench.clone(),
        reports: fake.clone(),
        announcer: TaskWriteAnnouncer {
            window: fake.clone(),
            board_events: fake.clone(),
            app: fake.clone(),
            reports: fake.clone(),
        },
        window: fake.clone(),
        analytics: fake.clone(),
        workflows: fake.clone(),
        moves: MovesInFlight::default(),
        tasks: Rc::new(RowTasks(FakeTasks {
            fake: fake.clone(),
            signals: signals.clone(),
        })),
        sessions: fake.clone(),
        browser: fake.clone(),
        numbers: fake.clone(),
        own_calls: OwnCalls::default(),
        own_turns: OwnTurns {
            main: MainThread {
                timers: bench.timers.clone(),
                spawn: Rc::new(move |work| spawner.spawn(work)),
            },
            sessions: fake.clone(),
            turns: Rc::new(FakeTurns {
                fake: fake.clone(),
                listeners: Rc::default(),
            }),
        },
        progress: SpawnProgress::new(
            bench.timers.clone(),
            Rc::new(move |task_id, label| {
                if !MainWindow::is_destroyed(&*window) {
                    window.tell("send", json!(["task:spawnProgress", task_id, label]))
                }
            }),
        ),
        launches: Rc::new(Launches(fake.clone())),
        starts: Rc::new(Starts(fake.clone())),
        worktrees: Rc::new(Worktrees(fake.clone())),
        cleanups: Rc::new(Cleanups(fake.clone())),
        belongings: fake.clone(),
        fates: fake.clone(),
        agents: fake.clone(),
        efforts: fake.clone(),
        variables: fake.clone(),
        restarts: fake.clone(),
        groups: Rc::new(Groups(fake.clone())),
        turn_ends: passes,
        stopped: StoppedMarks {
            databases: fake.clone(),
            stamps: bench.clone(),
            tasks: fake.clone(),
        },
        notices: fake.clone(),
        failures: Rc::new(AutomationFailureNotices::new(bench.timers.clone())),
        failure_window: Some(fake.clone()),
        sent_runs: Rc::new(SentMessageRuns::new(fake.clone())),
        carried: CarriedExitMessages {
            holder: Rc::new(messages.clone()),
            repos: fake.repos(),
            reports: fake.clone(),
        },
        held: messages,
        rules: Rc::new(TestRules),
        messages: to_agents,
        in_background: keys.clone(),
        keystrokes: keys.clone(),
        verifiers: fake.clone(),
        outcomes: fake.clone(),
        expired: Rc::new(PendingConversationExpired::default()),
    };
    App {
        mover: TaskMover::new(parts),
        signals,
        terminals,
        keys,
        tracked: RefCell::default(),
        fake,
    }
}

fn request(app: &App, values: &Values<'_>) -> MoveRequest {
    let asked: Value = values.get(2);
    let text = |name: &str| asked[name].as_str().map(str::to_owned);
    let has = |name: &str| asked[name] == true;
    let (told, asks) = (app.fake.clone(), app.fake.clone());
    let owner_requested = has("asks").then(|| {
        let (answer, (over, answered)) = (asks.later("owner", json!([])), oneshot::channel());
        // The page is asked, whether or not the move waits for it.
        Background::spawn(
            &*app.fake.bench,
            Box::pin(async move { drop(over.send(answer.await)) }),
        );
        Box::pin(async move { Ok(answered.await?? == json!(true)) }) as _
    });
    let project_path = match asked.get("path") {
        None => Some("/p".to_owned()),
        Some(path) => path.as_str().map(str::to_owned),
    };
    MoveRequest {
        input: TaskMoveInput {
            task_id: values.text(0),
            target_swimlane_id: values.text(1),
            target_position: serde_json::from_value(asked["position"].clone()).unwrap(),
        },
        origin: asked
            .get("origin")
            .map_or(WorkflowMoveOrigin::Renderer, |origin| {
                serde_json::from_value(origin.clone()).unwrap()
            }),
        project_id: (!has("open")).then(|| text("project").unwrap_or_else(|| "p".to_owned())),
        project_path: (!has("open")).then_some(project_path),
        options: MoveOptions {
            continuation_prompt: text("prompt"),
            on_committed: has("tells")
                .then(|| Rc::new(move || told.ask("committed", json!([])).map(drop)) as _),
            reason: text("reason"),
            from_turn_end_group: has("group"),
            mover_is_task_agent: has("agent"),
            mover_session_id: text("mover"),
            expected_from_swimlane_id: text("from"),
            carries_message: has("carries"),
            owner_requested,
            sent_back_in: text("sentBack"),
        },
    }
}

/// Something of a task that a newer one calls off.
fn track(app: &App, name: &str, add: impl FnOnce(&str, &AbortController) -> Tracked) {
    let (controller, token) = (AbortController::new(), app.signals.start(name));
    let listener = controller.signal().on_abort(move || token.cancel());
    let tracked = add(name.split(' ').next().unwrap(), &controller);
    app.tracked.borrow_mut().push((tracked, listener));
}

fn send(app: &App, values: &Values<'_>) -> Answer {
    let page: Value = values.get(0);
    let sender = SenderPage {
        id: serde_json::from_value(page["id"].clone()).unwrap(),
        is_destroyed: page["gone"] == true,
    };
    let mover = app.mover.clone();
    match values.text(1).as_str() {
        "move" => {
            let (input, project_id): (TaskMoveInput, Option<String>) = (values.get(2), values.get(3));
            Answer::later(async move {
                let moved = mover.move_from_page(Some(sender), input, project_id.as_deref());
                moved.await.map(|()| Value::Null)
            })
        }
        "getSpawnProgress" => Answer::Now(Ok(json!(mover.spawn_progress()))),
        "takeConversationExpired" => {
            let project_id: Option<String> = values.get(2);
            let notices = mover.take_conversation_expired(project_id.as_deref());
            Answer::Now(Ok(json!(notices)))
        }
        other => panic!("no message {other}"),
    }
}

fn keys_done(app: &App, values: &Values<'_>) {
    let outcome = match values.text(1).as_str() {
        "confirmed" => ReportOutcome::Confirmed,
        "unconfirmed" => ReportOutcome::Unconfirmed,
        "failed" => ReportOutcome::Failed,
        _ => ReportOutcome::Cancelled,
    };
    let heard = app.keys.outcomes.borrow()[values.get::<usize>(0)].clone();
    // The scheduler only logs what the outcome fails with.
    let _ = heard(InjectionReport {
        task_id: "t".to_owned(),
        session_id: "s".to_owned(),
        commands: Vec::new(),
        outcome,
        unconfirmed_commands: Vec::new(),
        discarded_draft: None,
        interrupted_turn: false,
        escalated: false,
        reason: values.get(2),
        text_reached_agent: outcome != ReportOutcome::Cancelled,
        reached_permission_prompt: false,
    });
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let now = |answer: Value| Answer::Now(Ok(answer));
    match method {
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "execute" => app.fake.execute(&values.text(0), &values.text(1)),
        "rows" => return now(app.fake.rows(&values.text(0), &values.text(1))),
        "move" => {
            let moving = app.mover.move_task(request(app, values));
            return Answer::later(async move { moving.await.map(|()| Value::Null) });
        }
        "send" => return send(app, values),
        "stop-move" => app.mover.moves.abort(&values.text(0)),
        "moving" => return now(json!(app.mover.moves.is_in_flight(&values.text(0)))),
        "in-own-call" => return now(json!(app.mover.own_calls.is_in_own_call(&values.text(0)))),
        "track-group" => track(app, &values.text(0), |task_id, controller| {
            app.mover.turn_ends.track_group(task_id, controller)
        }),
        "track-delivery" => track(app, &values.text(0), |task_id, controller| {
            app.mover.turn_ends.track_delivery(task_id, controller)
        }),
        "called-off" => return now(app.signals.are_called_off()),
        "hold" => {
            let message = held_message(&values.text(0), &values.text(1));
            drop(app.mover.held.hold(&message, None).unwrap());
        }
        "expired-notice" => app.mover.expired.queue(values.get(0)),
        "pastes" => return now(json!(app.terminals.pastes.take())),
        "keys-done" => keys_done(app, values),
        "escalate" => {
            let escalate = app.keys.escalations.borrow()[values.get::<usize>(0)].clone();
            let resent = escalate.unwrap()(values.get(1));
            return Answer::later(async move {
                let resent = resent.await.map_err(|error| error.error().message.clone())?;
                Ok(json!(resent))
            });
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn moves_a_card_and_tells_who_has_to_know() {
    replay("moves-on-the-board", app, call);
}

#[test]
fn asks_workflows_before_a_move() {
    replay("moves-in-workflows", app, call);
}

#[test]
fn starts_a_task_over_in_to_do() {
    replay("moves-to-todo", app, call);
}

#[test]
fn completes_a_task_in_done() {
    replay("moves-to-done", app, call);
}

#[test]
fn stops_the_agent_in_a_column_without_one() {
    replay("moves-that-park", app, call);
}

#[test]
fn restarts_an_agent_that_cannot_go_on_as_it_is() {
    replay("moves-that-restart", app, call);
}

#[test]
fn runs_the_rows_of_both_columns() {
    replay("moves-and-their-rows", app, call);
}

#[test]
fn keeps_the_agent_and_tells_it_the_columns_message() {
    replay("moves-that-keep", app, call);
}

#[test]
fn leaves_a_paused_task_paused_unless_the_owner_moves_it() {
    replay("moves-of-paused-tasks", app, call);
}

#[test]
fn makes_the_worktree_and_starts_the_agent() {
    replay("moves-that-start", app, call);
}

#[test]
fn puts_a_task_back_whose_start_fails() {
    replay("moves-that-fail", app, call);
}

#[test]
fn stops_when_something_newer_has_the_task() {
    replay("moves-overtaken", app, call);
}

#[test]
fn answers_the_page() {
    replay("moves-from-pages", app, call);
}
