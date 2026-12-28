//! The Wait box of a step that runs in plan mode.

use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_domain::workflows::{
    agent_cannot_approve_plans, plan_step_wait_tip, plan_step_waits_for_person,
};
use kangentic_shared_types::{
    OrUnknown, PlanApproval, WorkflowRouteStep, WorkflowRouteStepState, WorkflowStepPlan,
    WorkflowStepWaitValue, WorkflowTaskPlace, WorkflowViewTask,
};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanStepWait {
    pub checked: bool,
    /// Why it cannot change.
    pub reason: Option<String>,
    pub tip: Option<String>,
}

#[must_use]
pub fn step_plan(step: &WorkflowRouteStep) -> Option<&WorkflowStepPlan> {
    step.plan.as_ref().and_then(Option::as_ref)
}

/// The step whose Wait box sets the plan approval of the task.
#[must_use]
pub fn controlling_plan_step(task: &WorkflowViewTask) -> Option<&WorkflowRouteStep> {
    task.steps.iter().find(|step| {
        step_plan(step).is_some_and(|plan| plan.can_approve)
            && step.state != WorkflowRouteStepState::Skipped
            && step.state != WorkflowRouteStepState::Done
            && step.wait != Some(WorkflowStepWaitValue::Board)
    })
}

/// `held` is while the workflow agent works.
#[must_use]
pub fn plan_step_wait(
    task: &WorkflowViewTask,
    step: &WorkflowRouteStep,
    held: bool,
) -> PlanStepWait {
    let column_name = step.name.as_str();
    let plan = step_plan(step);
    // Only a file by hand can hold another word. The original takes it for neither.
    let value = task
        .plan_approval
        .as_ref()
        .map_or(PlanApproval::Manual, |approval| {
            OrUnknown::known(&approval.value).unwrap_or(PlanApproval::Automatic)
        });
    let checked = match plan {
        Some(plan) => plan_step_waits_for_person(plan, value),
        None => value == PlanApproval::Manual,
    };
    let locked = |reason: kangentic_i18n::Text, checked: bool| PlanStepWait {
        checked,
        reason: Some(reason.show()),
        tip: None,
    };
    if step.state == WorkflowRouteStepState::Skipped {
        return locked(refusals::wait_skipped(column_name), false);
    }
    if step.wait == Some(WorkflowStepWaitValue::Board) {
        return locked(refusals::board_wait(column_name), true);
    }
    if let Some(plan) = plan.filter(|plan| !plan.can_approve) {
        return locked(agent_cannot_approve_plans(&plan.agent_name), checked);
    }
    if task.place == WorkflowTaskPlace::Done || step.state == WorkflowRouteStepState::Done {
        return locked(refusals::plan_step_passed(column_name), checked);
    }
    if let Some(controlling) = controlling_plan_step(task)
        && controlling.swimlane_id != step.swimlane_id
    {
        return locked(refusals::plan_step_follows(&controlling.name), checked);
    }
    if held {
        return locked(refusals::agent_working(), checked);
    }
    PlanStepWait {
        checked,
        reason: None,
        tip: Some(plan_step_wait_tip(value).show()),
    }
}

/// What a step shows about waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitMarker {
    Plan,
    Asked,
    Board,
    None,
}

impl WaitMarker {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Asked => "asked",
            Self::Board => "board",
            Self::None => "none",
        }
    }
}

#[must_use]
pub fn wait_marker(step: &WorkflowRouteStep, plan_wait: Option<&PlanStepWait>) -> WaitMarker {
    match (plan_wait, step.wait) {
        (_, Some(WorkflowStepWaitValue::Board)) => WaitMarker::Board,
        (Some(plan_wait), _) if plan_wait.checked => WaitMarker::Plan,
        (None, Some(WorkflowStepWaitValue::Asked)) => WaitMarker::Asked,
        _ => WaitMarker::None,
    }
}
