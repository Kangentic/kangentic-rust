//! The JSON a session's row keeps about its turns and messages: where its open turn began, whose turn it goes
//! on with, and which messages it still has to be sent.

use kangentic_shared_types::{AutoCommandMode, Number, SuspendedBy};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::js::{is_time, parse_json};

/// Where a turn began in the agent's own record of the conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredTurnPosition {
    pub agent_session_id: String,
    pub byte_offset: Number,
    pub started_at: String,
    /// The turn is the first of its conversation, so it began before the agent had a record to point into.
    #[serde(default, skip_serializing_if = "is_false")]
    pub opens_conversation: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// The owner's turn that a session goes on with, which began in an earlier session.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CarriedOwnerTurn {
    #[serde(flatten)]
    pub position: StoredTurnPosition,
    /// The sessions the turn went through, oldest first.
    pub record_ids: Vec<String>,
}

/// Reads a stored turn position. `None` for a text that is not one.
#[must_use]
pub fn parse_stored_turn_position(raw: Option<&str>) -> Option<StoredTurnPosition> {
    position_from(&stored_object(raw)?)
}

/// Reads a stored turn of the owner. `None` for a text that is not one.
#[must_use]
pub fn parse_carried_owner_turn(raw: Option<&str>) -> Option<CarriedOwnerTurn> {
    let candidate = stored_object(raw)?;
    let position = position_from(&candidate)?;
    let record_ids: Option<Vec<String>> = candidate
        .get("recordIds")?
        .as_array()?
        .iter()
        .map(|id| non_empty_text(Some(id)))
        .collect();
    let record_ids = record_ids.filter(|ids| !ids.is_empty())?;
    Some(CarriedOwnerTurn {
        position,
        record_ids,
    })
}

fn stored_object(raw: Option<&str>) -> Option<Map<String, Value>> {
    match parse_json(raw?) {
        Ok(Value::Object(members)) => Some(members),
        _ => None,
    }
}

fn non_empty_text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    (!text.is_empty()).then(|| text.to_owned())
}

fn position_from(candidate: &Map<String, Value>) -> Option<StoredTurnPosition> {
    let agent_session_id = non_empty_text(candidate.get("agentSessionId"))?;
    let byte_offset = candidate.get("byteOffset")?.as_f64()?;
    if byte_offset.fract() != 0.0 || byte_offset < 0.0 {
        return None;
    }
    let started_at = candidate
        .get("startedAt")?
        .as_str()
        .filter(|time| is_time(time))?;
    let opens_conversation = candidate.get("opensConversation") == Some(&Value::Bool(true));
    if opens_conversation && byte_offset != 0.0 {
        return None;
    }
    Some(StoredTurnPosition {
        agent_session_id,
        byte_offset: Number::new(byte_offset),
        started_at: started_at.to_owned(),
        opens_conversation,
    })
}

/// A message a session is sent once it runs.
///
/// This, [`serialize_owed_messages`] and [`HELD_PAUSE_SOURCES`] are in `src/main/transition-engine/`, which
/// `transition-engine` owns. That crate uses this one, so they can only be here, and it takes them from here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwedMessage {
    pub message: String,
    pub mode: AutoCommandMode,
    /// The automation run that sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

/// The text the `owed_messages` column keeps: the messages, and the column of the board they belong to.
///
/// # Errors
/// Never for these types. The error is that of the JSON writer.
pub fn serialize_owed_messages(
    swimlane_id: &str,
    messages: &[OwedMessage],
) -> serde_json::Result<String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Stored<'a> {
        swimlane_id: &'a str,
        messages: &'a [OwedMessage],
    }
    serde_json::to_string(&Stored {
        swimlane_id,
        messages,
    })
}

/// The pauses that hold a task until someone resumes it. A pause by the app itself does not.
pub const HELD_PAUSE_SOURCES: [SuspendedBy; 3] =
    [SuspendedBy::User, SuspendedBy::Auto, SuspendedBy::LowMemory];
