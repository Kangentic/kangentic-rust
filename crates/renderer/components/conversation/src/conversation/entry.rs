//! What every kind of transcript entry has.

use kangentic_shared_types::{
    TranscriptEarlierHistory, TranscriptEntry, TranscriptEntryOrigin, TranscriptSystemSubtype,
    TranscriptTimestampPrecision,
};
use kangentic_ui_stores_board::Shared;
use serde_json::Value;

/// A turn. It is equal only to itself.
pub type Entry = Shared<TranscriptEntry>;

/// The fields all kinds share. One of a kind this version does not know has what can be read of them.
pub trait EntryParts {
    fn uuid(&self) -> &str;
    /// Milliseconds since 1970, or 0 where the agent's transcript has no time.
    fn ts(&self) -> f64;
    fn origin(&self) -> Option<&TranscriptEntryOrigin>;
    /// Whether its clock knows only the minute.
    fn is_to_the_minute(&self) -> bool;
    /// Whether it says that another session starts here.
    fn is_session_boundary(&self) -> bool;
    /// How to read the history before it, on the notice at the top of a cut transcript.
    fn notice(&self) -> Option<&TranscriptEarlierHistory>;
}

impl EntryParts for TranscriptEntry {
    fn uuid(&self) -> &str {
        match self {
            Self::User { uuid, .. }
            | Self::Assistant { uuid, .. }
            | Self::ToolResult { uuid, .. }
            | Self::System { uuid, .. } => uuid,
            Self::Unknown(value) => value
                .get("uuid")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        }
    }

    fn ts(&self) -> f64 {
        match self {
            Self::User { ts, .. }
            | Self::Assistant { ts, .. }
            | Self::ToolResult { ts, .. }
            | Self::System { ts, .. } => ts.get(),
            Self::Unknown(value) => value.get("ts").and_then(Value::as_f64).unwrap_or_default(),
        }
    }

    fn origin(&self) -> Option<&TranscriptEntryOrigin> {
        match self {
            Self::User { origin, .. }
            | Self::Assistant { origin, .. }
            | Self::ToolResult { origin, .. }
            | Self::System { origin, .. } => origin.as_ref(),
            Self::Unknown(_) => None,
        }
    }

    fn is_to_the_minute(&self) -> bool {
        match self {
            Self::User { ts_precision, .. }
            | Self::Assistant { ts_precision, .. }
            | Self::ToolResult { ts_precision, .. }
            | Self::System { ts_precision, .. } => {
                *ts_precision == Some(TranscriptTimestampPrecision::Minute)
            }
            Self::Unknown(_) => false,
        }
    }

    fn is_session_boundary(&self) -> bool {
        matches!(self, Self::System { subtype, .. } if *subtype == TranscriptSystemSubtype::SessionBoundary)
    }

    fn notice(&self) -> Option<&TranscriptEarlierHistory> {
        match self {
            Self::System {
                subtype,
                earlier_history,
                ..
            } if *subtype == TranscriptSystemSubtype::Truncated => earlier_history.as_ref(),
            _ => None,
        }
    }
}
