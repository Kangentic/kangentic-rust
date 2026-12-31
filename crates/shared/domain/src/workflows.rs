//! Workflows: a task's route over its board, who may move it, and what the screens and agents are told.

mod lock;
mod plan_approval;
mod prompt;
/// Why a workflow's tasks, links and routes cannot change. A `Text` is for the user, and its `english()` for an
/// agent.
pub mod refusals;
mod route;
mod run_settings;

pub use lock::*;
pub use plan_approval::*;
pub use prompt::*;
pub use route::*;
pub use run_settings::*;

use kangentic_i18n::{Text, msg, text};
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigWorkflows, Number, OrUnknown, Workflow,
    WorkflowPausedTaskSuspendedBy, WorkflowState, WorkflowSummary,
};
use serde::Serialize;

use kangentic_shared_types::text_enum;

/// The agent that plans workflows, as Settings has it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct WorkflowAgentChoice {
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[must_use]
pub fn workflow_agent_choice(config: Option<&AppConfigWorkflows>) -> WorkflowAgentChoice {
    config.map_or_else(WorkflowAgentChoice::default, |config| WorkflowAgentChoice {
        agent: config.agent.clone().flatten(),
        model: config.model.clone().flatten(),
        effort: config.effort.clone().flatten(),
    })
}

/// What of an agent decides whether it can plan workflows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowAgentCandidate<'a> {
    pub name: &'a str,
    pub supports_workflow_agent: bool,
    pub supports_model_override: bool,
}

impl<'a> From<&'a AgentDetectionInfo> for WorkflowAgentCandidate<'a> {
    fn from(agent: &'a AgentDetectionInfo) -> Self {
        let capabilities = agent.capabilities.as_ref();
        Self {
            name: &agent.name,
            supports_workflow_agent: agent.supports_workflow_agent.unwrap_or(false),
            supports_model_override: capabilities
                .and_then(|capabilities| capabilities.supports_model_override)
                .unwrap_or(false),
        }
    }
}

text_enum! {
    /// What the user still has to pick.
    pub enum WorkflowAgentSetupGap {
        Agent = "agent",
        Model = "model",
    }
}

#[must_use]
pub fn workflow_agent_setup_gap<'a>(
    agents: impl IntoIterator<Item = impl Into<WorkflowAgentCandidate<'a>>>,
    choice: &WorkflowAgentChoice,
) -> Option<WorkflowAgentSetupGap> {
    let is_empty = |choice: &Option<String>| choice.as_ref().is_none_or(String::is_empty);
    let chosen = agents
        .into_iter()
        .map(Into::into)
        .find(|agent| !is_empty(&choice.agent) && Some(agent.name) == choice.agent.as_deref())
        .filter(|agent| agent.supports_workflow_agent);
    match chosen {
        None => Some(WorkflowAgentSetupGap::Agent),
        Some(agent) if agent.supports_model_override && is_empty(&choice.model) => {
            Some(WorkflowAgentSetupGap::Model)
        }
        Some(_) => None,
    }
}

/// Whether a workflow has tasks and never had an agent, because something else planned it.
#[must_use]
pub fn awaits_first_agent(workflow: &Workflow, task_count: usize) -> bool {
    workflow.state != WorkflowState::Done && workflow.agent_name.is_none() && task_count > 0
}

/// The state the screens show. A running workflow is paused when all tasks in progress are.
#[must_use]
pub fn workflow_shown_state(summary: &WorkflowSummary) -> OrUnknown<WorkflowState> {
    if is_shown_paused_by_tasks(summary) {
        WorkflowState::Paused.into()
    } else {
        summary.workflow.state.clone()
    }
}

#[must_use]
pub fn is_shown_paused_by_tasks(summary: &WorkflowSummary) -> bool {
    let paused_count = summary.paused_tasks.len();
    summary.workflow.state == WorkflowState::Running
        && paused_count > 0
        && paused_count as f64 >= summary.in_progress_count.get()
}

/// Whom the tip of a workflow's Resume names.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ResumeTipSubject<'a> {
    /// One task that was paused because its agent was idle.
    Idle {
        display_id: Number,
        column_name: &'a str,
    },
    /// One task that a person paused.
    User {
        display_id: Number,
    },
    Several {
        count: usize,
    },
}

#[must_use]
pub fn resume_tip_subject(summary: &WorkflowSummary) -> Option<ResumeTipSubject<'_>> {
    if !is_shown_paused_by_tasks(summary) {
        return None;
    }
    Some(match summary.paused_tasks.as_slice() {
        [task] => match task.suspended_by {
            WorkflowPausedTaskSuspendedBy::Auto => ResumeTipSubject::Idle {
                display_id: task.display_id,
                column_name: &task.column_name,
            },
            WorkflowPausedTaskSuspendedBy::User => ResumeTipSubject::User {
                display_id: task.display_id,
            },
        },
        paused => ResumeTipSubject::Several {
            count: paused.len(),
        },
    })
}

/// Stands for a task that is waited for and could not be read.
pub const UNNAMED_BLOCKER_LABEL: &str = "a task";

/// What a waiting task's card says.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitingLabel {
    pub label: Text,
    pub paused: bool,
}

/// What a card in To Do says it waits for. `pending` are the labels of the tasks it is blocked by.
#[must_use]
pub fn waiting_label(pending: &[String], paused: bool) -> WaitingLabel {
    let label = match pending {
        [] if paused => msg!("Paused", context: "workflow state").into(),
        [] => msg!("Queued...").into(),
        [blocker] if blocker == UNNAMED_BLOCKER_LABEL => msg!("Blocked by a task...").into(),
        [blocker] => text!("Blocked by {blocker}...", blocker = blocker),
        _ => text!(
            "{count, plural, one {Blocked by # task...} other {Blocked by # tasks...}}",
            count = pending.len()
        ),
    };
    WaitingLabel {
        label,
        paused: paused && pending.is_empty(),
    }
}
