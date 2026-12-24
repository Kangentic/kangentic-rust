//! Which agent a task gets in a column.

use kangentic_shared_types::DEFAULT_AGENT;
use serde::{Deserialize, Serialize};

/// Everything that can name a task's agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentResolutionInput<'a> {
    pub task_agent_override: Option<&'a str>,
    pub column_agent: Option<&'a str>,
    /// The agent the task ran last. It decides no agent, only whether this is a handoff.
    pub task_agent: Option<&'a str>,
    pub project_default_agent: Option<&'a str>,
}

/// The agent a task gets, and whether another one worked on it before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentResolution {
    pub agent: String,
    pub is_handoff: bool,
}

/// The task's own agent, else the column's, else the project's, else the default one.
#[must_use]
pub fn resolve_target_agent(input: &AgentResolutionInput<'_>) -> AgentResolution {
    let agent = input
        .task_agent_override
        .or(input.column_agent)
        .or(input.project_default_agent)
        .unwrap_or(DEFAULT_AGENT);
    AgentResolution {
        agent: agent.to_owned(),
        is_handoff: input.task_agent.is_some_and(|last| last != agent),
    }
}
