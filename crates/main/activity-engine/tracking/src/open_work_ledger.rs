//! What each session has under way, by name: tool calls, background shells and subagents.

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_shared_domain::agent::named_shell_id_of;
use kangentic_shared_types::{EventType, Number, SessionEvent};
use serde::{Deserialize, Serialize};

use crate::events::{is_permission_idle, named_tool};

/// A shell that ends by itself at a known time is asked about this long after that time.
pub const HOLDER_EXPIRY_GRACE_MS: f64 = 60_000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenToolCall {
    pub id: Option<String>,
    pub tool: String,
    pub since: Number,
    pub command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenBackgroundShell {
    pub id: String,
    pub command: Option<String>,
    /// When this computer read its start, by its own clock.
    pub since: Number,
    /// When it ends by itself, by the same clock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenSubagent {
    pub id: String,
    pub r#type: Option<String>,
    pub since: Number,
}

/// A copy of what a session has under way.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenWork {
    pub tool_calls: Vec<OpenToolCall>,
    pub background_shells: Vec<OpenBackgroundShell>,
    pub background_subagents: Vec<OpenSubagent>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct SessionLedger {
    tool_calls: Vec<OpenToolCall>,
    shells: IndexMap<String, OpenBackgroundShell>,
    subagents: IndexMap<String, OpenSubagent>,
    /// The command of a launch whose shell has no id yet.
    pending_launch_command: Option<String>,
    /// The commands of calls that moved to the background, by the id of the shell each became.
    moved_call_commands: HashMap<String, String>,
    last_turn_end_at: Option<Number>,
}

impl SessionLedger {
    fn close_call(&mut self, tool_id: Option<&str>, tool: Option<&str>) {
        if tool_id.is_some_and(|tool_id| self.close_call_by_id(tool_id).is_some()) {
            return;
        }
        let Some(tool) = tool else {
            return;
        };
        if let Some(index) = self.tool_calls.iter().rposition(|call| call.tool == tool) {
            self.tool_calls.remove(index);
        }
    }

    fn close_call_by_id(&mut self, tool_id: &str) -> Option<OpenToolCall> {
        let index = self
            .tool_calls
            .iter()
            .position(|call| call.id.as_deref() == Some(tool_id))?;
        Some(self.tool_calls.remove(index))
    }
}

fn not_empty(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.is_empty())
}

/// One ledger for all sessions.
#[derive(Debug, Default)]
pub struct OpenWorkLedger {
    sessions: HashMap<String, SessionLedger>,
}

impl OpenWorkLedger {
    fn ledger(&mut self, session_id: &str) -> &mut SessionLedger {
        self.sessions.entry(session_id.to_owned()).or_default()
    }

