//! `turn-end/move-from-row.ts` and `turn-end/deliver-message.ts`: a row moves its task, and its message goes to the
//! agent of the column the task came to.

use std::fmt;
use std::rc::Rc;

use kangentic_database::Stamps;
use kangentic_db_repositories::{AutomationRunRepository, SwimlaneRepository, TaskRepository};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutoCommandMode, Swimlane, Task};
use kangentic_workflows::app::Databases;

use super::{MoveFollowUp, TurnEndWorkflow, WaitedMessage, is_handed_to_recovery, short};
use crate::adapters::adapter::MoveRequest;
use crate::app::Failure;
use crate::held_messages::HeldMessages;
use crate::held_messages::move_message_outcome::{MoveMessageOutcome, move_message_outcome_detail};
use crate::runner::abort::{AbortController, AbortSignal};
use crate::runner::started::{Started, sleep};
use crate::turn_end::move_target::{resolve_move_target, route_of};
use crate::turn_end::turn_app::{
    AgentMessage, AgentSessions, InjectionVerifiers, RowMove, RowMoves, TurnCompletion, TurnWait,
};

const FOLLOW_UP_WAIT_MS: f64 = 60.0 * 60_000.0;
const FOLLOW_UP_WAIT_MINUTES: u32 = 60;
/// How long the column's own start of an agent has before its agent is looked for.
const FOLLOW_UP_SETTLE_MS: f64 = 3_000.0;

/// A move that a row asked for.
#[derive(Debug, Clone)]
pub struct MoveFromRow {
    pub project_id: String,
    pub project_path: Option<String>,
    pub task: Task,
    pub from_column: Swimlane,
    pub request: MoveRequest,
    /// The row ran because a turn ended.
    pub from_turn_end_group: bool,
}

/// A message that follows a task to its new column.
#[derive(Debug, Clone)]
struct FollowingMessage {
    project_id: String,
    task_id: String,
    column_name: String,
    message: String,
    /// The run that says what came of it.
    run_id: Option<String>,
}

/// `deliverMessageToSession`: a message to an agent that is still in its turn.
#[derive(Clone)]
pub struct MessageToSession {
    /// `freshly_spawned` is not looked at.
    pub message: AgentMessage,
    pub signal: AbortSignal,
    pub accept_held: bool,
    pub idle_without_quiet_ms: Option<f64>,
}

/// The parts of the app that a move from a row needs.
#[derive(Clone)]
pub struct MoveParts {
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
    pub held: Rc<HeldMessages>,
    pub moves: Rc<dyn RowMoves>,
    pub verifiers: Rc<dyn InjectionVerifiers>,
    pub workflow: Rc<dyn TurnEndWorkflow>,
}

/// Moves tasks for their rows.
pub struct MovesFromRows {
    pub(crate) parts: MoveParts,
}

fn refusal(reason: String) -> Failure {
    RefusalError::new(reason).into()
}

impl MovesFromRows {
    #[must_use]
    pub fn new(parts: MoveParts) -> Rc<Self> {
        Rc::new(Self { parts })
    }

    fn sessions(&self) -> &dyn AgentSessions {
        &*self.parts.held.parts.messages.parts.sessions
    }

    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Failure> {
        let connection = self.parts.databases.get(project_id)?;
        Ok(TaskRepository::new(&connection, &*self.parts.stamps).get_by_id(task_id)?)
    }

    /// `moveTaskFromRow`: the name of the column the task came to. Nobody waits for its message.
    ///
    /// # Errors
    /// Why it did not move.
    pub async fn move_task(self: &Rc<Self>, asked: MoveFromRow) -> Result<String, Failure> {
        let MoveFromRow {
            project_id,
            project_path,
            task,
            from_column,
            request,
            from_turn_end_group,
        } = asked;
        let is_there = self
            .task(&project_id, &task.id)?
            .is_some_and(|task| task.swimlane_id == from_column.id);
        if !is_there {
            let name = &from_column.name;
            return Err(refusal(format!(
                "The task left {name} before it could be moved."
            )));
        }
        let columns = {
            let connection = self.parts.databases.get(&project_id)?;
            SwimlaneRepository::new(&connection, &*self.parts.stamps).list_all()?
        };
        let target = resolve_move_target(
            &columns,
            &from_column.id,
            request.column.as_deref(),
            route_of(&task),
        )
        .map_err(refusal)?;
        let message = js::trim(request.message.as_deref().unwrap_or_default());
        let row_move = RowMove {
            project_id: project_id.clone(),
            project_path,
            task_id: task.id.clone(),
            to_swimlane_id: target.id.clone(),
            reason: request.reason,
            from_turn_end_group,
            expected_from_swimlane_id: from_column.id,
            carries_message: !message.is_empty(),
        };
        self.parts.moves.move_task(row_move).await?;
        let has_moved = self
            .task(&project_id, &task.id)?
            .is_some_and(|task| task.swimlane_id == target.id);
        if !has_moved {
            return Err(refusal(format!(
                "The move to {} did not complete.",
                target.name
            )));
        }
        if !message.is_empty() {
            self.follow(FollowingMessage {
                project_id,
                task_id: task.id,
                column_name: target.name.clone(),
                message: message.to_owned(),
                run_id: Some(request.run_id),
            });
        }
        Ok(target.name.clone())
    }

