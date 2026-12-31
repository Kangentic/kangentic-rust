//! Who may move a task while its workflow runs.

use kangentic_i18n::Text;
use kangentic_shared_types::{
    ActivityState, Number, OrUnknown, SessionStatus, SwimlaneRole, TaskMoveRecordOrigin,
    WorkflowState,
};

use super::refusals;
use kangentic_shared_types::text_enum;

text_enum! {
    /// Who asks for a move.
    pub enum WorkflowMoveOrigin {
        Renderer = "renderer",
        Agent = "agent",
        Mobile = "mobile",
        AutoMove = "auto-move",
        Automation = "automation",
        Workflow = "workflow",
    }
}

impl From<WorkflowMoveOrigin> for TaskMoveRecordOrigin {
    fn from(origin: WorkflowMoveOrigin) -> Self {
        match origin {
            WorkflowMoveOrigin::Renderer => Self::Renderer,
            WorkflowMoveOrigin::Agent => Self::Agent,
            WorkflowMoveOrigin::Mobile => Self::Mobile,
            WorkflowMoveOrigin::AutoMove => Self::AutoMove,
            WorkflowMoveOrigin::Automation => Self::Automation,
            WorkflowMoveOrigin::Workflow => Self::Workflow,
        }
    }
}

/// `isMoveByAPerson` of `src/shared/board/task-move-origin.ts`.
pub type IsMoveByAPerson = fn(TaskMoveRecordOrigin) -> bool;

/// A move of a workflow's task.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowMoveCheck<'a> {
    pub display_id: Number,
    pub workflow_title: &'a str,
    pub workflow_state: OrUnknown<WorkflowState>,
    pub origin: WorkflowMoveOrigin,
    pub from_swimlane_id: &'a str,
    pub from_role: Option<SwimlaneRole>,
    pub to_swimlane_id: &'a str,
    pub to_role: Option<SwimlaneRole>,
    /// The agent that asks is the task's own.
    pub mover_is_task_agent: bool,
    /// See [`is_stopped_on_board`].
    pub task_stopped: bool,
}

/// Why a workflow does not let its task move, or `None` when it does.
#[must_use]
pub fn workflow_move_refusal(
    check: &WorkflowMoveCheck<'_>,
    is_move_by_a_person: IsMoveByAPerson,
) -> Option<Text> {
    if check.from_swimlane_id == check.to_swimlane_id
        || check.workflow_state == WorkflowState::Draft
        || check.workflow_state == WorkflowState::Done
    {
        return None;
    }
    let is_paused = check.workflow_state == WorkflowState::Paused;
    let to_todo = check.to_role == Some(SwimlaneRole::Todo);
    if is_move_by_a_person(check.origin.into()) {
        let from_done = check.from_role == Some(SwimlaneRole::Done);
        let may_move = is_paused || (!to_todo && (from_done || check.task_stopped));
        return (!may_move).then(refusals::pause_to_move);
    }
    let (label, title) = (format!("#{}", check.display_id), check.workflow_title);
    if to_todo {
        return Some(refusals::to_do_needs_remove(&label, title));
    }
    match check.origin {
        WorkflowMoveOrigin::Automation | WorkflowMoveOrigin::AutoMove => None,
        WorkflowMoveOrigin::Agent if check.mover_is_task_agent => None,
        _ if is_paused => Some(refusals::paused_for_agents(&label, title)),
        WorkflowMoveOrigin::Workflow => None,
        _ => Some(refusals::locked(&label, title)),
    }
}

/// What the board knows of a task's agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardStopFacts {
    pub column_role: Option<SwimlaneRole>,
    pub session_status: Option<SessionStatus>,
    pub activity: Option<ActivityState>,
    pub starting: bool,
}

/// Whether a started task's agent is not at work, so a person may move the task.
#[must_use]
pub fn is_stopped_on_board(facts: BoardStopFacts) -> bool {
    if facts.column_role.is_some() || facts.starting {
        return false;
    }
    match facts.session_status {
        Some(SessionStatus::Queued) => false,
        Some(SessionStatus::Running) => facts.activity == Some(ActivityState::Idle),
        _ => true,
    }
}
