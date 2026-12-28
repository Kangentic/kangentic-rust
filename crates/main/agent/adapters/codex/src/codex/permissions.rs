//! `permissions.ts`: Codex's permission modes, by the names Codex gives them.

use kangentic_shared_types::{AgentPermissionEntry, PermissionMode};

/// Codex's flag for its automatic reviewer. A Codex whose help does not list it has no such mode.
pub const APPROVE_FOR_ME_FLAG: &str = "--approve-for-me";

/// `codexPermissions(approveForMe)`
#[must_use]
pub fn codex_permissions(approve_for_me: bool) -> Vec<AgentPermissionEntry> {
    [
        (PermissionMode::Plan, "Read Only"),
        (PermissionMode::DontAsk, "Read Only, Never Ask"),
        (PermissionMode::Default, "Ask for approval"),
        (PermissionMode::Auto, "Approve for me"),
        (PermissionMode::AcceptEdits, "Workspace Write, Never Ask"),
        (PermissionMode::BypassPermissions, "Full Access"),
    ]
    .into_iter()
    .filter(|(mode, _)| approve_for_me || *mode != PermissionMode::Auto)
    .map(|(mode, label)| AgentPermissionEntry {
        mode: mode.into(),
        label: label.to_owned(),
    })
    .collect()
}
