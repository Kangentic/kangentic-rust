//! What the end of a turn asks of the workflows: one place for all of it.

use kangentic_shared_types::Task;

/// `workflow-step.ts` and `workflow-recovery.ts`
pub trait TurnEndWorkflow {
    /// `workflowStepApplies`: the task's workflow runs.
    fn step_applies(&self, task: &Task, project_id: &str) -> bool;
}
