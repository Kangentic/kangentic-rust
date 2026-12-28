//! What the desktop tells a phone without being asked, for what the phone subscribed to.

use serde::Serialize;
use serde_json::Value;

use super::payloads::{
    ActivityReason, ActivityState, SessionEvent, SessionUsage, TerminalDimensions,
    TranscriptEventPayload, parse_activity_reason, parse_session_event, parse_session_usage,
    parse_terminal_dimensions, parse_transcript_event_payload,
};
use crate::wire::payloads::SessionStatus;
use crate::wire::record::{Fields, PayloadError, named, record, text, texts};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ActivityEventPayload {
    Activity {
        state: ActivityState,
        reason: ActivityReason,
    },
    Usage {
        usage: SessionUsage,
    },
    Event {
        event: SessionEvent,
    },
    /// The agent asks, or its question is settled. `options` are the labels in the order of their keys.
    Permission {
        prompt_id: String,
        pending: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        options: Option<Vec<String>>,
    },
    SessionEnded {
        /// The desktop ended it on purpose.
        intentional: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        spawn_progress_label: Option<String>,
        /// The session that took its place.
        #[serde(skip_serializing_if = "Option::is_none")]
        successor_session_id: Option<String>,
    },
    Status {
        status: SessionStatus,
        resuming: bool,
        resumable: bool,
    },
    MessagePreview {
        text: String,
    },
}

/// # Errors
/// When a part is missing or bad, or the type is not known.
pub fn parse_activity_event_payload(payload: &Value) -> Result<ActivityEventPayload, PayloadError> {
    let payload = record(payload, "activity payload")?;
    let part = |field: &str| payload.get(field).unwrap_or(&Value::Null);
    Ok(match payload.get("type").and_then(Value::as_str) {
        Some("activity") => ActivityEventPayload::Activity {
            state: payload.required(
                "state",
                named(ActivityState::from_wire),
                "activity payload has an invalid \"state\"",
            )?,
            reason: payload.required(
                "reason",
                parse_activity_reason,
                "activity payload has an invalid \"reason\"",
            )?,
        },
        Some("usage") => ActivityEventPayload::Usage {
            usage: parse_session_usage(part("usage"))?,
        },
        Some("event") => ActivityEventPayload::Event {
            event: parse_session_event(part("event"))?,
        },
        Some("permission") => ActivityEventPayload::Permission {
            prompt_id: payload.required(
                "promptId",
                text,
                "permission payload is missing \"promptId\"",
            )?,
            pending: payload.required(
                "pending",
                Value::as_bool,
                "permission payload is missing \"pending\"",
            )?,
            options: payload.optional(
                "options",
                texts,
                "permission payload has an invalid \"options\"",
            )?,
        },
        Some("session-ended") => ActivityEventPayload::SessionEnded {
            intentional: payload.required(
                "intentional",
                Value::as_bool,
                "session-ended payload is missing \"intentional\"",
            )?,
            spawn_progress_label: payload.optional(
                "spawnProgressLabel",
                text,
                "session-ended payload has an invalid \"spawnProgressLabel\"",
            )?,
            successor_session_id: payload.optional(
                "successorSessionId",
                text,
                "session-ended payload has an invalid \"successorSessionId\"",
            )?,
        },
        Some("status") => ActivityEventPayload::Status {
            status: payload.required(
                "status",
                named(SessionStatus::from_wire),
                "status payload has an invalid \"status\"",
            )?,
            resuming: payload.required(
                "resuming",
                Value::as_bool,
                "status payload is missing \"resuming\"",
            )?,
            resumable: payload.required(
                "resumable",
                Value::as_bool,
                "status payload is missing \"resumable\"",
            )?,
        },
        Some("message-preview") => ActivityEventPayload::MessagePreview {
            text: payload.required("text", text, "message-preview payload is missing \"text\"")?,
        },
        _ => {
            return Err(PayloadError::new(
                "activity payload has an unknown \"type\"",
            ));
        }
    })
}