    /// `deliverMessageAfterMove`, for a move that no row made. Nobody waits for it.
    pub fn deliver_after_move(
        self: &Rc<Self>,
        project_id: &str,
        task_id: &str,
        column_name: &str,
        message: &str,
        run_id: Option<&str>,
    ) {
        self.follow(FollowingMessage {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            column_name: column_name.to_owned(),
            message: message.to_owned(),
            run_id: run_id.map(str::to_owned),
        });
    }

    fn follow(self: &Rc<Self>, following: FollowingMessage) {
        let moves = self.clone();
        let background = &self.parts.held.parts.messages.parts.background;
        drop(Started::new(&**background, async move {
            moves.deliver_following(Rc::new(following)).await;
        }));
    }

    /// `deliverMessageToSession`
    ///
    /// # Errors
    /// Why it was not delivered.
    pub async fn deliver_to_session(&self, message: MessageToSession) -> Result<(), Failure> {
        let waited = WaitedMessage {
            message: message.message,
            signal: message.signal,
            always_waits_for_turn: true,
            abort_reason: "The message was not delivered before the automation was stopped.",
            accept_held: message.accept_held,
            idle_without_quiet_ms: message.idle_without_quiet_ms,
        };
        self.parts
            .held
            .parts
            .messages
            .deliver_and_wait(waited)
            .await
    }

    /// Writes on the run what became of the message.
    fn report(&self, following: &FollowingMessage, outcome: &MoveMessageOutcome) {
        let FollowingMessage {
            project_id,
            task_id,
            column_name,
            ..
        } = following;
        let Some(run_id) = &following.run_id else {
            return;
        };
        let write = || -> Result<(), Failure> {
            let connection = self.parts.databases.get(project_id)?;
            let detail = move_message_outcome_detail(column_name, outcome);
            Ok(
                AutomationRunRepository::new(&connection, &*self.parts.stamps)
                    .update_detail(run_id, &detail)?,
            )
        };
        if let Err(error) = write() {
            tracing::error!(
                "[move-message] Could not record what became of the message for {column_name} (task {}): {error}",
                short(task_id)
            );
        }
    }

    fn hold(&self, following: &FollowingMessage, why: &str) {
        let FollowingMessage {
            project_id,
            task_id,
            column_name,
            message,
            ..
        } = following;
        let held = &self.parts.held;
        let outcome = held.hold_move_message(project_id, task_id, message);
        self.report(following, &outcome);
        let label = short(task_id);
        match outcome {
            MoveMessageOutcome::NotHeld { reason } => tracing::warn!(
                "[move-message] {why}, and the moved task's message for {column_name} is not held (task {label}): {reason}"
            ),
            _ => tracing::info!(
                "[move-message] {why}; the moved task's message for {column_name} is held for the task's agent (task {label})."
            ),
        }
    }

    /// Whether the message was stopped. Recovery says itself what comes of one that it took.
    fn has_ended(&self, following: &FollowingMessage, signal: &AbortSignal) -> bool {
        if !signal.is_aborted() {
            return false;
        }
        let (column_name, label) = (&following.column_name, short(&following.task_id));
        if is_handed_to_recovery(signal) {
            tracing::info!(
                "[move-message] Workflow recovery took the moved task's message for {column_name} to send in place of its nudge (task {label})."
            );
        } else {
            tracing::info!(
                "[move-message] The moved task's message for {column_name} was not delivered: the task moved on first (task {label})."
            );
            self.report(following, &MoveMessageOutcome::Superseded);
        }
        true
    }

