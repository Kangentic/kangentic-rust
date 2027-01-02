//! A workflow as an agent's tools show it: the types of `workflow-service.ts`.

use kangentic_shared_types::{
    Number, OrUnknown, PlanApproval, TaskPlanApproval, Workflow, WorkflowTaskPlace,
    WorkflowTaskRunSettings,
};
use serde::{Deserialize, Serialize};

/// A column only a person moves a card out of, on a route nobody chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultRouteGate {
    pub column: String,
    pub purpose: String,
}

/// One task of a workflow, planned or on a board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTaskView {
    /// The key of a planned task, or how a text names a task on a board.
    pub key: String,
    pub task_id: Option<String>,
    pub display_id: Option<Number>,
    pub project_id: String,
    /// The name of its project, when that is not the workflow's own. Each project counts its tasks for itself, so two can
    /// have a #7.
    pub other_project: Option<String>,
    /// The name of its board, when its project has more than one.
    #[serde(default)]
    pub board_name: Option<String>,
    pub title: String,
    pub column: String,
    pub place: WorkflowTaskPlace,
    /// The names of the columns it visits.
    pub route: Vec<String>,
    /// The columns somebody asked it to wait for the user in.
    pub wait: Vec<String>,
    /// The columns where the board itself makes it wait.
    pub board_wait: Vec<String>,
    /// The columns it waits in for its plan to be approved.
    pub plan_wait: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_route_gates: Option<Vec<DefaultRouteGate>>,
    pub waits_for: Vec<String>,
    pub run_settings: WorkflowTaskRunSettings,
    pub profile_name: Option<String>,
    pub stalled: Option<String>,
    pub plan_approval: Option<TaskPlanApproval>,
    pub own_plan_approval: Option<OrUnknown<PlanApproval>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowView {
    pub workflow: Workflow,
    pub home_project_id: String,
    pub tasks: Vec<WorkflowTaskView>,
    /// The boards with tasks of this workflow whose SSH host was removed.
    pub hidden_boards: Vec<String>,
}
