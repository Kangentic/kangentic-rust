//! Permission modes.

use serde::{Deserialize, Serialize};

use crate::text_enum::string_enum;
use crate::{AgentDetectionInfo, OrUnknown};

string_enum! {
    pub enum PermissionMode {
        Default = "default",
        Plan = "plan",
        AcceptEdits = "acceptEdits",
        DontAsk = "dontAsk",
        BypassPermissions = "bypassPermissions",
        Auto = "auto",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentPermissionEntry {
    pub mode: OrUnknown<PermissionMode>,
    pub label: String,
}

/// The agent a new project starts with. The database has the same default.
pub const DEFAULT_AGENT: &str = "claude";

/// The mode used before the agent list has loaded, and for an agent that is not in it.
pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;

/// The modes shown before the agent list has loaded, with their labels.
pub const DEFAULT_PERMISSIONS: [(PermissionMode, &str); 6] = [
    (PermissionMode::Plan, "Plan (Read-Only)"),
    (PermissionMode::DontAsk, "Don't Ask (Deny Unless Allowed)"),
    (PermissionMode::Default, "Default (Allowlist)"),
    (PermissionMode::AcceptEdits, "Accept Edits"),
    (PermissionMode::Auto, "Auto (Classifier)"),
    (PermissionMode::BypassPermissions, "Bypass (Unsafe)"),
];

/// [`DEFAULT_PERMISSIONS`] as the list an agent reports.
#[must_use]
pub fn default_permissions() -> Vec<AgentPermissionEntry> {
    DEFAULT_PERMISSIONS
        .into_iter()
        .map(|(mode, label)| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        })
        .collect()
}

/// The label of a mode. A mode the list lacks has its general name, and one nobody knows is its own label.
#[must_use]
pub fn permission_label<'a>(permissions: &'a [AgentPermissionEntry], mode: &'a str) -> &'a str {
    let listed = permissions.iter().find(|entry| entry.mode.as_str() == mode);
    let general = || {
        DEFAULT_PERMISSIONS
            .iter()
            .find(|(known, _)| known.as_str() == mode)
    };
    listed
        .map(|entry| entry.label.as_str())
        .or_else(|| general().map(|(_, label)| *label))
        .unwrap_or(mode)
}

fn agent<'a>(agents: &'a [AgentDetectionInfo], name: &str) -> Option<&'a AgentDetectionInfo> {
    agents.iter().find(|agent| agent.name == name)
}

/// The mode an agent starts in.
#[must_use]
pub fn agent_default_permission(
    agents: &[AgentDetectionInfo],
    name: &str,
) -> OrUnknown<PermissionMode> {
    agent(agents, name).map_or(DEFAULT_PERMISSION.into(), |agent| {
        agent.default_permission.clone()
    })
}

/// The mode to use after a switch to another agent: the current one when that agent has it, else the one
/// the agent starts in.
#[must_use]
pub fn resolve_permission_for_agent(
    agents: &[AgentDetectionInfo],
    name: &str,
    current: &OrUnknown<PermissionMode>,
) -> OrUnknown<PermissionMode> {
    match agent(agents, name) {
        None => DEFAULT_PERMISSION.into(),
        Some(agent) if agent.permissions.iter().any(|entry| entry.mode == *current) => {
            current.clone()
        }
        Some(agent) => agent.default_permission.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_same_defaults() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "permission-defaults") {
            case.assert_returns(&(DEFAULT_AGENT, DEFAULT_PERMISSION, default_permissions()));
        }
    }

    #[test]
    fn labels_a_mode() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "get-permission-label") {
            let permissions: Vec<AgentPermissionEntry> = case.argument(0);
            case.assert_returns(&permission_label(&permissions, &case.argument::<String>(1)));
        }
    }

    #[test]
    fn finds_an_agents_default() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "get-agent-default-permission") {
            let agents: Vec<AgentDetectionInfo> = case.argument(0);
            case.assert_returns(&agent_default_permission(
                &agents,
                &case.argument::<String>(1),
            ));
        }
    }

    #[test]
    fn keeps_a_mode_the_new_agent_has() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "resolve-permission-for-agent") {
            let agents: Vec<AgentDetectionInfo> = case.argument(0);
            let name: String = case.argument(1);
            case.assert_returns(&resolve_permission_for_agent(
                &agents,
                &name,
                &case.argument(2),
            ));
        }
    }
}
