//! What the worker asks of an agent's adapter.

use indexmap::IndexSet;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_shared_types::TranscriptEntry;

/// A conversation, and where to look for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversation {
    pub agent_session_id: String,
    pub cwd: String,
    /// `None` on this computer.
    pub place: Option<CliPlace>,
    /// Where the agent itself said the conversation is.
    pub reported_path: Option<String>,
}

/// The part of a conversation to read, in bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowRequest {
    pub start_byte: u64,
    pub max_bytes: u64,
    /// The messages whose usage an earlier window counted. The answer has them back with its own added.
    pub attributed_message_ids: IndexSet<String>,
}

/// What such a part holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedTranscriptWindow {
    pub entries: Vec<TranscriptEntry>,
    pub next_byte_offset: u64,
    pub total_bytes: u64,
    pub attributed_message_ids: IndexSet<String>,
}

/// The adapters, as the archive uses them. A session names its agent by the type of the session.
pub trait ArchiveAgents {
    /// Whether this agent's conversations can be read a part at a time. Only those are archived.
    fn reads_windows(&self, session_type: &str) -> bool;

    /// Where the agent keeps the conversation. None when it is not there, or cannot be looked for.
    fn locate(&self, session_type: &str, conversation: &Conversation)
    -> impl Future<Output = Option<String>>;

    fn read_window(
        &self,
        session_type: &str,
        conversation: &Conversation,
        window: WindowRequest,
    ) -> impl Future<Output = Result<ParsedTranscriptWindow, Caught>>;

    /// `mayReadPlaceUnattended`: whether a read there starts nothing. One in a WSL distro that is stopped would start
    /// it.
    fn may_read_place(&self, place: Option<&CliPlace>) -> impl Future<Output = bool>;
}
