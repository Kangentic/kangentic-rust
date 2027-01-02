//! Whether a status line that names another conversation may move the session to it.
//!
//! A hook confirms a move, and only a confirmed id is taken. A status that names an id no hook has
//! confirmed yet is held, and is handed back when the hook arrives after it.

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_shared_types::SessionUsage;
use serde::{Deserialize, Serialize};

/// How many ids are kept, confirmed or held, for one session.
const MAX_TRACKED_IDS: usize = 8;

/// What to do with a status that names another conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusIdVerdict {
    /// Move to it.
    Switch,
    /// Drop the status. The gate keeps its usage until a hook confirms the id.
    Hold,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct GateState {
    /// Oldest first.
    confirmed: Vec<String>,
    held: IndexMap<String, SessionUsage>,
}

/// One gate for all sessions.
#[derive(Debug, Default)]
pub struct ConversationSwitchGate {
    states: HashMap<String, GateState>,
}

impl ConversationSwitchGate {
    /// A hook says the session moved to `agent_session_id`. Gives back the status that was held for it.
    pub fn confirm(
        &mut self,
        session_id: &str,
        agent_session_id: &str,
        current_id: Option<&str>,
    ) -> Option<SessionUsage> {
        if current_id == Some(agent_session_id) {
            return None;
        }
        let state = self.states.entry(session_id.to_owned()).or_default();
        state.confirmed.retain(|id| id != agent_session_id);
        state.confirmed.push(agent_session_id.to_owned());
        if state.confirmed.len() > MAX_TRACKED_IDS {
            state.confirmed.remove(0);
        }
        state.held.shift_remove(agent_session_id)
    }

    /// A status names `reported_id`, which is not the session's current conversation.
    pub fn admit(
        &mut self,
        session_id: &str,
        reported_id: &str,
        usage: &SessionUsage,
    ) -> StatusIdVerdict {
        let state = self.states.entry(session_id.to_owned()).or_default();
        if state.confirmed.iter().any(|id| id == reported_id) {
            return StatusIdVerdict::Switch;
        }
        state.held.shift_remove(reported_id);
        state.held.insert(reported_id.to_owned(), usage.clone());
        if state.held.len() > MAX_TRACKED_IDS {
            state.held.shift_remove_index(0);
        }
        StatusIdVerdict::Hold
    }

    /// The session is on `agent_session_id` now. An id confirmed before it can no longer move the session.
    pub fn adopt(&mut self, session_id: &str, agent_session_id: &str) {
        let Some(state) = self.states.get_mut(session_id) else {
            return;
        };
        if let Some(index) = state.confirmed.iter().position(|id| id == agent_session_id) {
            state.confirmed.drain(..=index);
        }
        state.held.shift_remove(agent_session_id);
    }

    pub(crate) fn carried(&self, session_id: &str) -> Option<GateState> {
        self.states.get(session_id).cloned()
    }

    pub(crate) fn take_over(&mut self, session_id: &str, carried: GateState) {
        self.states.insert(session_id.to_owned(), carried);
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.states.remove(session_id);
    }
}
