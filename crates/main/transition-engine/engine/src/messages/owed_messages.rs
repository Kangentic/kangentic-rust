//! The messages a queued start still has to type at its agent, as its session's row keeps them.

use kangentic_shared_domain::js::trim;
use kangentic_shared_types::AutoCommandMode;
use serde_json::Value;

pub use kangentic_db_repositories::{OwedMessage, serialize_owed_messages};

/// The messages `stored` (a session's `owed_messages`) owes a task in this column. None once the task is in
/// another column, and an entry that is no message is left out.
#[must_use]
pub fn owed_messages_of(stored: Option<&str>, swimlane_id: &str) -> Vec<OwedMessage> {
    let parsed = stored
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| kangentic_remote_link::json::parse(raw.as_bytes()).ok());
    let Some(parsed) = parsed else {
        return Vec::new();
    };
    if parsed.get("swimlaneId").and_then(Value::as_str) != Some(swimlane_id) {
        return Vec::new();
    }
    let messages = parsed.get("messages").and_then(Value::as_array);
    messages
        .into_iter()
        .flatten()
        .filter_map(owed_message)
        .collect()
}

fn owed_message(value: &Value) -> Option<OwedMessage> {
    let message = value.get("message")?.as_str()?;
    if trim(message).is_empty() {
        return None;
    }
    let mode = match value.get("mode")?.as_str()? {
        "immediate" => AutoCommandMode::Immediate,
        "deferred" => AutoCommandMode::Deferred,
        _ => return None,
    };
    // A missing `runId` is fine. One that holds `null` is no message to the original.
    let run_id = match value.get("runId") {
        None => None,
        Some(run_id) => Some(run_id.as_str()?.to_owned()),
    };
    Some(OwedMessage {
        message: message.to_owned(),
        mode,
        run_id,
    })
}
