//! What the pickers of a column, a task and a project offer for an agent.

use kangentic_shared_domain::agent::session_effort_levels;
use kangentic_shared_types::{AgentDetectionInfo, AgentDetectionInfoHostStatus};
use kangentic_ui_stores::Store;
use kangentic_ui_stores::config::ConfigState;

use crate::agents::use_known_models::{known_models, listed_agent};
use crate::reactive::use_store;

#[derive(Debug, Clone, PartialEq)]
pub struct AgentCapabilityResolution {
    /// `None` for no agent, and for one that is not in the list.
    pub info: Option<AgentDetectionInfo>,
    pub models: Vec<String>,
    /// Where the levels follow the model, those of the model that was given.
    pub effort_levels: Vec<String>,
    pub supports_model_override: bool,
    /// The agents that were found on this computer, or on the project's host.
    pub available_agents: Vec<AgentDetectionInfo>,
    /// Whether there is another agent to pick.
    pub can_pick_agent: bool,
}

impl AgentCapabilityResolution {
    #[must_use]
    pub fn read(state: &ConfigState, effective_agent: Option<&str>, model: Option<&str>) -> Self {
        let info = listed_agent(&state.agent_list, effective_agent);
        let capabilities = info.and_then(|info| info.capabilities.as_ref());
        // A host does not say what its agent can do. The model is still to be chosen there, unless the agent
        // cannot run.
        let on_host_without_capabilities = info.is_some_and(|info| {
            info.host_id.is_some()
                && info.capabilities.is_none()
                && info.host_status != Some(AgentDetectionInfoHostStatus::Missing)
                && info.unsupported_on_host != Some(true)
        });
        let supports_override = capabilities
            .is_some_and(|capabilities| capabilities.supports_model_override == Some(true));
        let available_agents: Vec<AgentDetectionInfo> = state
            .agent_list
            .iter()
            .filter(|entry| entry.found)
            .cloned()
            .collect();
        Self {
            info: info.cloned(),
            models: known_models(state, effective_agent),
            effort_levels: session_effort_levels(capabilities, model).to_vec(),
            supports_model_override: supports_override || on_host_without_capabilities,
            can_pick_agent: available_agents.len() > 1,
            available_agents,
        }
    }
}

/// `useAgentCapabilityResolution`
#[must_use]
pub fn use_agent_capability_resolution(
    config: &Store<ConfigState>,
    effective_agent: Option<&str>,
    model: Option<&str>,
) -> AgentCapabilityResolution {
    let (agent, model) = (effective_agent.map(str::to_owned), model.map(str::to_owned));
    use_store(config, move |state| {
        AgentCapabilityResolution::read(state, agent.as_deref(), model.as_deref())
    })
}
