//! What one pass of `turn-end/turn-end-runner.ts` does: the column's rows, then the step of the workflow, or whether
//! the task stopped.

mod held;
mod rows;

use std::collections::HashSet;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, ready};
use jiff::tz::TimeZone;
use kangentic_activity_tracking::local_time::{iso_text, parse_date};
use kangentic_db_repositories::{
    AutomationRepository, AutomationRunRepository, CarriedOwnerTurn, RepositoryError,
    SessionRepository, StartRunInput, SwimlaneRepository, TaskMoveRepository, TaskRepository,
    TaskVisit,
};
use kangentic_i18n::Locale;
use kangentic_pty_lifecycle::turn_settled::is_turn_settled;
use kangentic_shared_content::automations::final_line_match::{UserMessageRead, final_match_line};
use kangentic_shared_content::automations::manifest::{
    AutomationColumnFacts, can_column_run, can_task_run_automations,
};
use kangentic_shared_types::{
    AutomationTrigger, ColumnAutomation, SessionResumer, Swimlane, Task, TaskMoveRecordOrigin,
};
use kangentic_workflows::turn::turn_app::EndedTaskTurn;
use kangentic_workflows::{
    RecoveryTarget, StepOutcome, StepPlace, WorkflowStepResult, needs_owner_question,
    no_changes_reason,
};
use tokio::sync::OnceCell;

use held::Released;
use rows::{RowsInput, RowsOutcome};

use super::runner::{PassKind, PassRequest, TurnEndRunner};
use super::runner_app::{EngineCheck, EngineSubject};
use super::workflow::TurnStep;
use super::{
    AGENT_REPLY_TIMEOUT_MS, ColumnStopJudgment, NEEDS_A_PERSON_CHECK_ID, NEEDS_A_PERSON_CONDITION,
    RecapKind, StoppedTurn, TurnOfSession, short,
};
use crate::app::Failure;
use crate::conditions::condition_check::ConditionCheckOutcome;
use crate::conditions::condition_prompt::ConditionPromptRow;
use crate::runner::abort::{AbortController, AbortSignal};
use crate::runner::row_guards::{
    filled, frequency_limit_reason, has_final_line, held_for_owner, row_matches_task_filter,
};
use crate::turn_end::turn_app::{TurnCompletion, TurnWait};

/// `CARRIED_IN_TURN_REASON`
pub const CARRIED_IN_TURN_REASON: &str =
    "The agent's turn began before the task entered this column.";
/// `AGENT_NOT_IDLE_REASON`
pub const AGENT_NOT_IDLE_REASON: &str = "The agent was not idle when this was due to run.";
/// `NEEDS_OWNER_HOLD_REASON`
pub const NEEDS_OWNER_HOLD_REASON: &str =
    "The agent's last message ends on Needs owner, so this waits for its owner.";

/// A task whose turn ended, in the column it is in.
#[derive(Clone)]
struct Subject {
    task: Rc<Task>,
    column: Rc<Swimlane>,
}

/// What the wait for the end of the turn's output came to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Settled {
    Go,
    Stop,
    Newer,
    Busy,
}

/// What was said in a turn. Each side is read once, when it is first asked for.
struct TurnReads {
    runner: Rc<TurnEndRunner>,
    turn: TurnOfSession,
    carried: Option<CarriedOwnerTurn>,
    visit_started_at: Option<String>,
    reply: OnceCell<Option<String>>,
    user_messages: OnceCell<UserMessageRead>,
}

impl TurnReads {
    async fn reply(&self) -> Option<String> {
        let read = || self.runner.read_reply(&self.turn);
        self.reply.get_or_init(read).await.clone()
    }

    async fn user_messages(&self) -> UserMessageRead {
        let read = || {
            let carried = &self.runner.parts.carried;
            carried.user_messages(
                &self.turn,
                self.carried.as_ref(),
                self.visit_started_at.as_deref(),
            )
        };
        self.user_messages.get_or_init(read).await.clone()
    }
}

/// The turn that a column stop is judged by.
struct StopTurn {
    runner: Rc<TurnEndRunner>,
    turn: EndedTaskTurn,
    subject: Subject,
    reads: Rc<TurnReads>,
    signal: AbortSignal,
}

