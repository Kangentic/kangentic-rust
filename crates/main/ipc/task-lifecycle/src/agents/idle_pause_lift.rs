//! `idle-pause-lift.ts`: whether a task that the idle timeout paused may start again by itself.

use kangentic_shared_domain::js;
use kangentic_shared_types::{
    OrUnknown, SessionRecord, SessionRecordStatus, SuspendedBy, Task, WorkflowState,
};
use kangentic_workflows::Workflows;

use crate::app::{Failure, Reports};

/// The source of `idlePauseLiftReporter`.
pub const IDLE_PAUSE_LIFT: &str = "idle_pause_lift";

/// What workflows have to say about a task's pause.
pub trait WorkflowHolds {
    /// `workflowOfTask(task, projectId)?.state === 'paused'`
    ///
    /// # Errors
    /// When the workflow cannot be read.
    fn is_workflow_paused(&self, task: &Task, project_id: &str) -> Result<bool, Failure>;

    /// `isUnderWorkflowRecovery`
    fn is_under_recovery(&self, task_id: &str) -> bool;
}

impl WorkflowHolds for Workflows {
    fn is_workflow_paused(&self, task: &Task, project_id: &str) -> Result<bool, Failure> {
        let workflow = self.workflow_of_task(task, project_id)?;
        Ok(workflow.is_some_and(|workflow| workflow.state == WorkflowState::Paused))
    }

    fn is_under_recovery(&self, task_id: &str) -> bool {
        self.recovery().is_under_recovery(task_id)
    }
}

/// `isHeldByWorkflow`. A workflow that cannot be read holds its task.
pub fn is_held_by_workflow(
    workflows: &dyn WorkflowHolds,
    reports: &dyn Reports,
    task: &Task,
    project_id: &str,
) -> bool {
    workflows
        .is_workflow_paused(task, project_id)
        .unwrap_or_else(|error| {
            tracing::warn!(
                "[IDLE_PAUSE] Could not read the workflow of task {}: {error}",
                js::first_units(&task.id, 8)
            );
            reports.report(IDLE_PAUSE_LIFT, &*error, &[], &[]);
            true
        })
}

/// `isLiftableIdlePause`: the idle timeout paused it, its start did not fail, and no workflow holds it.
pub fn is_liftable_idle_pause(
    workflows: &dyn WorkflowHolds,
    reports: &dyn Reports,
    task: &Task,
    project_id: &str,
    record: Option<&SessionRecord>,
) -> bool {
    let is_idle_pause = record.is_some_and(|record| {
        record.status == SessionRecordStatus::Suspended
            && record.suspended_by.as_ref().and_then(OrUnknown::known) == Some(SuspendedBy::Auto)
            && record
                .launch_failed_at
                .as_deref()
                .unwrap_or_default()
                .is_empty()
    });
    is_idle_pause
        && !workflows.is_under_recovery(&task.id)
        && !is_held_by_workflow(workflows, reports, task, project_id)
}
