//! Conversations: the agent's own file while it is there, and what the app kept of it afterwards.
//!
//! - [`TranscriptCache`] keeps what was parsed of a file until the file changes.
//! - [`Transcripts`] finds a session's conversation, joins those of a task, and pages back through a long one.
//! - [`CommandTerminalTranscripts`] reads the one of a Command Terminal, for a paired phone.
//! - [`TurnReader`] reads the newest messages, for a card's message trail and for what an automation matches.
//! - [`on_hosts`] says where each agent keeps its conversations on a host.
//! - [`MessageTrailTracker`] keeps each running session's newest messages, and says when there are new ones.
//!
//! All but the last run where the search index is, in the search worker.

use std::sync::Arc;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_db_repositories::RepositoryError;
use kangentic_remote_link::error::RemoteError;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_shared_types::{Number, TranscriptEntry, TranscriptPageDirection};
use serde_json::Value;

mod cache;
mod command_terminal;
mod history;
pub mod on_hosts;
mod resolve;
mod stitch;
mod trail;
mod turns;

pub use cache::{
    CachedTranscript, FileSignature, LogSignature, MAX_SPAN_CHARS, TranscriptCache, clamp_span,
    truncate_entries,
};
pub use command_terminal::{CommandTerminalTranscripts, PhoneTranscript};
pub use history::{HistoryPageRequest, LocateRequest};
pub use resolve::{ResolvedTranscript, SavedConversation, TranscriptRecord, Transcripts};
pub use stitch::{ResolvedTaskTranscript, StitchedEntries};
pub use trail::{
    MESSAGE_TRAIL_FALLBACK_MIN_INTERVAL, MESSAGE_TRAIL_MAX_SESSIONS, MESSAGE_TRAIL_MIN_INTERVAL,
    MessageTrailHost, MessageTrailTracker, SessionFacts, TrailSession,
};
pub use turns::{
    MESSAGE_TRAIL_ENTRY_MAX_CHARS, MESSAGE_TRAIL_MAX_ENTRIES, MESSAGE_TRAIL_TAIL_BYTES,
    MESSAGE_TRAIL_WINDOW_BYTES, ReadFacts, TURN_USER_MESSAGES_MAX_WINDOWS, TrailRead, TurnReader,
};

/// The entries of one conversation. Two are the same list when they are the same allocation.
pub type Entries = Arc<Vec<TranscriptEntry>>;

/// Why a conversation could not be read. One that is gone is an answer, and no error.
#[derive(Debug, thiserror::Error)]
pub enum TranscriptError {
    #[error(transparent)]
    Database(#[from] IndexError),
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    /// The conversation's file could not be asked how large it is.
    #[error(transparent)]
    Disk(#[from] RemoteError),
    /// The agent's adapter failed.
    #[error(transparent)]
    Adapter(#[from] Caught),
}

/// `ArchivedConversation`: the end of a conversation, as the project's archive has it.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchivedConversation {
    pub entries: Entries,
    /// How much of the conversation comes before these entries: `archiveRowLineStart(omittedBytes)`, the byte its
    /// first line starts at.
    pub starts_at: u64,
    pub total_bytes: u64,
}

/// `ArchivedPage`
#[derive(Debug, Clone, PartialEq)]
pub struct ArchivedPage {
    pub entries: Vec<TranscriptEntry>,
    pub revision: i64,
    pub start_position: u64,
    pub end_position: u64,
    pub total_position: u64,
    pub reached_start: bool,
}

/// What one project keeps of its conversations.
pub trait ConversationStore: Send + Sync {
    type Database: IndexDatabase;

    fn database(&self) -> &Self::Database;

    /// `readArchivedConversation(db, agentSessionId, maxSourceBytes)`. The answer is the same `Arc` for as long as
    /// the archive has not changed: a reader that asks again then finds nothing new.
    fn read_archived_conversation(
        &self,
        agent_session_id: &str,
        max_source_bytes: u64,
    ) -> impl Future<Output = Result<Option<Arc<ArchivedConversation>>, Caught>> + Send;

    /// `readArchivedPage(db, agentSessionId, direction, position)`
    fn read_archived_page(
        &self,
        agent_session_id: &str,
        direction: TranscriptPageDirection,
        position: u64,
    ) -> impl Future<Output = Result<Option<ArchivedPage>, Caught>> + Send;
}

/// A size in bytes, as the messages have it.
#[expect(clippy::cast_precision_loss, reason = "no file is that large")]
fn number(bytes: u64) -> Number {
    Number::new(bytes as f64)
}

/// A position a message has. JavaScript has no other whole numbers.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a cast ends at the limits of the type, and a position is a whole number"
)]
fn position(number: Number) -> u64 {
    number.get() as u64
}

/// `entry.ts`, and 0 for an entry without one: every reader here asks whether it is dated.
fn time_of(entry: &TranscriptEntry) -> Number {
    match entry {
        TranscriptEntry::User { ts, .. }
        | TranscriptEntry::Assistant { ts, .. }
        | TranscriptEntry::ToolResult { ts, .. }
        | TranscriptEntry::System { ts, .. } => *ts,
        TranscriptEntry::Unknown(entry) => Number::new(entry["ts"].as_f64().unwrap_or_default()),
    }
}

fn uuid_of(entry: &TranscriptEntry) -> &str {
    match entry {
        TranscriptEntry::User { uuid, .. }
        | TranscriptEntry::Assistant { uuid, .. }
        | TranscriptEntry::ToolResult { uuid, .. }
        | TranscriptEntry::System { uuid, .. } => uuid,
        TranscriptEntry::Unknown(entry) => entry["uuid"].as_str().unwrap_or("undefined"),
    }
}

/// `entry.origin?.position`
fn origin_position(entry: &TranscriptEntry) -> Option<Number> {
    match entry {
        TranscriptEntry::User { origin, .. }
        | TranscriptEntry::Assistant { origin, .. }
        | TranscriptEntry::ToolResult { origin, .. }
        | TranscriptEntry::System { origin, .. } => origin.as_ref().map(|origin| origin.position),
        TranscriptEntry::Unknown(entry) => entry
            .pointer("/origin/position")
            .and_then(Value::as_f64)
            .map(Number::new),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The original reads the time, the id and the place of every entry, whatever its kind.
    #[test]
    fn an_entry_of_a_kind_nobody_knows_is_still_dated_named_and_placed() {
        let entry = TranscriptEntry::Unknown(json!({
            "kind": "later",
            "ts": 1700,
            "uuid": "a-1",
            "origin": { "position": 3 }
        }));
        assert_eq!(time_of(&entry), Number::new(1700.0));
        assert_eq!(uuid_of(&entry), "a-1");
        assert_eq!(origin_position(&entry), Some(Number::new(3.0)));

        let bare = TranscriptEntry::Unknown(json!({ "kind": "later" }));
        assert_eq!(time_of(&bare), Number::new(0.0));
        assert_eq!(uuid_of(&bare), "undefined");
        assert_eq!(origin_position(&bare), None);
    }
}