    async fn deliver_following(self: &Rc<Self>, following: Rc<FollowingMessage>) {
        let controller = AbortController::new();
        let messages = &self.parts.held.parts.messages.parts;
        let (moves, told) = (self.clone(), following.clone());
        let follow_up = MoveFollowUp {
            message: following.message.clone(),
            report: Rc::new(move |outcome| moves.report(&told, outcome)),
        };
        let _tracked = messages
            .passes
            .track_follow_up(&following.task_id, &controller, follow_up);
        let mut session_id = None;
        let Err(error) = self
            .try_deliver(&following, &controller, &mut session_id)
            .await
        else {
            return;
        };
        if self.has_ended(&following, controller.signal()) {
            return;
        }
        let (column_name, task_id) = (&following.column_name, &following.task_id);
        tracing::error!(
            "[move-message] The message for {column_name} was not delivered (task {}): {error}",
            short(task_id)
        );
        if let Some(session_id) = session_id {
            let live = self.sessions().find_live_by_task(task_id);
            if live.is_none_or(|session| session.id != session_id) {
                let why = format!("The agent in {column_name} ended before the message reached it");
                return self.hold(&following, &why);
            }
        }
        let detail = messages.paste_errors.user_facing_detail(&*error);
        let outcome = match detail {
            Some(detail) => MoveMessageOutcome::PasteFailed { detail },
            None => MoveMessageOutcome::Failed {
                reason: error.to_string(),
            },
        };
        self.report(&following, &outcome);
    }

    async fn try_deliver(
        &self,
        following: &FollowingMessage,
        controller: &AbortController,
        used_session: &mut Option<String>,
    ) -> Result<(), Failure> {
        let FollowingMessage {
            project_id,
            task_id,
            column_name,
            message,
            ..
        } = following;
        let (signal, label) = (controller.signal(), short(task_id));
        let parts = &self.parts.held.parts.messages.parts;
        sleep(&parts.timers, FOLLOW_UP_SETTLE_MS).await;
        if self.has_ended(following, signal) {
            return Ok(());
        }
        let Some(task) = self.task(project_id, task_id)? else {
            tracing::info!(
                "[move-message] The moved task is gone, so its message for {column_name} is not delivered (task {label})."
            );
            let reason = "the task is gone.".to_owned();
            self.report(following, &MoveMessageOutcome::Failed { reason });
            return Ok(());
        };
        let live = self.sessions().find_live_by_task(task_id);
        let live = live.filter(|session| self.sessions().is_writable(&session.id));
        *used_session = live.map(|session| session.id);
        let Some(session_id) = used_session.clone() else {
            self.hold(following, &format!("No agent is running in {column_name}"));
            return Ok(());
        };

        let accept_held = self.parts.workflow.step_applies(&task, project_id);
        let idle_without_quiet_ms = Some(parts.turns.paint_give_up_ms());
        let wait = TurnWait {
            signal: signal.clone(),
            timeout_ms: Some(FOLLOW_UP_WAIT_MS),
            quiet_ms: None,
            accept_held,
            idle_without_quiet_ms,
        };
        let settled = parts.turns.completion(&session_id, wait).await;
        if self.has_ended(following, signal) {
            return Ok(());
        }
        let missed = match settled {
            TurnCompletion::Exited => Some(format!(
                "The agent in {column_name} exited before its turn ended"
            )),
            TurnCompletion::Timeout => Some(format!(
                "The agent in {column_name} did not end its turn within {FOLLOW_UP_WAIT_MINUTES} minutes"
            )),
            TurnCompletion::Completed | TurnCompletion::Aborted => None,
        };
        if let Some(why) = missed {
            self.hold(following, &why);
            return Ok(());
        }
        // It opens the database, as the original does, before the message counts as on its way.
        drop(self.parts.databases.get(project_id)?);
        parts.passes.mark_follow_up_sending(task_id, controller);
        let delivery = parts.passes.track_delivery(task_id, controller);
        let agent = task.agent.as_deref();
        self.deliver_to_session(MessageToSession {
            message: AgentMessage {
                task_id: task_id.clone(),
                session_id,
                message: message.clone(),
                mode: AutoCommandMode::Immediate,
                verifier: self.parts.verifiers.for_agent(project_id, agent, task_id),
                freshly_spawned: false,
            },
            signal: signal.clone(),
            accept_held,
            idle_without_quiet_ms,
        })
        .await?;
        drop(delivery);
        tracing::info!(
            "[move-message] Delivered the moved task's message to the agent in {column_name} (task {label})."
        );
        self.report(following, &MoveMessageOutcome::Delivered);
        Ok(())
    }
}

impl fmt::Debug for MovesFromRows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MovesFromRows")
            .finish_non_exhaustive()
    }
}
