//! Approving an agent's plan for the owner: whether to, and the mode the agent goes on in.

mod decision;
mod read;
mod spawns;
mod workflow;
mod writer;

pub use decision::{
    DecisionColumn, PlanApprovalDecision, PlanApprovalDecisionInput, ResolveEffectiveMode,
    StoredMode, resolve_plan_approval_decision,
};
pub use read::{DecisionHost, DecisionReadCache, DecisionSession, read_plan_approval_decision};
pub use spawns::{PlanApprovalSpawns, SpawnedSession};
pub use workflow::{
    AgentChoice, PlanBoards, PlannedTask, StoredApproval, TaskPlanRead, WorkflowMembership,
    WorkflowNotices, WorkflowStore, WorkflowTasks, adopt_legacy_plan_approval,
    notify_workflows_reading_board, read_planned_plan_step_ids, read_planned_task_plan,
    read_planned_task_plan_approval, read_task_plan, read_task_plan_approval,
    read_task_plan_step_ids,
};
pub use writer::{
    OpenRead, PLAN_APPROVAL_FILE_NAME, PlanApprovalHost, PlanApprovalWriter,
    plan_approval_decision_path,
};