impl StoppedTurn for StopTurn {
    fn reply(&self) -> LocalBoxFuture<'_, Result<Option<String>, Failure>> {
        Box::pin(async { Ok(self.reads.reply().await) })
    }

    fn user_messages(&self) -> LocalBoxFuture<'_, Result<UserMessageRead, Failure>> {
        Box::pin(async { Ok(self.reads.user_messages().await) })
    }

    /// `checkColumnStop`
    fn check(
        &self,
        condition_rows: Vec<ColumnAutomation>,
        ask_needs_a_person: bool,
    ) -> LocalBoxFuture<'_, Result<ConditionCheckOutcome, Failure>> {
        Box::pin(async move {
            let subject = self.runner.engine_subject(&self.turn, &self.subject)?;
            let extra = ask_needs_a_person.then(|| ConditionPromptRow {
                automation_id: NEEDS_A_PERSON_CHECK_ID.to_owned(),
                name: "Needs a person".to_owned(),
                condition: NEEDS_A_PERSON_CONDITION.to_owned(),
            });
            let check = EngineCheck {
                subject,
                rows: condition_rows,
                extra: extra.into_iter().collect(),
                agent_reply: self.reads.reply().await,
                signal: self.signal.clone(),
            };
            self.runner.parts.engine.check(check).await
        })
    }

    /// `isTurnStillCurrent`
    fn is_still_current(&self) -> Result<bool, Failure> {
        let sessions = &self.runner.parts.sessions;
        let (session_id, column_id) = (&self.turn.session_id, &self.subject.column.id);
        let current = self.runner.resolve_subject(&self.turn)?;
        Ok(
            current.is_some_and(|current| current.column.id == *column_id)
                && sessions.is_latest_turn(session_id, self.turn.work_serial)
                && is_turn_settled(&**sessions, session_id, false)
                && !self.signal.is_aborted(),
        )
    }
}

fn date_ms(text: &str) -> f64 {
    parse_date(text, &TimeZone::system())
}

