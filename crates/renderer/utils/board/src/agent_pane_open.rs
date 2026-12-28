//! What the app does when an agent opens a Browser pane.

use kangentic_shared_types::BrowserPaneOpenPurpose;

/// Which tasks show their Browser pane (`useSessionStore`).
pub trait BrowserPanes {
    fn is_browser_open(&self, owner_key: &str) -> bool;
    /// `hold` keeps a closed pane alive out of sight.
    fn set_browser_open(&self, owner_key: &str, open: bool, hold: bool);
}

/// Shows the pane, or keeps it out of sight when the agent opened it for its own work. A pane
/// the user can see stays as it is.
pub fn apply_agent_pane_open(
    owner_key: &str,
    purpose: Option<BrowserPaneOpenPurpose>,
    panes: &dyn BrowserPanes,
) {
    if purpose != Some(BrowserPaneOpenPurpose::OwnWork) {
        panes.set_browser_open(owner_key, true, false);
    } else if !panes.is_browser_open(owner_key) {
        panes.set_browser_open(owner_key, false, true);
    }
}
