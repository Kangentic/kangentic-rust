//! The four messages the two sides send each other.

use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

use crate::capabilities::verbs::CapabilityVerb;
use crate::events::event::BridgeEvent;

wire_enum! {
    /// Why a request was refused, for the phone to act on. Its `error` is the text to show.
    CapabilityErrorCode {
        /// This desktop does not know the verb.
        UnsupportedVerb = "unsupported-verb",
        ResponseTooLarge = "response-too-large",
        UnknownProject = "unknown-project",
        UnknownSession = "unknown-session",
        CommandTerminalLimit = "command-terminal-limit",
        NotCommandTerminal = "not-command-terminal",
        AgentUnavailable = "agent-unavailable",
        CommandTerminalStartFailed = "command-terminal-start-failed",
        ConversationGone = "conversation-gone",
        ConversationOpen = "conversation-open",
        AttachmentTooLarge = "attachment-too-large",
        UploadOutOfOrder = "upload-out-of-order",
        UnknownUpload = "unknown-upload",
        UploadIncomplete = "upload-incomplete",
        UploadLimit = "upload-limit",
        UploadNeedsLiveSession = "upload-needs-live-session",
        UploadNotOnHost = "upload-not-on-host",
        /// This phone does not hold the verb.
        NotGranted = "not-granted",
        /// The move would lose work. The payload says how much.
        UnsavedWork = "unsaved-work",
        SessionStarting = "session-starting",
    }
}

/// The code on a response that arrived. One from a newer desktop is kept as it is, so the response still
/// reads and its text still shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResponseCode {
    Known(CapabilityErrorCode),
    Unknown(String),
}

impl ResponseCode {
    #[must_use]
    pub fn from_wire(code: &str) -> Self {
        CapabilityErrorCode::from_wire(code)
            .map_or_else(|| Self::Unknown(code.to_owned()), Self::Known)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Known(code) => code.as_str(),
            Self::Unknown(code) => code,
        }
    }
}

impl From<CapabilityErrorCode> for ResponseCode {
    fn from(code: CapabilityErrorCode) -> Self {
        Self::Known(code)
    }
}

impl Serialize for ResponseCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// An event that arrived. Its kind and what it is about were checked, and its payload was not.
/// [`parse_bridge_event`](crate::events::event::parse_bridge_event) checks the rest.
pub type ReceivedEvent = Map<String, Value>;

/// One message. `Event` is a [`BridgeEvent`] in a message to send, and a [`ReceivedEvent`] in one that
/// arrived.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum BridgeMessage<Event = BridgeEvent> {
    Heartbeat,
    CapabilityRequest {
        request_id: String,
        verb: CapabilityVerb,
        payload: Value,
    },
    CapabilityResponse {
        request_id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        payload: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<ResponseCode>,
    },
    Event {
        event: Event,
    },
}
