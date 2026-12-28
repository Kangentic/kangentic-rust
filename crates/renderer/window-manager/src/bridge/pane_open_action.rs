//! Whether a Browser pane an agent opens needs a window made for it. Nothing here shows or focuses one.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PaneOpenAction {
    /// There is a place for it, or none may be made.
    FlagOnly,
    /// It goes into a window that starts out hidden.
    MountParked,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneOpenFacts {
    /// The project of the task.
    pub project_id: String,
    /// The project whose board shows.
    pub current_project_id: Option<String>,
    /// Whether a window of the board has the task, hidden ones included.
    pub has_board_window: bool,
    /// Whether the pane has a window of its own.
    pub browser_popped_out: bool,
    /// Whether the Agent Monitor or the Workflows page shows the task.
    pub monitor_mounts_detail: bool,
}

#[must_use]
pub fn resolve_pane_open_action(facts: &PaneOpenFacts) -> PaneOpenAction {
    let is_on_board = facts.current_project_id.as_ref() == Some(&facts.project_id);
    let has_place =
        facts.has_board_window || facts.browser_popped_out || facts.monitor_mounts_detail;
    if is_on_board && !has_place {
        PaneOpenAction::MountParked
    } else {
        PaneOpenAction::FlagOnly
    }
}
