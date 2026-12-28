use kangentic_shared_types::{OrUnknown, PermissionMode, PlanApproval};
use serde::{Deserialize, Serialize};

/// A permission mode as a row or a file has it.
pub type StoredMode = OrUnknown<PermissionMode>;

/// `resolveEffectivePermissionMode` of the transitions: the mode of a task, its column and the app make one.
pub type ResolveEffectiveMode =
    fn(Option<&StoredMode>, Option<&StoredMode>, &StoredMode) -> StoredMode;

/// What the plan hook of a session answers when its agent shows a plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanApprovalDecision {
    pub approve: bool,
    /// The mode the agent goes on in.
    pub mode: StoredMode,
    /// Where the task is after the approval, for the activity log.
    pub detail: Option<String>,
}

/// What a decision reads of a column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionColumn {
    pub name: String,
    pub permission_mode: Option<StoredMode>,
}

#[derive(Debug, Clone)]
pub struct PlanApprovalDecisionInput {
    pub agent_can_approve: bool,
    pub automations_disabled: bool,
    /// Whether the agent was started so that it can go on without permission checks.
    pub bypass_available: bool,
    pub column: DecisionColumn,
    pub column_plan_approval: OrUnknown<PlanApproval>,
    /// What the task's workflow says, for a task in one.
    pub workflow_task_value: Option<OrUnknown<PlanApproval>>,
    /// The column an approved plan moves the task to.
    pub target: Option<DecisionColumn>,
    pub task_permission_mode: Option<StoredMode>,
    pub global_permission_mode: StoredMode,
}

#[must_use]
pub fn resolve_plan_approval_decision(
    input: &PlanApprovalDecisionInput,
    resolve_effective_mode: ResolveEffectiveMode,
) -> PlanApprovalDecision {
    let column_plans = is_plan(input.column.permission_mode.as_ref());
    let is_automatic = match &input.workflow_task_value {
        Some(value) => *value == PlanApproval::Automatic,
        None => column_plans && input.column_plan_approval == PlanApproval::Automatic,
    };
    PlanApprovalDecision {
        approve: is_automatic && input.agent_can_approve && !input.automations_disabled,
        mode: continuing_mode(input, resolve_effective_mode),
        detail: Some(match &input.target {
            Some(target) => format!("Moved to {}", target.name),
            None => format!("Stayed in {}", input.column.name),
        }),
    }
}

fn is_plan(mode: Option<&StoredMode>) -> bool {
    mode.is_some_and(|mode| *mode == PermissionMode::Plan)
}

fn continuing_mode(
    input: &PlanApprovalDecisionInput,
    resolve_effective_mode: ResolveEffectiveMode,
) -> StoredMode {
    let is_reachable = |mode: &&StoredMode| {
        **mode != PermissionMode::Plan
            && (**mode != PermissionMode::BypassPermissions || input.bypass_available)
    };
    let task = input.task_permission_mode.as_ref();
    let global = &input.global_permission_mode;
    let lane = input.target.as_ref().unwrap_or(&input.column);
    let mode = resolve_effective_mode(task, lane.permission_mode.as_ref(), global);
    [Some(&mode), task, Some(global)]
        .into_iter()
        .flatten()
        .find(is_reachable)
        .cloned()
        .unwrap_or_else(|| PermissionMode::Default.into())
}
