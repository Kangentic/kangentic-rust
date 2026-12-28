//! Which servers agents run on. The app tells the search worker, which reads their conversations there
//! (`remote-targets.ts`).

use std::collections::HashMap;

use kangentic_shared_types::ResolvedExecutionTarget;
use serde::{Deserialize, Serialize};

/// The servers one agent knows, each with the key the agent knows it by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentRemoteTargets {
    pub adapter: String,
    pub targets: Vec<(String, ResolvedExecutionTarget)>,
}

pub type RemoteTargets = Vec<AgentRemoteTargets>;

/// The agents of the app, as far as they run on servers (`agentRegistry`, and `remoteExecution` of an
/// adapter).
pub trait RemoteExecutionAgents {
    /// Every agent, those that never run on a server too.
    fn names(&self) -> Vec<String>;

    /// Empty for an agent that knows none, or never runs on one.
    fn known_targets(&self, agent: &str) -> Vec<(String, ResolvedExecutionTarget)>;

    /// Replaces what the agent knows.
    fn adopt_targets(&self, agent: &str, targets: Vec<(String, ResolvedExecutionTarget)>);
}

#[must_use]
pub fn collect_remote_targets(agents: &dyn RemoteExecutionAgents) -> RemoteTargets {
    let entries = agents
        .names()
        .into_iter()
        .map(|adapter| AgentRemoteTargets {
            targets: agents.known_targets(&adapter),
            adapter,
        });
    entries.filter(|entry| !entry.targets.is_empty()).collect()
}

/// Every agent gets its list, and one that is not in `remote_targets` gets an empty one.
pub fn adopt_remote_targets(agents: &dyn RemoteExecutionAgents, remote_targets: RemoteTargets) {
    let mut by_agent: HashMap<String, Vec<_>> = remote_targets
        .into_iter()
        .map(|entry| (entry.adapter, entry.targets))
        .collect();
    for name in agents.names() {
        let targets = by_agent.remove(&name).unwrap_or_default();
        agents.adopt_targets(&name, targets);
    }
}
