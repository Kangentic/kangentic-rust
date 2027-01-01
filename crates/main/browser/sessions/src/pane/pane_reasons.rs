//! Why each owner's agent last opened its pane, in the agent's own words.
//!
//! Kept by owner, because a page is forgotten on every remount while the reason belongs to the owner's one
//! surface.

use std::collections::HashMap;
use std::sync::Mutex;

use kangentic_shared_domain::js;
use kangentic_shared_types::BrowserPaneOpenPurpose;

use crate::registry::PaneRegistry;
use crate::registry::guest_stores::GuestId;
use crate::sync::lock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserPaneReason {
    pub purpose: BrowserPaneOpenPurpose,
    pub reason: String,
    /// The agent session that gave it, whose end clears it.
    pub session_id: Option<String>,
}

#[derive(Debug, Default)]
pub struct PaneReasons {
    by_owner: Mutex<HashMap<String, BrowserPaneReason>>,
}

/// One line: each run of white space becomes one space.
fn one_line(text: &str) -> String {
    let words: Vec<&str> = text
        .split(js::is_space)
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

impl PaneReasons {
    pub fn set(&self, owner: &str, value: BrowserPaneReason) {
        let value = BrowserPaneReason {
            reason: one_line(&value.reason),
            ..value
        };
        lock(&self.by_owner).insert(owner.to_owned(), value);
    }

    #[must_use]
    pub fn get(&self, owner: &str) -> Option<BrowserPaneReason> {
        lock(&self.by_owner).get(owner).cloned()
    }

    pub fn clear(&self, owner: &str) {
        lock(&self.by_owner).remove(owner);
    }

    /// What a pane's "Agent is driving" mark says instead when a burst on this page begins. Nothing when one ends,
    /// because the mark keeps its words while it fades.
    #[must_use]
    pub fn agent_input_reason(
        &self,
        registry: &PaneRegistry,
        guest: GuestId,
        is_active: bool,
    ) -> Option<String> {
        let owner = is_active.then(|| registry.owner_key_of(guest))??;
        Some(self.get(&owner)?.reason)
    }

    /// The session ended.
    pub fn clear_for_session(&self, session_id: &str) {
        lock(&self.by_owner).retain(|_, value| value.session_id.as_deref() != Some(session_id));
    }
}