impl TurnEndRunner {
    fn with_runs<T>(
        &self,
        project_id: &str,
        work: impl FnOnce(&AutomationRunRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Result<T, Failure> {
        let parts = &self.parts.moves.parts;
        let connection = parts.databases.get(project_id)?;
        Ok(work(&AutomationRunRepository::new(
            &connection,
            &*parts.stamps,
        ))?)
    }

    fn rows_of(&self, project_id: &str, column_id: &str) -> Result<Vec<ColumnAutomation>, Failure> {
        let parts = &self.parts.moves.parts;
        let connection = parts.databases.get(project_id)?;
        let automations =
            AutomationRepository::new(&connection, &*parts.stamps, &*self.parts.failure_log);
        Ok(automations.get_for_trigger(column_id, AutomationTrigger::TurnEnd)?)
    }

    fn visit_of(&self, project_id: &str, subject: &Subject) -> Result<Option<TaskVisit>, Failure> {
        let connection = self.parts.moves.parts.databases.get(project_id)?;
        Ok(TaskMoveRepository::new(&connection)
            .current_visit(&subject.task.id, &subject.column.id)?)
    }

    fn task(&self, turn: &EndedTaskTurn) -> Result<Option<Task>, Failure> {
        let parts = &self.parts.moves.parts;
        let connection = parts.databases.get(&turn.project_id)?;
        Ok(TaskRepository::new(&connection, &*parts.stamps).get_by_id(&turn.task_id)?)
    }

    fn engine_subject(
        &self,
        turn: &EndedTaskTurn,
        subject: &Subject,
    ) -> Result<EngineSubject, Failure> {
        Ok(EngineSubject {
            project_id: turn.project_id.clone(),
            project_path: self.parts.host.project_path(&turn.project_id)?,
            task: subject.task.clone(),
            column: subject.column.clone(),
        })
    }

    /// `readAgentReply`
    async fn read_reply(&self, turn: &TurnOfSession) -> Option<String> {
        let reader = &self.parts.carried.reader;
        let reply = reader.final_reply(turn, AGENT_REPLY_TIMEOUT_MS).await;
        Some(reply.ok()??.text)
    }

    /// `recordSkipOncePerVisit`
    fn record_skips(
        &self,
        turn: &EndedTaskTurn,
        rows: &[ColumnAutomation],
        visit_started_at: Option<&str>,
        reason: &str,
    ) -> Result<(), Failure> {
        for row in rows {
            let id = self.parts.moves.parts.stamps.clone();
            self.with_runs(&turn.project_id, |runs| {
                if runs.has_skip_since(&row.id, &turn.task_id, visit_started_at, reason)? {
                    return Ok(());
                }
                let run = StartRunInput {
                    id: &id.new_id(),
                    automation: row.into(),
                    task_id: &turn.task_id,
                    condition: None,
                    final_line: None,
                    background_call_id: None,
                };
                runs.record_skipped(&run, reason)
            })?;
        }
        Ok(())
    }

    /// `resolveSubject`: the task, while the turn is still its own.
    fn resolve_subject(&self, turn: &EndedTaskTurn) -> Result<Option<Subject>, Failure> {
        let parts = &self.parts.moves.parts;
        let Ok(connection) = parts.databases.get(&turn.project_id) else {
            return Ok(None);
        };
        let task = TaskRepository::new(&connection, &*parts.stamps).get_by_id(&turn.task_id)?;
        let is_its_own = |task: &Task| {
            filled(task.archived_at.as_deref()).is_none()
                && task.session_id.as_ref() == Some(&turn.session_id)
                && !self.parts.sessions.is_in_own_call(&turn.session_id)
                && filled(turn.isolated_swimlane_id.as_deref())
                    .is_none_or(|column| column == task.swimlane_id)
        };
        let Some(task) = task.filter(is_its_own) else {
            return Ok(None);
        };
        let column =
            SwimlaneRepository::new(&connection, &*parts.stamps).get_by_id(&task.swimlane_id)?;
        Ok(column.map(|column| Subject {
            task: Rc::new(task),
            column: Rc::new(column),
        }))
    }

    /// Whether the column can run the row at the end of a turn. The agent it has is not looked at.
    fn can_run(&self, row: &ColumnAutomation, column: &Swimlane) -> bool {
        let facts = AutomationColumnFacts {
            auto_spawn: column.auto_spawn,
            role: column.role.as_ref().and_then(|role| role.known()),
            reports_turn_end: None,
            reports_user_messages: None,
        };
        let is_known = self.parts.registry.of(&row.r#type).is_some();
        is_known
            && row.r#type.known().is_some_and(|kind| {
                can_column_run(kind, &facts, AutomationTrigger::TurnEnd, None).is_ok()
            })
    }

    /// `turnSettled`
    fn settled(
        &self,
        turn: &EndedTaskTurn,
        completion: TurnCompletion,
        place: &str,
        accept_held: bool,
    ) -> Settled {
        let sessions = &self.parts.sessions;
        let session_id = &turn.session_id;
        if matches!(completion, TurnCompletion::Aborted | TurnCompletion::Exited) {
            return Settled::Stop;
        }
        if !sessions.is_latest_turn(session_id, turn.work_serial) {
            return Settled::Newer;
        }
        if completion == TurnCompletion::Completed {
            return Settled::Go;
        }
        let activity = sessions.activity(session_id);
        let is_over = is_turn_settled(&**sessions, session_id, accept_held);
        tracing::warn!(
            "[turn-end] Gave up waiting for task {}'s turn to settle {place} (session {}, activity {}), so {}",
            short(&turn.task_id),
            short(session_id),
            activity.map_or("unknown", kangentic_shared_types::StringEnum::as_str),
            if is_over {
                "the pass goes on without a quiet terminal."
            } else {
                "nothing ran."
            }
        );
        if is_over { Settled::Go } else { Settled::Busy }
    }

    async fn wait_until_settled(
        &self,
        turn: &EndedTaskTurn,
        controller: &AbortController,
        place: &str,
        accept_held: bool,
    ) -> Settled {
        let turns = &self.parts.moves.parts.held.parts.messages.parts.turns;
        let wait = TurnWait {
            signal: controller.signal().clone(),
            accept_held,
            ..TurnWait::default()
        };
        let completion = turns.completion(&turn.session_id, wait).await;
        self.settled(turn, completion, place, accept_held)
    }

    /// `countsAsThisColumnsTurn`: whether the turn began before the visit, and is the column's all the same.
    fn counts_as_this_columns_turn(
        &self,
        turn: &EndedTaskTurn,
        subject: &Subject,
        visit: &TaskVisit,
    ) -> Result<bool, Failure> {
        match visit.origin.known() {
            Some(TaskMoveRecordOrigin::AutoMove) => return Ok(true),
            Some(
                TaskMoveRecordOrigin::Renderer
                | TaskMoveRecordOrigin::Mobile
                | TaskMoveRecordOrigin::Agent,
            ) => {}
            _ => return Ok(false),
        }
        let Some(from) = &visit.from_swimlane_id else {
            return Ok(false);
        };
        let host = &self.parts.host;
        let path = host.project_path(&turn.project_id)?;
        let target =
            host.plan_exit_target(&turn.project_id, path.as_deref(), &subject.task, from)?;
        if target.as_ref() != Some(&subject.column.id) {
            return Ok(false);
        }
        let sessions = &self.parts.sessions;
        Ok(sessions.had_left_plan_mode_by(&turn.session_id, date_ms(&visit.at)))
    }

    /// The rows that may run at this turn end. It writes down why others may not.
    fn pending_rows(
        &self,
        request: &PassRequest,
        subject: &Subject,
        rows: &[ColumnAutomation],
        visit_started_at: Option<&str>,
        is_drain: bool,
    ) -> Result<Vec<ColumnAutomation>, Failure> {
        let turn = &request.turn;
        let is_held = request.kind == PassKind::Held;
        let runnability = can_task_run_automations(subject.task.automations_disabled);
        let mut pending = Vec::new();
        for row in rows {
            // A held turn runs only the rows with a Text match, and its real end runs the others.
            let is_for_other_pass = if has_final_line(row) {
                is_drain
            } else {
                is_held
            };
            if is_for_other_pass || !self.can_run(row, &subject.column) {
                continue;
            }
            let has_run = self.with_runs(&turn.project_id, |runs| {
                runs.has_run_since(&row.id, &turn.task_id, visit_started_at)
            })?;
            if has_run {
                continue;
            }
            let refused = match &runnability {
                Err(reason) => Some(reason.in_language(Locale::En)),
                Ok(()) => self.with_runs(&turn.project_id, |runs| {
                    frequency_limit_reason(row, runs, &turn.task_id)
                })?,
            };
            match refused {
                Some(reason) => {
                    self.record_skips(turn, std::slice::from_ref(row), visit_started_at, &reason)?;
                }
                None => pending.push(row.clone()),
            }
        }
        Ok(pending)
    }

    /// `runPass`
    pub(super) async fn run_pass(self: &Rc<Self>, request: &PassRequest) -> Result<(), Failure> {
        let turn = &request.turn;
        let is_held = request.kind == PassKind::Held;
        let is_drain =
            request.kind == PassKind::Ended { was_held: true } && self.take_held_pass_served(turn);
        let recaps = self.recaps();
        let recap = recaps
            .is_recap_turn(&turn.session_id, turn.turn_started_at)
            .then(|| recaps.kind(&turn.session_id));
        if is_held && recap.is_some() {
            return Ok(());
        }
        if recap.is_some() {
            recaps.forget(&turn.session_id, true);
        }
        let Some(subject) = self.resolve_subject(turn)? else {
            return Ok(());
        };
        let (task, column) = (&subject.task, &subject.column);
        let was_left_elsewhere = request
            .reclaimed_for_column
            .as_ref()
            .is_some_and(|column_id| *column_id != column.id);
        if was_left_elsewhere {
            return Ok(());
        }
        let mut rows = self.rows_of(&turn.project_id, &column.id)?;
        rows.retain(|row| row_matches_task_filter(row, task));
        let is_step = self.workflow().step_applies(task, &turn.project_id);
        if !is_step && (rows.is_empty() || is_held) {
            return Ok(());
        }
        let held_move = if is_step {
            self.workflow().held_move(&task.id)
        } else {
            None
        };
        if let Some(held_move) = held_move {
            if held_move.session_id != turn.session_id {
                self.workflow().clear_held_move(&task.id);
            } else if held_move.column_id == column.id
                && self.settle_held_move(request, &subject, held_move).await? == Released::Handled
            {
                return Ok(());
            }
        }
        if let Some(kind) = recap {
            let why = if kind == Some(RecapKind::Return) {
                "it answered the recap of the column session that ran while its conversation was away; the column's message follows."
            } else {
                "it answered an expired conversation's recap, which asks the agent to wait for the user."
            };
            let label = short(&task.id);
            tracing::info!(
                "[turn-end] Skipped the recap turn for task {label} in {}: {why}",
                column.name
            );
            return Ok(());
        }

        let visit = self.visit_of(&turn.project_id, &subject)?;
        let visit_started_at = visit.as_ref().map(|visit| visit.at.as_str());
        let pending = self.pending_rows(request, &subject, &rows, visit_started_at, is_drain)?;
        if let (Some(visit), Some(started_at)) = (&visit, turn.turn_started_at)
            && started_at < date_ms(&visit.at)
            && !self.counts_as_this_columns_turn(turn, &subject, visit)?
        {
            self.record_skips(turn, &pending, visit_started_at, CARRIED_IN_TURN_REASON)?;
            tracing::info!(
                "[turn-end] Skipped a carried-in turn for task {} in {}: the turn began {}, before the {} move at {}.",
                short(&task.id),
                column.name,
                iso_text(started_at)?,
                visit.origin,
                visit.at
            );
            return Ok(());
        }

        let runs_step = is_step && !is_drain;
        if is_drain
            && is_step
            && let Some(target) = recovery_target(turn, &subject)
        {
            self.workflow().note_held_turn_drained(&target);
        }
        let judges_stop = !is_step
            && !task.automations_disabled
            && !self.workflow().is_paused(task, &turn.project_id);
        if pending.is_empty() && !runs_step && !judges_stop {
            return Ok(());
        }
        let controller = AbortController::new();
        let group = self.passes().track_group(&task.id, &controller);
        let group_input = GroupInput {
            request,
            subject: &subject,
            rows,
            pending,
            visit_started_at,
            controller: &controller,
            runs_step,
            judges_stop,
            is_step,
        };
        let result = self.run_group(group_input).await;
        drop(group);
        self.parts.host.clear_progress(&task.id);
        self.parts.stopped.refresh(&turn.project_id, &task.id);
        result
    }

    /// `holdForOwner`: the rows without those that would only say go on to an agent that asks for its owner.
    async fn hold_for_owner(
        &self,
        turn: &EndedTaskTurn,
        column: &Swimlane,
        pending: Vec<ColumnAutomation>,
        visit_started_at: Option<&str>,
        reads: &TurnReads,
    ) -> Result<Vec<ColumnAutomation>, Failure> {
        if !pending.iter().any(held_for_owner)
            || needs_owner_question(reads.reply().await.as_deref()).is_none()
        {
            return Ok(pending);
        }
        let (held, others): (Vec<_>, Vec<_>) = pending.into_iter().partition(held_for_owner);
        self.record_skips(turn, &held, visit_started_at, NEEDS_OWNER_HOLD_REASON)?;
        tracing::info!(
            "[turn-end] Held {} message row(s) for task {} in {}: the agent's reply ends on Needs owner.",
            held.len(),
            short(&turn.task_id),
            column.name
        );
        Ok(others)
    }

    /// The part of `runPass` that a move of the task stops.
    async fn run_group(self: &Rc<Self>, input: GroupInput<'_>) -> Result<(), Failure> {
        let GroupInput {
            request,
            subject,
            rows,
            pending,
            visit_started_at,
            controller,
            runs_step,
            judges_stop,
            is_step,
        } = input;
        let turn = &request.turn;
        let (task, column) = (&subject.task, &subject.column);
        let is_held = request.kind == PassKind::Held;
        let place = format!("in {}", column.name);
        match self
            .wait_until_settled(turn, controller, &place, is_held)
            .await
        {
            Settled::Go => {}
            Settled::Stop => return Ok(()),
            Settled::Busy => {
                return self.record_skips(turn, &pending, visit_started_at, AGENT_NOT_IDLE_REASON);
            }
            Settled::Newer => {
                self.abandon_for_newer_work(request, &column.id);
                return Ok(());
            }
        }
        let carried = {
            let parts = &self.parts.moves.parts;
            let connection = parts.databases.get(&turn.project_id)?;
            let sessions = SessionRepository::new(&connection, &*parts.stamps);
            self.parts.carried.take(&sessions, &turn.session_id)
        };
        let reads = Rc::new(TurnReads {
            runner: self.clone(),
            turn: turn.into(),
            carried,
            visit_started_at: visit_started_at.map(str::to_owned),
            reply: OnceCell::new(),
            user_messages: OnceCell::new(),
        });
        let ends_task_unchanged =
            runs_step && no_changes_reason(reads.reply().await.as_deref()).is_some();
        let rows_to_run = if judges_stop {
            self.hold_for_owner(turn, column, pending, visit_started_at, &reads)
                .await?
        } else {
            pending
        };
        let outcome = if rows_to_run.is_empty() || ends_task_unchanged {
            RowsOutcome::default()
        } else {
            let input = RowsInput {
                subject,
                pending: rows_to_run,
                visit_started_at,
                controller,
                reads: &reads,
                accept_held: is_held,
                holds_moves: is_step,
                release_held_moves: HashSet::new(),
            };
            self.run_rows(turn, input).await?
        };
        let repeats_working = is_held && runs_step && {
            let reply = reads.reply().await;
            let last_line = final_match_line(reply.as_deref());
            self.workflow()
                .repeats_working_verdict(&task.id, &column.id, last_line)
        };
        if repeats_working {
            tracing::info!(
                "[turn-end] Task {}'s held turn repeats its working verdict in {}; not judged again.",
                short(&task.id),
                column.name
            );
        }
        let mut has_judged_held_turn = is_held;
        if outcome.is_newer_turn {
            self.abandon_for_newer_work(request, &column.id);
        } else if runs_step
            && !repeats_working
            && !outcome.has_messaged_agent
            && !outcome.has_held_move
        {
            has_judged_held_turn = false;
            if !controller.signal().is_aborted() {
                let step = TurnStep {
                    turn: turn.clone(),
                    column_id: column.id.clone(),
                    signal: controller.signal().clone(),
                    agent_reply: {
                        let reads = reads.clone();
                        Box::pin(async move { reads.reply().await })
                    },
                    accept_held: is_held,
                    released_move: None,
                    row_condition_answers: Some(outcome.condition_answers),
                };
                match self.workflow().run_step(step).await? {
                    StepOutcome::NewerTurn => self.abandon_for_newer_work(request, &column.id),
                    StepOutcome::Dropped => {}
                    StepOutcome::Judged(result) => {
                        has_judged_held_turn = is_held;
                        self.hand_on_verdict(turn, subject, &result, None);
                    }
                }
            }
        } else if judges_stop && !outcome.has_messaged_agent && !controller.signal().is_aborted() {
            self.judge_stop(turn, subject, &rows, visit_started_at, &reads, controller)
                .await?;
        }
        if has_judged_held_turn {
            let mut served = self.held_passes_served.borrow_mut();
            served.insert(turn.session_id.clone(), turn.work_serial);
        }
        Ok(())
    }

    async fn judge_stop(
        self: &Rc<Self>,
        turn: &EndedTaskTurn,
        subject: &Subject,
        rows: &[ColumnAutomation],
        visit_started_at: Option<&str>,
        reads: &Rc<TurnReads>,
        controller: &AbortController,
    ) -> Result<(), Failure> {
        let runnable: Vec<ColumnAutomation> = rows
            .iter()
            .filter(|row| self.can_run(row, &subject.column))
            .cloned()
            .collect();
        let parts = &self.parts.moves.parts;
        let judgment = ColumnStopJudgment {
            databases: &*parts.databases,
            stamps: &*parts.stamps,
            project_id: &turn.project_id,
            task_id: &subject.task.id,
            swimlane_id: &subject.column.id,
            rows: &runnable,
            visit_started_at,
            turn: Rc::new(StopTurn {
                runner: self.clone(),
                turn: turn.clone(),
                subject: subject.clone(),
                reads: reads.clone(),
                signal: controller.signal().clone(),
            }),
        };
        judgment.judge().await
    }

    /// `runCatchUp`: judges the last turn of a session that is back, for a task in a workflow.
    pub(super) async fn run_catch_up(
        self: &Rc<Self>,
        turn: &EndedTaskTurn,
        resumed_by: SessionResumer,
    ) -> Result<(), Failure> {
        if self
            .parts
            .moves
            .parts
            .databases
            .get(&turn.project_id)
            .is_err()
        {
            return Ok(());
        }
        let is_step = self.task(turn)?.is_some_and(|task| {
            filled(task.archived_at.as_deref()).is_none()
                && self.workflow().step_applies(&task, &turn.project_id)
        });
        if !is_step {
            return Ok(());
        }
        let controller = AbortController::new();
        let _group = self.passes().track_group(&turn.task_id, &controller);
        let settled = self.wait_until_settled(turn, &controller, "after its resume", false);
        if settled.await != Settled::Go {
            return Ok(());
        }
        let Some(subject) = self.resolve_subject(turn)? else {
            return Ok(());
        };
        let (task, column) = (&subject.task, &subject.column);
        let reader = &self.parts.carried.reader;
        let reply = reader
            .final_reply(&turn.into(), AGENT_REPLY_TIMEOUT_MS)
            .await;
        let Ok(Some(reply)) = reply else {
            return Ok(());
        };
        if controller.signal().is_aborted() {
            return Ok(());
        }
        let said_at = reply.ts.get();
        let visit_started_at = {
            let connection = self.parts.moves.parts.databases.get(&turn.project_id)?;
            TaskMoveRepository::new(&connection).visit_started_at(&task.id, &column.id)?
        };
        if filled(visit_started_at.as_deref()).is_some_and(|visit| said_at < date_ms(visit)) {
            return Ok(());
        }
        let said_at = iso_text(said_at)?;
        // At its account's usage limit the reply is not judged now. Recovery waits the limit out, and judges it then.
        let is_left_to_recovery = self.workflow().is_waiting_at_limit(&turn.session_id)
            || self.with_runs(&turn.project_id, |runs| {
                runs.has_workflow_step_since(&task.id, &column.id, &said_at)
            })?;
        if is_left_to_recovery {
            if let Some(target) = recovery_target(turn, &subject) {
                self.workflow().resume_recovery(&target, resumed_by);
            }
            return Ok(());
        }
        let step = TurnStep {
            turn: turn.clone(),
            column_id: column.id.clone(),
            signal: controller.signal().clone(),
            agent_reply: Box::pin(ready(Some(reply.text))),
            accept_held: false,
            released_move: None,
            row_condition_answers: None,
        };
        if let StepOutcome::Judged(result) = self.workflow().run_step(step).await? {
            self.hand_on_verdict(turn, &subject, &result, Some(resumed_by));
        }
        Ok(())
    }

    /// `runRecovery`
    pub(super) async fn run_recovery(self: &Rc<Self>, turn: &EndedTaskTurn) -> Result<(), Failure> {
        let controller = AbortController::new();
        let _group = self.passes().track_group(&turn.task_id, &controller);
        self.workflow()
            .run_recovery_attempt(&turn.task_id, controller.signal())
            .await
    }

    /// `handOnStepVerdict`. `resumed_by` only for a session that came back.
    fn hand_on_verdict(
        &self,
        turn: &EndedTaskTurn,
        subject: &Subject,
        result: &WorkflowStepResult,
        resumed_by: Option<SessionResumer>,
    ) {
        if let Some(target) = recovery_target(turn, subject) {
            self.workflow()
                .after_step(&target, result, turn.turn_started_at, resumed_by);
        }
    }
}

/// What [`TurnEndRunner::run_group`] works with.
struct GroupInput<'a> {
    request: &'a PassRequest,
    subject: &'a Subject,
    /// The column's rows for this task.
    rows: Vec<ColumnAutomation>,
    pending: Vec<ColumnAutomation>,
    visit_started_at: Option<&'a str>,
    controller: &'a AbortController,
    runs_step: bool,
    judges_stop: bool,
    /// The task is in a workflow that runs.
    is_step: bool,
}

/// `None` for a task in no workflow.
fn recovery_target(turn: &EndedTaskTurn, subject: &Subject) -> Option<RecoveryTarget> {
    let workflow_id = filled(subject.task.workflow_id.as_deref())?;
    Some(RecoveryTarget {
        place: StepPlace {
            project_id: turn.project_id.clone(),
            task_id: subject.task.id.clone(),
            column_id: subject.column.id.clone(),
            workflow_id: workflow_id.to_owned(),
        },
        session_id: turn.session_id.clone(),
    })
}
