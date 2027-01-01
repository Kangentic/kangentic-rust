//! The effort each workflow agent's session started with: `workflow-agent-effort.ts`.

use std::cell::RefCell;
use std::collections::HashMap;

/// The efforts of the sessions that run, by session id. The app has one.
#[derive(Debug, Default)]
pub struct AgentEfforts(RefCell<HashMap<String, Option<String>>>);

impl AgentEfforts {
    pub fn record(&self, session_id: &str, effort: Option<&str>) {
        self.0
            .borrow_mut()
            .insert(session_id.to_owned(), effort.map(str::to_owned));
    }

    /// `None` for a session that started with none, and for one that is not known.
    #[must_use]
    pub fn get(&self, session_id: &str) -> Option<String> {
        self.0.borrow().get(session_id).cloned().flatten()
    }

    pub fn forget(&self, session_id: &str) {
        self.0.borrow_mut().remove(session_id);
    }
}