wire_enum! {
    BoardChange {
        TaskCreated = "task-created",
        TaskUpdated = "task-updated",
        TaskDeleted = "task-deleted",
        SwimlaneUpdated = "swimlane-updated",
        BacklogChanged = "backlog-changed",
        CommandTerminalsChanged = "command-terminals-changed",
        /// What this phone may do has changed.
        GrantChanged = "grant-changed",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardEventPayload {
    pub change: BoardChange,
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TerminalOutput {
    pub data: String,
}

/// What a diff event is about: one task's worktree, or the project's own folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum DiffSubject {
    Task { task_id: String },
    Project { project_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum BridgeEvent {
    Transcript {
        session_id: String,
        task_id: String,
        payload: TranscriptEventPayload,
    },
    Activity {
        session_id: String,
        task_id: String,
        payload: ActivityEventPayload,
        /// When it happened, in milliseconds since 1970.
        #[serde(skip_serializing_if = "Option::is_none")]
        at: Option<f64>,
    },
    Terminal {
        session_id: String,
        task_id: String,
        payload: TerminalOutput,
    },
    TerminalResize {
        session_id: String,
        task_id: String,
        payload: TerminalDimensions,
    },
    Board {
        project_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        task_id: Option<String>,
        payload: BoardEventPayload,
    },
    /// The files changed. It carries nothing, so the phone asks again.
    Diff {
        #[serde(flatten)]
        subject: DiffSubject,
        payload: (),
    },
}

/// A member that may be missing, or `None` when it is there and `read` refuses it.
fn if_present<T>(
    value: Option<&Value>,
    read: impl FnOnce(&Value) -> Option<T>,
) -> Option<Option<T>> {
    value.map_or(Some(None), |value| read(value).map(Some))
}

fn board_payload(payload: &Value) -> Option<BoardEventPayload> {
    let payload = payload.as_object()?;
    Some(BoardEventPayload {
        change: payload.lenient("change", named(BoardChange::from_wire))?,
        ids: payload.lenient("ids", texts)?,
    })
}

/// Reads an event whole, or `None` when any part of it is missing or bad.
///
/// [`decode_message`](crate::wire::framing::decode_message) checks less, so an event it lets through can
/// still fail here. The original only answers yes or no.
#[must_use]
pub fn parse_bridge_event(value: &Value) -> Option<BridgeEvent> {
    let event = value.as_object()?;
    let session = || {
        Some((
            event.lenient("sessionId", text)?,
            event.lenient("taskId", text)?,
        ))
    };
    let payload = event.get("payload").unwrap_or(&Value::Null);
    let task_id = || if_present(event.get("taskId"), text);
    let project_id = || if_present(event.get("projectId"), text);
    Some(match event.get("kind")?.as_str()? {
        "transcript" => {
            let (session_id, task_id) = session()?;
            let payload = parse_transcript_event_payload(payload).ok()?;
            BridgeEvent::Transcript {
                session_id,
                task_id,
                payload,
            }
        }
        "activity" => {
            let (session_id, task_id) = session()?;
            let at = if_present(event.get("at"), Value::as_f64)?;
            let payload = parse_activity_event_payload(payload).ok()?;
            BridgeEvent::Activity {
                session_id,
                task_id,
                payload,
                at,
            }
        }
        "terminal" => {
            let (session_id, task_id) = session()?;
            let data = payload.as_object()?.lenient("data", text)?;
            BridgeEvent::Terminal {
                session_id,
                task_id,
                payload: TerminalOutput { data },
            }
        }
        "terminal-resize" => {
            let (session_id, task_id) = session()?;
            let payload = parse_terminal_dimensions(payload).ok()?;
            BridgeEvent::TerminalResize {
                session_id,
                task_id,
                payload,
            }
        }
        "board" => BridgeEvent::Board {
            project_id: event.lenient("projectId", text)?,
            task_id: task_id()?,
            payload: board_payload(payload)?,
        },
        "diff" => {
            event.get("payload").filter(|payload| payload.is_null())?;
            let subject = match (task_id()?, project_id()?) {
                (Some(task_id), None) => DiffSubject::Task { task_id },
                (None, Some(project_id)) => DiffSubject::Project { project_id },
                _ => return None,
            };
            BridgeEvent::Diff {
                subject,
                payload: (),
            }
        }
        _ => return None,
    })
}
