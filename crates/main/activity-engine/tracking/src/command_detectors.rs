//! Watches an agent's shell calls for one that opened a pull request, and for one that pushed a branch.

use std::collections::{HashMap, HashSet};

use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentTool, EventType, SessionEvent};
use serde::{Deserialize, Serialize};

/// Reads a shell command. The pull request adapters and the git code know how.
pub trait CommandReader {
    /// Whether the command opens a pull request, for any provider (`matchesPRCommand`).
    fn opens_pull_request(&self, command: &str) -> bool;

    /// The branch the command pushes (`parsePushedBranch`).
    fn pushed_branch(&self, command: &str, possibly_truncated: bool) -> Option<String>;

    /// How many UTF-16 units of a command a hook passes on (`HOOK_DETAIL_CAP`).
    fn hook_detail_cap(&self) -> usize;
}

fn is_bash(event: &SessionEvent, event_type: EventType) -> bool {
    event.r#type == event_type && event.tool.as_deref() == Some(AgentTool::Bash.as_str())
}

/// The command a shell call starts with, when the hook passed one on.
fn started_command(event: &SessionEvent) -> Option<&str> {
    let command = event
        .detail
        .as_deref()
        .filter(|command| !command.is_empty())?;
    is_bash(event, EventType::ToolStart).then_some(command)
}

/// Says when a command that opens a pull request has ended.
#[derive(Debug, Default)]
pub struct PrCommandDetector {
    pending: HashSet<String>,
}

impl PrCommandDetector {
    /// Whether this event ends such a command, so its output may name a pull request.
    pub fn detect(
        &mut self,
        session_id: &str,
        event: &SessionEvent,
        commands: &dyn CommandReader,
    ) -> bool {
        if started_command(event).is_some_and(|command| commands.opens_pull_request(command)) {
            self.pending.insert(session_id.to_owned());
            return false;
        }
        is_bash(event, EventType::ToolEnd) && self.pending.remove(session_id)
    }

    #[must_use]
    pub fn has_pending(&self, session_id: &str) -> bool {
        self.pending.contains(session_id)
    }

    /// Such a command runs already.
    pub(crate) fn take_over(&mut self, session_id: &str) {
        self.pending.insert(session_id.to_owned());
    }

    pub fn clear_pending(&mut self, session_id: &str) {
        self.pending.remove(session_id);
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.pending.remove(session_id);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PendingPush {
    tool_id: Option<String>,
    branch: String,
}

/// Says which branch a push that ended had pushed.
#[derive(Debug, Default)]
pub struct PushCommandDetector {
    pending: HashMap<String, PendingPush>,
}

impl PushCommandDetector {
    /// The branch this event's end finished pushing.
    pub fn detect(
        &mut self,
        session_id: &str,
        event: &SessionEvent,
        commands: &dyn CommandReader,
    ) -> Option<String> {
        if let Some(command) = started_command(event) {
            let possibly_truncated = js::length(command) >= commands.hook_detail_cap();
            let branch = commands
                .pushed_branch(command, possibly_truncated)
                .filter(|branch| !branch.is_empty());
            if let Some(branch) = branch {
                let tool_id = event.tool_id.clone();
                self.pending
                    .insert(session_id.to_owned(), PendingPush { tool_id, branch });
            }
            return None;
        }
        if event.r#type == EventType::Interrupted {
            self.pending.remove(session_id);
            return None;
        }
        if !is_bash(event, EventType::ToolEnd) {
            return None;
        }
        let named = |id: &Option<String>| id.clone().filter(|id| !id.is_empty());
        let started = named(&self.pending.get(session_id)?.tool_id);
        let ended = named(&event.tool_id);
        if started.is_some() && ended.is_some() && started != ended {
            return None;
        }
        self.take_pending(session_id)
    }

    #[must_use]
    pub fn has_pending(&self, session_id: &str) -> bool {
        self.pending.contains_key(session_id)
    }

    pub(crate) fn carried(&self, session_id: &str) -> Option<PendingPush> {
        self.pending.get(session_id).cloned()
    }

    pub(crate) fn take_over(&mut self, session_id: &str, carried: PendingPush) {
        self.pending.insert(session_id.to_owned(), carried);
    }

    /// The branch of a push whose end has not been seen, which is then forgotten.
    pub fn take_pending(&mut self, session_id: &str) -> Option<String> {
        self.pending.remove(session_id).map(|push| push.branch)
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.pending.remove(session_id);
    }
}
