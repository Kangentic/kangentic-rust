//! Asks the program of the project's agent for its version before the first card needs it.
//!
//! The first start of an agent after each launch asks it, as in the original, and waits for the answer. Asked once the
//! board can be used, that is over before anybody moves a card.

use std::path::Path;

use kangentic_agent_common::agent::agent_detector::DetectOptions;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_config::config::{ConfigManager, app_config};
use kangentic_shared_types::Project;

/// Starts to look, and returns at once. An agent on a host has its program there, so nobody looks here.
pub fn look(registry: &AgentRegistry, configs: &ConfigManager, project: &Project) {
    if project.remote.is_some() {
        return;
    }
    let Some(agent) = registry.get(&project.default_agent) else {
        return;
    };
    let config = app_config(&configs.effective_config(Some(Path::new(&project.path))));
    let chosen = config.agent.cli_paths.get(agent.name()).cloned().flatten();
    let options = DetectOptions {
        ahead: true,
        ..DetectOptions::default()
    };
    let looking = agent.detect(chosen.as_deref(), options);
    tokio::spawn(async move {
        if let Err(error) = looking.await {
            tracing::warn!("[start] could not look for the project's agent: {error}");
        }
    });
}
