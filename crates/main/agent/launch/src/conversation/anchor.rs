//! A place in a conversation file.

use serde::{Deserialize, Serialize};

/// Where a session's conversation stood at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptAnchor {
    pub agent_session_id: String,
    pub byte_offset: u64,
    /// The place is the very start of a conversation.
    pub opens_conversation: bool,
}

/// What knows how far each session's conversation has been read.
pub trait TranscriptPositionSource {
    fn transcript_position(&self, session_id: &str) -> Option<TranscriptAnchor>;
    fn has_pending_read(&self, session_id: &str) -> bool;
    fn has_read_in_flight(&self, session_id: &str) -> bool;
}
