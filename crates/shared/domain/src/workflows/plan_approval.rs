//! Who approves the plan of a workflow's task: its own setting, or the plan columns on its route.

use kangentic_i18n::{Message, Text, msg, text};
use kangentic_shared_types::{
    OrUnknown, PlanApproval, TaskPlanApproval, TaskPlanApprovalColumn, WorkflowStepPlan,
};

/// A column on a task's route that runs in plan mode.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowPlanColumn {
    pub name: String,
    pub plan_approval: OrUnknown<PlanApproval>,
    /// Kangentic can approve the plans of the agent it runs.
    pub agent_can_approve: bool,
    pub agent_name: String,
}

impl WorkflowPlanColumn {
    fn approves(&self) -> bool {
        self.plan_approval == PlanApproval::Automatic && self.agent_can_approve
    }
}

/// A task's plan approval and where it comes from. `None` with no plan column on its route.
#[must_use]
pub fn task_plan_approval(
    set: Option<OrUnknown<PlanApproval>>,
    plan_columns: &[WorkflowPlanColumn],
    board_name: &str,
    passed: bool,
) -> Option<TaskPlanApproval> {
    let first = plan_columns.first()?;
    let waiting = plan_columns.iter().find(|column| !column.approves());
    let deciding = waiting.unwrap_or(first);
    let unable = plan_columns.iter().find(|column| !column.agent_can_approve);
    let can_approve = plan_columns.iter().any(|column| column.agent_can_approve);
    let column_value: OrUnknown<PlanApproval> = match waiting {
        Some(_) => PlanApproval::Manual.into(),
        None => PlanApproval::Automatic.into(),
    };
    let value = if can_approve {
        set.clone().unwrap_or_else(|| column_value.clone())
    } else {
        PlanApproval::Manual.into()
    };
    let name = |column: &WorkflowPlanColumn| column.agent_name.clone();
    Some(TaskPlanApproval {
        set,
        value,
        column_value,
        can_approve,
        column: TaskPlanApprovalColumn {
            name: deciding.name.clone(),
            board_name: board_name.to_owned(),
        },
        agent_name: (!can_approve).then(|| name(unable.unwrap_or(deciding))),
        waiting_agent_name: unable.filter(|_| can_approve).map(name),
        passed,
    })
}

/// What a task stores for a choice: nothing when its columns give the same.
#[must_use]
pub fn normalize_task_plan_approval(
    requested: Option<PlanApproval>,
    column_value: &OrUnknown<PlanApproval>,
) -> Option<PlanApproval> {
    requested.filter(|requested| column_value != requested)
}

/// The tip of a plan step's Wait.
#[must_use]
pub const fn plan_step_wait_tip(value: PlanApproval) -> Message {
    match value {
        PlanApproval::Automatic => msg!("Kangentic approves the plan, and the card moves on."),
        PlanApproval::Manual => msg!("You approve the plan. Approving moves the card on."),
    }
}

#[must_use]
pub fn plan_step_waits_for_person(plan: &WorkflowStepPlan, value: PlanApproval) -> bool {
    value == PlanApproval::Manual || !plan.can_approve
}

#[must_use]
pub fn agent_cannot_approve_plans(agent_name: &str) -> Text {
    text!(
        "Kangentic can't approve {agentName}'s plans, so they wait for you.",
        agentName = agent_name
    )
}

fn label(value: &OrUnknown<PlanApproval>) -> &'static str {
    if *value == PlanApproval::Automatic {
        "Automatic"
    } else {
        "Manual"
    }
}

fn named(agent_name: Option<&String>) -> Option<&String> {
    agent_name.filter(|name| !name.is_empty())
}

/// A task's plan approval in a sentence, for an agent.
#[must_use]
pub fn task_plan_approval_sentence(view: Option<&TaskPlanApproval>) -> String {
    let Some(view) = view else {
        return "Plan approval: none, no plan column on its route.".to_owned();
    };
    let (value, column) = (label(&view.value), &view.column.name);
    let own_column = format!("its {column} column is {}", label(&view.column_value));
    let unable = named(view.agent_name.as_ref()).filter(|_| !view.can_approve);
    let mut sentence = if let Some(agent_name) = unable {
        format!(
            "Plan approval: Manual, because Kangentic can't approve {agent_name}'s plans ({own_column})."
        )
    } else if view.set.is_some() {
        let still_waits = named(view.waiting_agent_name.as_ref())
            .filter(|_| view.value == PlanApproval::Automatic)
            .map(|agent_name| format!(", but {agent_name}'s plans still wait for you"))
            .unwrap_or_default();
        format!("Plan approval: {value}, set for this task ({own_column}){still_waits}.")
    } else {
        format!(
            "Plan approval: {value}, from {}'s {column} column.",
            view.column.board_name
        )
    };
    if view.passed {
        sentence.push_str(&format!(
            " It has passed {column}, so it can no longer change."
        ));
    }
    sentence
}
