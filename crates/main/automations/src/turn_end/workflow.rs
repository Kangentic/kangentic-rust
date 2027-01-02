//! What an ended turn asks of the workflow its task is in. [`AppWorkflow`](crate::workflows::AppWorkflow) asks the
//! real ones.

use std::fmt;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_types::{ActivityState, SessionResumer, Task};
use kangentic_workflows::turn::turn_app::EndedTaskTurn;
use kangentic_workflows::{
    HeldMove, RecoveryTarget, ReleasedMove, RowMove, StepOutcome, WorkflowStepResult,
};

use crate::app::Failure;
use crate::conditions::condition_prompt::ConditionAnswer;
use crate::runner::abort::AbortSignal;

/// A finished turn to judge.
pub struct TurnStep {
    pub turn: EndedTaskTurn,
    /// The column the task was in when the turn ended.
    pub column_id: String,
    pub signal: AbortSignal,
    /// Read when the workflow asks for it.
    pub agent_reply: LocalBoxFuture<'static, Option<String>>,
    /// Judge a turn that only its background work holds.
    pub accept_held: bool,
    pub released_move: Option<ReleasedMove>,
    /// What the column's rows were answered at this turn end, by the row's id.
    pub row_condition_answers: Option<IndexMap<String, ConditionAnswer>>,
}

impl fmt::Debug for TurnStep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TurnStep")
            .field("turn", &self.turn)
            .field("column_id", &self.column_id)
            .field("accept_held", &self.accept_held)
            .field("released_move", &self.released_move)
            .finish_non_exhaustive()
    }
}

/// The app's workflows, as far as an ended turn asks them.
pub trait TurnEndWorkflow {
    /// `workflowStepApplies`: the task is in a workflow that runs.
    fn step_applies(&self, task: &Task, project_id: &str) -> bool;

    /// `isTaskWorkflowPaused`
    fn is_paused(&self, task: &Task, project_id: &str) -> bool;

    /// `heldMoveReason`: what a move waits for. `None` when no background command holds the turn.
    fn held_move_reason(&self, session_id: &str) -> Option<String>;

    /// `runWorkflowStep`
    fn run_step(&self, step: TurnStep) -> LocalBoxFuture<'static, Result<StepOutcome, Failure>>;

    /// `afterWorkflowStep`. `resumed_by` only for a session that came back.
    fn after_step(
        &self,
        target: &RecoveryTarget,
        result: &WorkflowStepResult,
        turn_started_at: Option<f64>,
        resumed_by: Option<SessionResumer>,
    );

    /// `holdRowMoveForBackgroundWork`
    fn hold_row_move(&self, target: &RecoveryTarget, row_move: RowMove);

    /// `repeatsWorkingVerdict`
    fn repeats_working_verdict(
        &self,
        task_id: &str,
        column_id: &str,
        final_line: Option<&str>,
    ) -> bool;

    /// `noteHeldTurnDrained`
    fn note_held_turn_drained(&self, target: &RecoveryTarget);

    /// `resumeWorkflowRecovery`
    fn resume_recovery(&self, target: &RecoveryTarget, resumed_by: SessionResumer);

    /// Whether the session waits at its account's usage limit.
    fn is_waiting_at_limit(&self, session_id: &str) -> bool;

    /// `armWorkflowRecoveryOnIdle`
    fn arm_recovery_on_idle(&self, session_id: &str);

    /// `noteWorkflowSessionActivity`
    fn note_session_activity(&self, session_id: &str, activity: ActivityState);

    /// `noteRecoveryTurnEnded`
    fn note_recovery_turn_ended(&self, session_id: &str);

    /// `noteRecoveryTurnFailed`
    fn note_recovery_turn_failed(&self, session_id: &str);

    /// `runRecoveryAttempt`
    fn run_recovery_attempt(
        &self,
        task_id: &str,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `noteRecoveryAttemptDropped`
    fn note_recovery_attempt_dropped(&self, task_id: &str);

    /// `getHeldMove`
    fn held_move(&self, task_id: &str) -> Option<HeldMove>;

    /// `setHeldMove`
    fn set_held_move(&self, task_id: &str, held: HeldMove);

    /// `clearHeldMove`
    fn clear_held_move(&self, task_id: &str);

    /// `getRecoveryEntry(taskId) !== undefined`
    fn has_recovery(&self, task_id: &str) -> bool;
}
