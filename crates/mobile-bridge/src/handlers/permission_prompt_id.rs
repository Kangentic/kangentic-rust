//! Names a question of an agent, so an answer that comes late reaches no other question.

use crate::phone_sessions::PhoneSessions;

#[must_use]
pub fn permission_prompt_id(session_id: &str, awaited_tool_id: &str) -> String {
    format!("{session_id}:{awaited_tool_id}")
}

/// The call the user has to allow. `None` too when the agent asks and does not say for what, because then no answer
/// can be told from another's.
#[must_use]
pub fn awaited_tool_id(sessions: &dyn PhoneSessions, session_id: &str) -> Option<String> {
    let prompt = sessions.open_prompt(session_id)?;
    prompt.awaited_tool_id.filter(|id| !id.is_empty())
}

/// The id of the question that is open now.
#[must_use]
pub fn open_prompt_id(sessions: &dyn PhoneSessions, session_id: &str) -> Option<String> {
    let awaited = awaited_tool_id(sessions, session_id)?;
    Some(permission_prompt_id(session_id, &awaited))
}
