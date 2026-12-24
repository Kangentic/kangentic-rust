//! `spawn-override-validation.ts`: whether an agent, a model or an effort can start a task, checked while the
//! agent that asks for it can still choose another.

use std::collections::HashSet;
use std::time::Duration;

use futures_util::future::BoxFuture;
use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::agent::session_effort_levels;
use kangentic_shared_domain::agent::{parse_model_family, parse_model_id};
use kangentic_shared_domain::js::{compare_units, trim};
use kangentic_shared_types::{AgentDetectionInfo, DEFAULT_AGENT};

use crate::error::ToolError;
use crate::project_resolver::AgentValidationConfig;

/// How long to wait for what the agents can do. A choice that cannot be checked by then is let through.
pub const CAPABILITY_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// The agents the app knows.
pub trait AgentInventory: Send + Sync {
    /// `agentRegistry.list()`
    fn names(&self) -> Vec<String>;

    /// `listAgents(cliPathOverrides, false)`: each agent, and what the installed one can do.
    fn list(
        &self,
        cli_path_overrides: &IndexMap<String, Option<String>>,
    ) -> BoxFuture<'static, Result<Vec<AgentDetectionInfo>, ToolError>>;
}

/// What a call wants a task to start with, and what applies where it says nothing.
#[derive(Debug, Clone, Default)]
pub struct SpawnOverrides<'a> {
    pub agent: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub task_agent: Option<&'a str>,
    pub column_agent: Option<&'a str>,
    pub project_agent: Option<&'a str>,
}

fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

impl<'a> SpawnOverrides<'a> {
    /// The agent the task starts, and where that comes from.
    fn resolved_agent(&self) -> (&'a str, &'static str) {
        let choices = [
            (self.agent, "the agent set by this call"),
            (self.task_agent, "the agent pinned on this task"),
            (self.column_agent, "the destination column"),
            (self.project_agent, "the project default"),
        ];
        choices
            .into_iter()
            .find_map(|(agent, source)| Some((filled(agent)?, source)))
            .unwrap_or((DEFAULT_AGENT, "the app default"))
    }
}

/// Why a task cannot start this way, or `None` when it can, or nobody can tell.
pub async fn validate_spawn_overrides(
    overrides: &SpawnOverrides<'_>,
    config: &AgentValidationConfig,
    inventory: &dyn AgentInventory,
) -> Option<String> {
    if let Some(agent) = filled(overrides.agent) {
        let names = inventory.names();
        if !names.iter().any(|name| name == agent) {
            return Some(format!(
                "agentOverride \"{agent}\" is not a registered agent. Valid values: {}. \
                Retrying this call unchanged will fail identically.",
                names.join(", ")
            ));
        }
    }
    let model = filled(overrides.model.map(trim));
    let effort = filled(overrides.effort.map(trim));
    if model.is_none() && effort.is_none() {
        return None;
    }
    let (agent, source) = overrides.resolved_agent();
    // A task of its own, because the listing goes on when nobody waits for it any more. The next call finds
    // it finished.
    let listing = tokio::spawn(inventory.list(&config.cli_path_overrides));
    let agents = tokio::time::timeout(CAPABILITY_PROBE_TIMEOUT, listing).await;
    let agents = agents.ok()?.ok()?.ok()?;
    let capabilities = agents
        .into_iter()
        .find(|entry| entry.name == agent)?
        .capabilities?;
    let context = format!("for agent \"{agent}\" (resolved from {source})");
    if let Some(model) = model {
        if capabilities.supports_model_override == Some(false) {
            return Some(format!(
                "modelOverride \"{model}\" cannot be applied {context}: this agent's CLI accepts no model override flag. \
                Omit modelOverride, or set agentOverride to an agent that supports one. \
                Retrying this call unchanged will fail identically."
            ));
        }
        let listed = capabilities.models.iter().flatten();
        let discovered = config.discovered_models_by_agent.get(agent);
        let models: IndexSet<&String> = listed.chain(discovered.into_iter().flatten()).collect();
        let base_of = |model: &str| parse_model_id(model).base_id;
        let known: HashSet<String> = models.iter().map(|model| base_of(model).to_lowercase()).collect();
        let wanted = base_of(model);
        // `opus` follows the newest one, so no list names it.
        let is_floating = parse_model_family(&wanted).version.is_empty();
        if !known.is_empty() && !is_floating && !known.contains(&wanted.to_lowercase()) {
            let mut models: Vec<&str> = models.into_iter().map(String::as_str).collect();
            models.sort_by(|left, right| compare_units(left, right));
            return Some(format!(
                "modelOverride \"{model}\" is not a known model {context}. Valid values: {}. \
                Omit modelOverride to inherit column -> project -> agent default. \
                Retrying this call unchanged will fail identically.",
                models.join(", ")
            ));
        }
    }
    if let Some(effort) = effort {
        let levels = session_effort_levels(Some(&capabilities), model);
        let wanted = effort.to_lowercase();
        if !levels.is_empty() && !levels.iter().any(|level| level.to_lowercase() == wanted) {
            return Some(format!(
                "effortOverride \"{effort}\" is not valid {context}. Valid values: {}. \
                Omit effortOverride to inherit column -> project -> agent default. \
                Retrying this call unchanged will fail identically.",
                levels.join(", ")
            ));
        }
    }
    None
}
