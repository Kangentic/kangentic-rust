//! What an agent's own session-start hook says about the conversation it opened.

use kangentic_shared_types::{EventType, SessionStartReport};

use crate::js;

/// The report in one line of a session's event log, read by the agent's own `parse`.
#[must_use]
pub fn session_start_of_line(
    line: &str,
    parse: impl FnOnce(&str) -> Option<SessionStartReport>,
) -> Option<SessionStartReport> {
    let session_start = EventType::SessionStart.as_str();
    if !line.contains(session_start) {
        return None;
    }
    let record = js::parse_json(line)?;
    if record.get("type")?.as_str()? != session_start {
        return None;
    }
    parse(record.get("hookContext")?.as_str()?)
}
