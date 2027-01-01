//! Whether the bottom terminal panel is held closed, and why.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelSessionCounts {
    /// The sessions the panel could show: running ones of this project.
    pub active_session_count: usize,
    /// How many of those still have a tab. A task window shows the terminals of the others.
    pub visible_session_count: usize,
}

impl PanelSessionCounts {
    /// Whether there are sessions and none has a tab. The panel then draws nothing at all.
    #[must_use]
    pub const fn is_every_session_detached(self) -> bool {
        self.active_session_count > 0 && self.visible_session_count == 0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForceCollapseInput {
    #[serde(flatten)]
    pub counts: PanelSessionCounts,
    /// The project the user switched to, while its task windows are still coming back.
    pub pending_detail_windows_project_id: Option<String>,
    /// The project on the screen. A switch to another one no longer counts.
    pub current_project_id: Option<String>,
}

/// Why the panel is held closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalForceCollapse {
    EverySessionDetached,
    NoSessions,
    DetailWindowsRestoring,
}

impl TerminalForceCollapse {
    /// Whether the panel takes no height at all, because it has nothing to draw. While windows come back it
    /// keeps its strip, as it does when the user closed it.
    #[must_use]
    pub const fn takes_no_height(self) -> bool {
        matches!(self, Self::EverySessionDetached | Self::NoSessions)
    }
}

/// Why the panel should be closed now, or `None` when nothing holds it.
#[must_use]
pub fn resolve_terminal_force_collapse(
    input: &ForceCollapseInput,
) -> Option<TerminalForceCollapse> {
    let current = input.current_project_id.as_ref();
    if input.counts.is_every_session_detached() {
        Some(TerminalForceCollapse::EverySessionDetached)
    } else if input.counts.active_session_count == 0 && current.is_some() {
        Some(TerminalForceCollapse::NoSessions)
    } else if current.is_some() && input.pending_detail_windows_project_id.as_ref() == current {
        Some(TerminalForceCollapse::DetailWindowsRestoring)
    } else {
        None
    }
}
