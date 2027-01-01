//! Runs the column's rows at the end of a turn.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_db_repositories::SwimlaneRepository;
use kangentic_i18n::Locale;
use kangentic_pty_lifecycle::turn_settled::is_turn_settled;
use kangentic_shared_content::automations::manifest::{
    automation_move_target_name, can_task_run_automations,
};
use kangentic_shared_types::{
    AutoCommandMode, AutomationTrigger, AutomationType, ColumnAutomation, Task,
};
use kangentic_workflows::RowMove;
use kangentic_workflows::turn::turn_app::EndedTaskTurn;

use super::super::runner::TurnEndRunner;
use super::super::runner_app::{EngineCheck, EngineRun, EngineSubject};
use super::super::{MessageToSession, MoveFromRow};
use super::{AGENT_NOT_IDLE_REASON, Subject, TurnReads, recovery_target};
use crate::adapters::adapter::{Call, MessageDelivery, MoveRequest};
use crate::app::Failure;
use crate::conditions::condition_prompt::ConditionAnswer;
use crate::runner::abort::AbortController;
use crate::runner::row_guards::{
    has_condition, has_user_text_match, needs_agent_reply, row_matches_task_filter,
};
use crate::runner::stopped_mark::show_automation_notification;
use crate::turn_end::move_target::{resolve_move_target, route_of};
use crate::turn_end::turn_app::AgentMessage;

/// What the rows came to.
#[derive(Default)]
pub(super) struct RowsOutcome {
    pub(super) has_messaged_agent: bool,
    pub(super) is_newer_turn: bool,
    pub(super) has_held_move: bool,
    pub(super) condition_answers: IndexMap<String, ConditionAnswer>,
}

/// The rows of a pass, and what they work with.
pub(super) struct RowsInput<'a> {
    pub(super) subject: &'a Subject,
    pub(super) pending: Vec<ColumnAutomation>,
    pub(super) visit_started_at: Option<&'a str>,
    pub(super) controller: &'a AbortController,
    pub(super) reads: &'a TurnReads,
    pub(super) accept_held: bool,
    pub(super) holds_moves: bool,
    pub(super) release_held_moves: HashSet<String>,
}

impl TurnEndRunner {
    /// `runRows`
    pub(super) async fn run_rows(
        self: &Rc<Self>,
        turn: &EndedTaskTurn,
        input: RowsInput<'_>,
    ) -> Result<RowsOutcome, Failure> {
        let RowsInput {
            subject,
            mut pending,
            visit_started_at,
            controller,
            reads,
            accept_held,
            holds_moves,
            release_held_moves,
        } = input;
        let (task, column, signal) = (&subject.task, &subject.column, controller.signal());
        pending.retain(|row| row_matches_task_filter(row, task));
        if pending.is_empty() {
            return Ok(RowsOutcome::default());
        }
        let engine_subject = self.engine_subject(turn, subject)?;
        let latest = self.task(turn)?;
        let is_disabled = latest.as_ref().unwrap_or(task).automations_disabled;
        if let Err(reason) = can_task_run_automations(is_disabled) {
            self.record_skips(
                turn,
                &pending,
                visit_started_at,
                &reason.in_language(Locale::En),
            )?;
            return Ok(RowsOutcome::default());
        }

        let agent_reply = if pending.iter().any(needs_agent_reply) {
            reads.reply().await
        } else {
            None
        };
        let (mut user_message, mut reports_user_messages) = (None, None);
        if pending.iter().any(has_user_text_match) {
            user_message = Some(reads.user_messages().await);
            let reader = &self.parts.carried.reader;
            reports_user_messages =
                reader.reports_user_messages(&turn.project_id, &turn.session_id);
        }
        let conditional: Vec<ColumnAutomation> = pending
            .iter()
            .filter(|row| has_condition(row))
            .cloned()
            .collect();
        let mut answers = IndexMap::new();
        let mut unavailable = None;
        if !conditional.is_empty() {
            let check = EngineCheck {
                subject: engine_subject.clone(),
                rows: conditional,
                extra: Vec::new(),
                agent_reply: agent_reply.clone(),
                signal: signal.clone(),
            };
            match self.parts.engine.check(check).await? {
                Ok(checked) => answers = checked.answers,
                Err(gap) => {
                    self.with_runs(&turn.project_id, |runs| {
                        let mut runnable = Vec::new();
                        for row in std::mem::take(&mut pending) {
                            if !has_condition(&row)
                                || !runs.has_skip_since(
                                    &row.id,
                                    &task.id,
                                    visit_started_at,
                                    &gap.reason,
                                )?
                            {
                                runnable.push(row);
                            }
                        }
                        pending = runnable;
                        Ok(())
                    })?;
                    unavailable = Some(gap);
                }
            }
        }
        let nothing_ran = |condition_answers| RowsOutcome {
            condition_answers,
            ..RowsOutcome::default()
        };
        if pending.is_empty() || signal.is_aborted() {
            return Ok(nothing_ran(answers));
        }
        let current = self.resolve_subject(turn)?;
        let Some(current) = current.filter(|current| current.column.id == column.id) else {
            return Ok(RowsOutcome::default());
        };
        let sessions = &self.parts.sessions;
        if !sessions.is_latest_turn(&turn.session_id, turn.work_serial) {
            return Ok(RowsOutcome {
                is_newer_turn: true,
                ..RowsOutcome::default()
            });
        }
        if !is_turn_settled(&**sessions, &turn.session_id, accept_held) {
            self.record_skips(turn, &pending, visit_started_at, AGENT_NOT_IDLE_REASON)?;
            return Ok(nothing_ran(answers));
        }

        let hold_moves = if holds_moves {
            self.workflow().held_move_reason(&turn.session_id)
        } else {
            None
        };
        let (unavailable_reason, unavailable_call_id) =
            unavailable.map_or((None, None), |gap| (Some(gap.reason), gap.call_id));
        let has_messaged_agent: Rc<Cell<bool>> = Rc::default();
        let notices = self.parts.notices.clone();
        let run = EngineRun {
            subject: EngineSubject {
                task: current.task.clone(),
                ..engine_subject.clone()
            },
            signal: signal.clone(),
            only_ids: pending.iter().map(|row| row.id.clone()).collect(),
            agent_reply,
            user_message,
            reports_user_messages,
            condition_answers: answers.clone(),
            condition_unavailable_reason: unavailable_reason,
            condition_unavailable_call_id: unavailable_call_id,
            deliver_to_agent: self.deliver_call(
                turn,
                &current.task,
                accept_held,
                &has_messaged_agent,
            ),
            move_task: self.move_call(&engine_subject, &current.task),
            show_notification: Rc::new(move |input| {
                show_automation_notification(&*notices, &input)
            }),
            on_progress: self.parts.host.on_progress(&task.id),
            hold_moves,
            release_held_moves,
        };
        let summary = self.parts.engine.run(run).await?;
        let trigger = AutomationTrigger::TurnEnd;
        self.parts
            .host
            .report_failures(&summary, &current.task, &turn.project_id, trigger);
        let held_row = summary
            .held_move_row_id
            .as_ref()
            .and_then(|id| pending.iter().find(|row| row.id == *id));
        if let Some(row) = held_row {
            self.hold_row_move(turn, &current, row)?;
        }
        Ok(RowsOutcome {
            has_messaged_agent: has_messaged_agent.get(),
            is_newer_turn: false,
            has_held_move: held_row.is_some(),
            condition_answers: answers,
        })
    }

