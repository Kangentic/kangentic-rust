//! The agents the app knows.

use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};

use crate::adapter::AgentAdapter;

/// Nobody made an adapter for this name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("No agent adapter registered for \"{0}\"")]
pub struct UnknownAgent(pub String);

/// One adapter for each agent. The app has one of these.
#[derive(Clone, Default)]
pub struct AgentRegistry {
    adapters: IndexMap<&'static str, Arc<dyn AgentAdapter>>,
}

/// Every agent the app has.
pub struct BuiltInAgents {
    pub claude: Arc<dyn AgentAdapter>,
    pub codex: Arc<dyn AgentAdapter>,
    pub gemini: Arc<dyn AgentAdapter>,
    pub aider: Arc<dyn AgentAdapter>,
    pub cursor: Arc<dyn AgentAdapter>,
    pub warp: Arc<dyn AgentAdapter>,
    pub copilot: Arc<dyn AgentAdapter>,
    pub opencode: Arc<dyn AgentAdapter>,
    pub qwen: Arc<dyn AgentAdapter>,
    pub kimi: Arc<dyn AgentAdapter>,
    pub droid: Arc<dyn AgentAdapter>,
    pub ollama: Arc<dyn AgentAdapter>,
    pub grok: Arc<dyn AgentAdapter>,
    pub antigravity: Arc<dyn AgentAdapter>,
    pub goose: Arc<dyn AgentAdapter>,
    pub kilo: Arc<dyn AgentAdapter>,
}

impl From<BuiltInAgents> for AgentRegistry {
    /// In the order the lists of agents show them.
    fn from(agents: BuiltInAgents) -> Self {
        let mut registry = Self::default();
        for adapter in [
            agents.claude,
            agents.codex,
            agents.gemini,
            agents.aider,
            agents.cursor,
            agents.warp,
            agents.copilot,
            agents.opencode,
            agents.qwen,
            agents.kimi,
            agents.droid,
            agents.ollama,
            agents.grok,
            agents.antigravity,
            agents.goose,
            agents.kilo,
        ] {
            registry.register(adapter);
        }
        registry
    }
}

impl AgentRegistry {
    /// Takes the place of an adapter with the same name.
    pub fn register(&mut self, adapter: Arc<dyn AgentAdapter>) {
        self.adapters.insert(adapter.name(), adapter);
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Arc<dyn AgentAdapter>> {
        self.adapters.get(name)
    }

    /// # Errors
    ///
    /// When no adapter has the name.
    pub fn get_or_throw(&self, name: &str) -> Result<&Arc<dyn AgentAdapter>, UnknownAgent> {
        self.get(name).ok_or_else(|| UnknownAgent(name.to_owned()))
    }

    /// The adapter of a `sessions.session_type`, such as `claude_agent`.
    #[must_use]
    pub fn get_by_session_type(&self, session_type: &str) -> Option<&Arc<dyn AgentAdapter>> {
        self.adapters
            .values()
            .find(|adapter| adapter.facts().session_type == session_type)
    }

    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.adapters.contains_key(name)
    }

    /// The names, in the order they were registered.
    #[must_use]
    pub fn list(&self) -> Vec<&'static str> {
        self.adapters.keys().copied().collect()
    }

    pub fn adapters(&self) -> impl Iterator<Item = &Arc<dyn AgentAdapter>> {
        self.adapters.values()
    }

    /// The names the agents' processes have, once each.
    #[must_use]
    pub fn agent_process_names(&self) -> Vec<&'static str> {
        let names: IndexSet<&'static str> = self
            .adapters
            .values()
            .flat_map(|adapter| adapter.facts().process_names)
            .copied()
            .collect();
        names.into_iter().collect()
    }
}
