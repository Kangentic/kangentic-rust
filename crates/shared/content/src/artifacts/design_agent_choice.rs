//! `src/shared/artifacts/design-agent-choice.ts`: which agent designs, and how much it may do unasked.

use kangentic_shared_types::{AgentPermissionEntry, ArtifactsConfig, OrUnknown, PermissionMode};
use serde::Serialize;

/// The mode the Design agent runs in unless Settings says otherwise. It never asks.
pub const DESIGN_AGENT_DEFAULT_PERMISSION: PermissionMode = PermissionMode::BypassPermissions;

/// What Settings holds for the Design agent. With no agent, the task's own agent designs.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentChoice {
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
}

#[must_use]
pub fn design_agent_choice(config: Option<&ArtifactsConfig>) -> DesignAgentChoice {
    let stored = config.and_then(|config| config.design_agent.clone());
    stored.map_or_else(DesignAgentChoice::default, |stored| DesignAgentChoice {
        agent: stored.agent.flatten(),
        model: stored.model.flatten(),
        effort: stored.effort.flatten(),
        permission_mode: stored.permission_mode.flatten(),
    })
}

/// The stored mode when the agent offers it, else [`DESIGN_AGENT_DEFAULT_PERMISSION`] when it offers that,
/// else the agent's own.
#[must_use]
pub fn design_agent_permission(
    stored: Option<&OrUnknown<PermissionMode>>,
    permissions: &[AgentPermissionEntry],
    agent_default: &OrUnknown<PermissionMode>,
) -> OrUnknown<PermissionMode> {
    let default = OrUnknown::Known(DESIGN_AGENT_DEFAULT_PERMISSION);
    let offered =
        |mode: &&OrUnknown<PermissionMode>| permissions.iter().any(|entry| entry.mode == **mode);
    let chosen = stored
        .filter(|mode| !mode.as_str().is_empty())
        .filter(offered)
        .or_else(|| Some(&default).filter(offered));
    chosen.unwrap_or(agent_default).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_the_choice() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "design-agent-choice") {
            case.assert_returns(&design_agent_choice(case.argument::<Option<_>>(0).as_ref()));
        }
    }

    #[test]
    fn picks_a_mode_the_agent_offers() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "design-agent-permission") {
            let stored: Option<OrUnknown<PermissionMode>> = case.argument(0);
            let permissions: Vec<AgentPermissionEntry> = case.argument(1);
            case.assert_returns(&design_agent_permission(
                stored.as_ref(),
                &permissions,
                &case.argument(2),
            ));
        }
    }
}