    fn deliver_call(
        self: &Rc<Self>,
        turn: &EndedTaskTurn,
        task: &Rc<Task>,
        accept_held: bool,
        has_messaged_agent: &Rc<Cell<bool>>,
    ) -> Call<MessageDelivery, Option<String>> {
        let (runner, turn, task) = (self.clone(), turn.clone(), task.clone());
        let has_messaged_agent = has_messaged_agent.clone();
        Rc::new(move |delivery: MessageDelivery| {
            let moves = runner.parts.moves.clone();
            let has_messaged_agent = has_messaged_agent.clone();
            let agent = task.agent.as_deref();
            let verifier = moves
                .parts
                .verifiers
                .for_agent(&turn.project_id, agent, &task.id);
            let message = MessageToSession {
                message: AgentMessage {
                    task_id: task.id.clone(),
                    session_id: turn.session_id.clone(),
                    message: delivery.message,
                    // Only `deferred` differs in the original, and the wait for the turn is always on here.
                    mode: delivery.mode.known().unwrap_or(AutoCommandMode::Immediate),
                    verifier,
                    freshly_spawned: false,
                },
                signal: delivery.signal,
                accept_held,
                idle_without_quiet_ms: None,
            };
            Box::pin(async move {
                moves.deliver_to_session(message).await?;
                has_messaged_agent.set(true);
                Ok(None)
            })
        })
    }

    fn move_call(
        self: &Rc<Self>,
        subject: &EngineSubject,
        task: &Rc<Task>,
    ) -> Call<MoveRequest, String> {
        let (moves, subject, task) = (self.parts.moves.clone(), subject.clone(), task.clone());
        Rc::new(move |request: MoveRequest| {
            let moves = moves.clone();
            let asked = MoveFromRow {
                project_id: subject.project_id.clone(),
                project_path: subject.project_path.clone(),
                task: (*task).clone(),
                from_column: (*subject.column).clone(),
                request,
                from_turn_end_group: true,
            };
            Box::pin(async move { moves.move_task(asked).await })
        })
    }

    fn hold_row_move(
        &self,
        turn: &EndedTaskTurn,
        current: &Subject,
        row: &ColumnAutomation,
    ) -> Result<(), Failure> {
        let Some(target) = recovery_target(turn, current) else {
            return Ok(());
        };
        let columns = {
            let parts = &self.parts.moves.parts;
            let connection = parts.databases.get(&turn.project_id)?;
            SwimlaneRepository::new(&connection, &*parts.stamps).list()?
        };
        let kind: Option<AutomationType> = row.r#type.known();
        let requested = kind.and_then(|kind| automation_move_target_name(kind, &row.config));
        let to = resolve_move_target(
            &columns,
            &current.column.id,
            requested,
            route_of(&current.task),
        );
        let row_move = RowMove {
            row_id: row.id.clone(),
            target_name: to.ok().map(|column| column.name.clone()),
            work_serial: turn.work_serial,
        };
        self.workflow().hold_row_move(&target, row_move);
        Ok(())
    }
}
