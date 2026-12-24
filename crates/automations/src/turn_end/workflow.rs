//! What an ended turn asks of the workflow its task is in: `workflow-step.ts` and `workflow-recovery.ts`. The names
//! are those of `kangentic-workflow-core`.

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_types::{ActivityState, SessionResumer, Task};
use kangentic_workflow_core::{HeldMove, WorkflowBlocker, WorkflowStepVerdict};

use super::EndedTurn;
use crate::abort::AbortSignal;
use crate::app::Failure;
use crate::condition_prompt::ConditionAnswer;

/// A task in a column, on a workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPlace {
    pub project_id: String,
    pub task_id: String,
    pub column_id: String,
    pub workflow_id: String,
}

/// The same with the session of its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryTarget {
    pub place: StepPlace,
    pub session_id: String,
}

/// What came of the check of a step.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowStepResult {
    pub verdict: WorkflowStepVerdict,
    pub reason: Option<String>,
    pub work_serial: f64,
    pub first_this_visit: Option<bool>,
    pub blockers: Vec<WorkflowBlocker>,
    /// The column that a held move goes to.
    pub held_move_to: Option<String>,
    pub held_no_changes: bool,
    /// The last line of the reply that was judged.
    pub final_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepOutcome {
    Judged(WorkflowStepResult),
    /// The agent works on another turn by now.
    NewerTurn,
    /// The turn is no step of a running workflow, or stopped being one meanwhile.
    Dropped,
}

/// A held move whose background work has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleasedMove {
    Step,
    NoChanges,
}

/// A finished turn to judge.
#[derive(Debug, Clone)]
pub struct TurnStep {
    pub turn: EndedTurn,
    /// The column the task was in when the turn ended.
    pub column_id: String,
    pub signal: AbortSignal,
    pub agent_reply: Option<String>,
    /// Judge a turn that only its background work holds.
    pub accept_held: bool,
    pub released_move: Option<ReleasedMove>,
    /// What the column's rows were answered at this turn end, by the row's id.
    pub row_condition_answers: Option<IndexMap<String, ConditionAnswer>>,
}

/// A move that a row asked for while background work held the turn.
#[derive(Debug, Clone, PartialEq)]
pub struct HeldRowMove {
    pub row_id: String,
    /// `None` when there is no such column.
    pub target_name: Option<String>,
    pub work_serial: f64,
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

    /// `afterWorkflowStep`
    fn after_step(
        &self,
        target: &RecoveryTarget,
        result: &WorkflowStepResult,
        turn_started_at: Option<f64>,
        resumed_by: SessionResumer,
    );

    /// `holdRowMoveForBackgroundWork`
    fn hold_row_move(&self, target: &RecoveryTarget, row_move: HeldRowMove);

    /// `repeatsWorkingVerdict`
    fn repeats_working_verdict(&self, task_id: &str, column_id: &str, final_line: Option<&str>) -> bool;

    /// `noteHeldTurnDrained`
    fn note_held_turn_drained(&self, target: &RecoveryTarget);

    /// `resumeWorkflowRecovery`
    fn resume_recovery(&self, target: &RecoveryTarget, resumed_by: SessionResumer);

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
