//! Picks the Design agent of a new install, as its first project is added.

use async_trait::async_trait;
use kangentic_shared_types::{ArtifactsConfig, DesignAgentConfig};

use super::outside::Agents;
use kangentic_app_access::{PartError, Projects, Settings};

/// The host of a first project that is not on this computer.
#[async_trait]
pub trait HostPrograms: Send + Sync {
    /// Whether a program is installed there.
    async fn has(&self, program: &str) -> Result<bool, PartError>;
}

/// Whether anyone chose a Design agent, "none" included.
fn is_chosen(artifacts: Option<&ArtifactsConfig>) -> bool {
    artifacts.is_some_and(|artifacts| artifacts.design_agent.is_some())
}

/// `chooseFirstDesignAgent(dependencies, installedOnHost)`: the first agent that can publish an artifact and
/// is installed. Someone who had a project, or who chose already, keeps what they have.
///
/// # Errors
///
/// When the projects cannot be read.
pub async fn choose_first_design_agent(
    projects: &dyn Projects,
    settings: &dyn Settings,
    agents: &dyn Agents,
    host: Option<&dyn HostPrograms>,
) -> Result<(), PartError> {
    if projects.has_any()? {
        return Ok(());
    }
    let config = settings.load();
    if config.has_completed_first_run || is_chosen(config.artifacts.as_ref()) {
        return Ok(());
    }
    for name in agents.names() {
        let Some(agent) = agents
            .get(&name)
            .filter(|agent| agent.publishes_artifacts())
        else {
            continue;
        };
        let found = match (host, agent.remote_cli_name()) {
            (Some(host), Some(program)) => host.has(&program).await,
            (Some(_), None) => Ok(false),
            (None, _) => {
                let path = config.agent.cli_paths.get(&name).and_then(Option::as_deref);
                agent.is_installed(path).await
            }
        };
        // An agent that cannot be looked for is as good as not installed.
        if !matches!(found, Ok(true)) {
            continue;
        }
        // The owner may have chosen while the program was looked for.
        if !is_chosen(settings.load().artifacts.as_ref()) {
            settings.save_artifacts(ArtifactsConfig {
                design_agent: Some(DesignAgentConfig {
                    agent: Some(Some(name)),
                    ..DesignAgentConfig::default()
                }),
                ..ArtifactsConfig::default()
            });
        }
        return Ok(());
    }
    Ok(())
}
