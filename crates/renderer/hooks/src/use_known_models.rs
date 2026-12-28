//! What is known of an agent's models: from the agent itself, and from the sessions that ran.

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::compare_text;
use kangentic_shared_domain::agent::has_model_id_shape;
use kangentic_shared_types::{AgentCapabilities, AgentDetectionInfo, ModelAliasOption, Number};
use kangentic_ui_stores::Store;
use kangentic_ui_stores::config::ConfigState;

use crate::reactive::use_store;

/// The agent in the list, when a name is given.
pub(crate) fn listed_agent<'a>(
    agents: &'a [AgentDetectionInfo],
    agent: Option<&str>,
) -> Option<&'a AgentDetectionInfo> {
    let agent = agent.filter(|agent| !agent.is_empty())?;
    agents.iter().find(|entry| entry.name == agent)
}

fn capabilities<'a>(state: &'a ConfigState, agent: Option<&str>) -> Option<&'a AgentCapabilities> {
    listed_agent(&state.agent_list, agent)?
        .capabilities
        .as_ref()
}

/// The models of both lists, each once, in the order of their names. What has a space in it is a name to show
/// and no model.
#[must_use]
pub fn union_known_models(
    capability_models: Option<&[String]>,
    discovered_models: Option<&[String]>,
) -> Vec<String> {
    let lists = [capability_models, discovered_models];
    let union: IndexSet<&String> = lists.into_iter().flatten().flatten().collect();
    let models = union.into_iter().filter(|model| has_model_id_shape(model));
    let mut models: Vec<String> = models.cloned().collect();
    models.sort_by(|first, second| compare_text(first, second));
    models
}

#[must_use]
pub fn known_models(state: &ConfigState, agent: Option<&str>) -> Vec<String> {
    let Some(name) = agent.filter(|agent| !agent.is_empty()) else {
        return Vec::new();
    };
    let of_agent = capabilities(state, agent).and_then(|known| known.models.as_deref());
    let discovered = state.config.discovered_models_by_agent.get(name);
    union_known_models(of_agent, discovered.map(Vec::as_slice))
}

/// The names that stand for the newest model of a family.
#[must_use]
pub fn model_aliases(state: &ConfigState, agent: Option<&str>) -> Vec<ModelAliasOption> {
    let aliases = capabilities(state, agent).and_then(|known| known.model_aliases.clone());
    aliases.unwrap_or_default()
}

#[must_use]
pub fn model_display_names(state: &ConfigState, agent: Option<&str>) -> IndexMap<String, String> {
    let names = capabilities(state, agent).and_then(|known| known.model_display_names.clone());
    names.unwrap_or_default()
}

/// How many tokens each model takes, as far as a session said it.
#[must_use]
pub fn model_context_windows(state: &ConfigState, agent: Option<&str>) -> IndexMap<String, Number> {
    let name = agent.filter(|agent| !agent.is_empty());
    let windows = name.and_then(|name| state.config.discovered_context_windows_by_agent.get(name));
    windows.cloned().unwrap_or_default()
}

fn use_config_of_agent<T: Clone + PartialEq + 'static>(
    config: &Store<ConfigState>,
    agent: Option<&str>,
    read: fn(&ConfigState, Option<&str>) -> T,
) -> T {
    let agent = agent.map(str::to_owned);
    use_store(config, move |state| read(state, agent.as_deref()))
}

/// `useKnownModels`
#[must_use]
pub fn use_known_models(config: &Store<ConfigState>, agent: Option<&str>) -> Vec<String> {
    use_config_of_agent(config, agent, known_models)
}

/// `useModelAliases`
#[must_use]
pub fn use_model_aliases(
    config: &Store<ConfigState>,
    agent: Option<&str>,
) -> Vec<ModelAliasOption> {
    use_config_of_agent(config, agent, model_aliases)
}

/// `useModelDisplayNames`
#[must_use]
pub fn use_model_display_names(
    config: &Store<ConfigState>,
    agent: Option<&str>,
) -> IndexMap<String, String> {
    use_config_of_agent(config, agent, model_display_names)
}

/// `useModelContextWindows`
#[must_use]
pub fn use_model_context_windows(
    config: &Store<ConfigState>,
    agent: Option<&str>,
) -> IndexMap<String, Number> {
    use_config_of_agent(config, agent, model_context_windows)
}
