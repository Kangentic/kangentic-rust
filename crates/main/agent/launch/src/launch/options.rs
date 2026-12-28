//! The switches an agent offers for its launch.

use indexmap::IndexMap;
use kangentic_shared_types::AgentLaunchOptionInfo;

/// Each option of the agent with the user's choice, or its default. `None` for an agent that offers none.
#[must_use]
pub fn resolve_launch_options(
    agent_name: &str,
    options: &[AgentLaunchOptionInfo],
    configured: &IndexMap<String, IndexMap<String, bool>>,
) -> Option<IndexMap<String, bool>> {
    let stored = configured.get(agent_name);
    let choice = |option: &AgentLaunchOptionInfo| {
        let chosen = stored.and_then(|stored| stored.get(&option.id)).copied();
        (option.id.clone(), chosen.unwrap_or(option.default))
    };
    (!options.is_empty()).then(|| options.iter().map(choice).collect())
}
