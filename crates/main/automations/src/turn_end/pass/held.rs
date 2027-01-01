//! Makes the move that waited for the agent's background work, when that work has ended.

use std::collections::HashSet;
use std::rc::Rc;

use futures_util::future::ready;
use kangentic_db_repositories::TaskMoveRepository;
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_shared_types::SessionResumer;
use kangentic_workflows::{
    HeldMove, HeldMoveKind, ReleasedMove, StepOutcome, WorkflowStepVerdict, needs_owner_question,
};
use tokio::sync::OnceCell;

use super::super::runner::{PassKind, PassRequest, TurnEndRunner};
use super::super::short;
use super::super::workflow::TurnStep;
use super::rows::RowsInput;
use super::{Settled, Subject, TurnReads};
use crate::app::Failure;
use crate::runner::abort::AbortController;

/// What a held move came to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Released {
    /// The turn is judged as any other.
    Judge,
    Handled,
}

impl TurnEndRunner {
    /// `restoreHeldMove`
    fn restore_held_move(&self, task_id: &str, held_move: HeldMove) {
        let workflow = self.workflow();
        if workflow.held_move(task_id).is_none() && workflow.has_recovery(task_id) {
            workflow.set_held_move(task_id, held_move);
        }
    }

    /// `settleHeldMove`: makes the move that waited for background work, when that work has ended.
    pub(super) async fn settle_held_move(
        self: &Rc<Self>,
        request: &PassRequest,
        subject: &Subject,
        held_move: HeldMove,
    ) -> Result<Released, Failure> {
        let turn = &request.turn;
        if self.workflow().held_move_reason(&turn.session_id).is_some() {
            return Ok(Released::Handled);
        }
        let task_id = &subject.task.id;
        let controller = AbortController::new();
        let group = self.passes().track_group(task_id, &controller);
        let result = self
            .release_move(request, subject, held_move, &controller)
            .await;
        drop(group);
        self.parts.host.clear_progress(task_id);
        result
    }

    async fn release_move(
        self: &Rc<Self>,
        request: &PassRequest,
        subject: &Subject,
        held_move: HeldMove,
        controller: &AbortController,
    ) -> Result<Released, Failure> {
        let turn = &request.turn;
        let (task, column) = (&subject.task, &subject.column);
        let place = format!("in {}", column.name);
        let accept_held = request.kind == PassKind::Held;
        match self
            .wait_until_settled(turn, controller, &place, accept_held)
            .await
        {
            Settled::Go => {}
            Settled::Newer => {
                self.abandon_for_newer_work(request, &column.id);
                return Ok(Released::Handled);
            }
            Settled::Stop | Settled::Busy => return Ok(Released::Handled),
        }
        // The original opens the database for the read, and fails when it does not open.
        drop(self.parts.moves.parts.databases.get(&turn.project_id)?);
        let reply = self.read_reply(&turn.into()).await;
        if controller.signal().is_aborted() {
            return Ok(Released::Handled);
        }
        self.workflow().clear_held_move(&task.id);
        if needs_owner_question(reply.as_deref()).is_some() {
            return Ok(Released::Judge);
        }
        tracing::info!(
            "[turn-end] Running task {}'s held move in {}: the background work that held it has ended.",
            short(&task.id),
            column.name
        );
        let released = match held_move.kind {
            HeldMoveKind::Step => Some(ReleasedMove::Step),
            HeldMoveKind::NoChanges => Some(ReleasedMove::NoChanges),
            HeldMoveKind::Row => None,
        };
        let result = match released {
            Some(released) => {
                self.release_step(request, subject, &held_move, released, reply, controller)
                    .await
            }
            None => {
                self.release_row(request, subject, &held_move, reply, controller)
                    .await
            }
        };
        if result.is_err() {
            self.restore_held_move(&task.id, held_move);
        }
        result
    }

    async fn release_step(
        self: &Rc<Self>,
        request: &PassRequest,
        subject: &Subject,
        held_move: &HeldMove,
        released: ReleasedMove,
        reply: Option<String>,
        controller: &AbortController,
    ) -> Result<Released, Failure> {
        let turn = &request.turn;
        let step = TurnStep {
            turn: turn.clone(),
            column_id: subject.column.id.clone(),
            signal: controller.signal().clone(),
            agent_reply: Box::pin(ready(reply)),
            accept_held: request.kind == PassKind::Held,
            released_move: Some(released),
            row_condition_answers: None,
        };
        let is_unmoved = match self.workflow().run_step(step).await? {
            StepOutcome::NewerTurn => {
                self.abandon_for_newer_work(request, &subject.column.id);
                false
            }
            StepOutcome::Dropped => true,
            StepOutcome::Judged(result) => {
                self.hand_on_verdict(turn, subject, &result, SessionResumer::User);
                result.verdict == WorkflowStepVerdict::MoveFailed
            }
        };
        if is_unmoved {
            self.restore_held_move(&subject.task.id, held_move.clone());
        }
        Ok(Released::Handled)
    }

    async fn release_row(
        self: &Rc<Self>,
        request: &PassRequest,
        subject: &Subject,
        held_move: &HeldMove,
        reply: Option<String>,
        controller: &AbortController,
    ) -> Result<Released, Failure> {
        let turn = &request.turn;
        let (task, column) = (&subject.task, &subject.column);
        let rows = self.rows_of(&turn.project_id, &column.id)?;
        let row = rows
            .into_iter()
            .find(|row| Some(&row.id) == held_move.row_id.as_ref());
        let Some(row) = row else {
            return Ok(Released::Judge);
        };
        let visit_started_at = {
            let connection = self.parts.moves.parts.databases.get(&turn.project_id)?;
            TaskMoveRepository::new(&connection).visit_started_at(&task.id, &column.id)?
        };
        let reads = TurnReads {
            runner: self.clone(),
            turn: turn.into(),
            carried: None,
            visit_started_at: None,
            reply: OnceCell::new_with(Some(reply)),
            user_messages: OnceCell::new_with(Some(UserMessageRead::Unreadable)),
        };
        let input = RowsInput {
            subject,
            release_held_moves: HashSet::from([row.id.clone()]),
            pending: vec![row],
            visit_started_at: visit_started_at.as_deref(),
            controller,
            reads: &reads,
            accept_held: request.kind == PassKind::Held,
            holds_moves: true,
        };
        let outcome = self.run_rows(turn, input).await?;
        if outcome.is_newer_turn {
            self.abandon_for_newer_work(request, &column.id);
        } else if self
            .task(turn)?
            .is_some_and(|task| task.swimlane_id == column.id)
        {
            self.restore_held_move(&task.id, held_move.clone());
        }
        Ok(Released::Handled)
    }
}