    pub fn observe(&mut self, session_id: &str, event: &SessionEvent) {
        let ledger = self.ledger(session_id);
        let tool_id = event.tool_id.as_deref();
        let detail = not_empty(event.detail.as_ref());
        let subagent_id = not_empty(event.subagent_id.as_ref());
        match event.r#type.known() {
            Some(EventType::ToolStart) => {
                if let Some(tool) = named_tool(event) {
                    ledger.tool_calls.push(OpenToolCall {
                        id: event.tool_id.clone(),
                        tool: tool.to_owned(),
                        since: event.ts,
                        command: detail.cloned(),
                    });
                }
            }
            Some(EventType::ToolEnd) => ledger.close_call(tool_id, named_tool(event)),
            Some(EventType::BackgroundShellStart) => {
                let moved = tool_id.and_then(|tool_id| ledger.close_call_by_id(tool_id));
                if let Some(shell_id) = named_shell_id_of(event) {
                    if let Some(command) = moved.and_then(|call| call.command) {
                        ledger.moved_call_commands.insert(shell_id.clone(), command);
                    }
                } else if let Some(command) = detail {
                    ledger.pending_launch_command = Some(command.clone());
                }
            }
            Some(EventType::BackgroundShellEnd) => {
                if let Some(shell_id) = detail {
                    ledger.shells.shift_remove(shell_id);
                }
            }
            Some(EventType::SubagentStart) => {
                if let Some(id) = subagent_id {
                    let subagent = OpenSubagent {
                        id: id.clone(),
                        r#type: event.detail.clone(),
                        since: event.ts,
                    };
                    ledger.subagents.insert(id.clone(), subagent);
                }
            }
            Some(EventType::SubagentStop) => {
                // An empty text is the stop of the agent's own inner loop, and no subagent ended.
                if let (Some(id), false) = (subagent_id, event.detail.as_deref() == Some("")) {
                    ledger.subagents.shift_remove(id);
                }
            }
            Some(EventType::Interrupted | EventType::TurnFailed) => {
                ledger.tool_calls.clear();
                ledger.subagents.clear();
            }
            Some(EventType::Idle) => {
                if !is_permission_idle(event) && subagent_id.is_none() {
                    ledger.tool_calls.clear();
                    ledger.last_turn_end_at = Some(event.ts);
                }
            }
            Some(EventType::SessionEnd) => self.forget(session_id),
            _ => {}
        }
    }

    /// The user stopped the turn.
    pub fn note_interrupted(&mut self, session_id: &str) {
        if let Some(ledger) = self.sessions.get_mut(session_id) {
            ledger.tool_calls.clear();
            ledger.subagents.clear();
        }
    }

    /// The engine counts a shell as work. A shell that is already open keeps its start. `at` is the time of this
    /// computer, and never that of the event: another computer's clock can be minutes off.
    pub fn note_holding_shell(
        &mut self,
        session_id: &str,
        shell_id: &str,
        at: f64,
        expires_after_ms: Option<f64>,
    ) {
        let ledger = self.ledger(session_id);
        let expires_at = expires_after_ms
            .filter(|after| after.is_finite() && *after > 0.0)
            .map(|after| Number::new(at + after));
        if let Some(open) = ledger.shells.get_mut(shell_id) {
            let still_open = open
                .expires_at
                .is_none_or(|expires_at| expires_at.get() + HOLDER_EXPIRY_GRACE_MS > at);
            if still_open {
                if let (Some(open_until), Some(expires_at)) = (&mut open.expires_at, expires_at)
                    && expires_at > *open_until
                {
                    *open_until = expires_at;
                }
                return;
            }
        }
        let command = match ledger.moved_call_commands.remove(shell_id) {
            Some(moved) => Some(moved),
            None => ledger.pending_launch_command.take(),
        };
        let shell = OpenBackgroundShell {
            id: shell_id.to_owned(),
            command,
            since: at.into(),
            expires_at,
        };
        ledger.shells.insert(shell_id.to_owned(), shell);
    }

    pub fn close_shells<'id>(
        &mut self,
        session_id: &str,
        shell_ids: impl IntoIterator<Item = &'id str>,
    ) {
        let Some(ledger) = self.sessions.get_mut(session_id) else {
            return;
        };
        for shell_id in shell_ids {
            ledger.shells.shift_remove(shell_id);
            ledger.moved_call_commands.remove(shell_id);
        }
    }

    /// The shells whose own time is up.
    #[must_use]
    pub fn expired_shell_ids(&self, session_id: &str, now: f64) -> Vec<String> {
        let shells = self
            .sessions
            .get(session_id)
            .into_iter()
            .flat_map(|ledger| ledger.shells.values());
        shells
            .filter(|shell| shell.expires_at.is_some_and(|expires_at| expires_at <= now))
            .map(|shell| shell.id.clone())
            .collect()
    }

    /// The session could not be heard from until `now`, so no limit ran out before that. Called again and again
    /// in that time, it leaves each shell its whole grace afterwards.
    pub fn defer_expiry(&mut self, session_id: &str, now: f64) {
        let ledger = self.sessions.get_mut(session_id);
        for shell in ledger.into_iter().flat_map(|it| it.shells.values_mut()) {
            if let Some(expires_at) = &mut shell.expires_at
                && *expires_at < now
            {
                *expires_at = now.into();
            }
        }
    }

    pub fn close_tool_call_by_id(&mut self, session_id: &str, tool_id: &str) {
        if let Some(ledger) = self.sessions.get_mut(session_id) {
            ledger.close_call_by_id(tool_id);
        }
    }

    /// A subagent counts once a turn ended while it ran, because until then the turn waits for it.
    #[must_use]
    pub fn get(&self, session_id: &str) -> OpenWork {
        let Some(ledger) = self.sessions.get(session_id) else {
            return OpenWork::default();
        };
        let ran_past_the_turn = |subagent: &&OpenSubagent| {
            ledger
                .last_turn_end_at
                .is_some_and(|end| subagent.since <= end)
        };
        OpenWork {
            tool_calls: ledger.tool_calls.clone(),
            background_shells: ledger.shells.values().cloned().collect(),
            background_subagents: ledger
                .subagents
                .values()
                .filter(ran_past_the_turn)
                .cloned()
                .collect(),
        }
    }

    pub(crate) fn carried(&self, session_id: &str) -> Option<SessionLedger> {
        self.sessions.get(session_id).cloned()
    }

    pub(crate) fn take_over(&mut self, session_id: &str, carried: SessionLedger) {
        self.sessions.insert(session_id.to_owned(), carried);
    }

    pub fn forget(&mut self, session_id: &str) {
        self.sessions.remove(session_id);
    }
}
