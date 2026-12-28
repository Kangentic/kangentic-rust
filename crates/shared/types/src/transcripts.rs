//! An agent's conversation, as the viewer shows it.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Activity, Is, Number, OrUnknown, SessionEvent, SessionRecordStatus, SessionUsage};

/// Parsed telemetry extracted from an agent's native session history file by
/// AdapterRuntimeStrategy.sessionHistory.parse().
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionHistoryParseResult {
    /// Updated usage snapshot.
    #[serde(deserialize_with = "required")]
    pub usage: Option<SessionUsage>,
    /// New events to push into the session event log.
    pub events: Vec<SessionEvent>,
    /// Explicit activity transition hint.
    #[serde(deserialize_with = "required")]
    pub activity: Option<Activity>,
}

/// Per-turn token usage for one assistant turn, captured from the agent's native transcript (Claude
/// records `message.usage` on each assistant message).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTurnUsage {
    /// Fresh (non-cached) input tokens.
    pub input_tokens: Number,
    pub output_tokens: Number,
    /// Tokens written to the prompt cache this turn (billed at the write rate).
    pub cache_creation_input_tokens: Number,
    /// Tokens served from the prompt cache this turn (billed at the cheap read rate).
    pub cache_read_input_tokens: Number,
}

/// A durably-stored per-turn usage row from the per-project `conversation_turn_usage` ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTurnUsageRecord {
    pub turn_uuid: String,
    #[serde(deserialize_with = "required")]
    pub agent_session_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub session_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub task_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    /// Epoch ms of the turn, or null when the agent reported no timestamp.
    #[serde(deserialize_with = "required")]
    pub ts: Option<Number>,
    pub usage: TranscriptTurnUsage,
    /// When this row was last written (UTC ISO 8601).
    pub recorded_at: String,
    /// The subagent that ran this turn, or null for a main-thread (driver) turn.
    #[serde(deserialize_with = "required")]
    pub subagent_id: Option<String>,
    /// The subagent's declared type ('review-finder', 'test-builder', ...), null for a main-thread
    /// turn or when the agent recorded none.
    #[serde(deserialize_with = "required")]
    pub agent_type: Option<String>,
    /// Nesting depth of the spawning chain (1 for a subagent the driver spawned).
    #[serde(deserialize_with = "required")]
    pub spawn_depth: Option<Number>,
    /// The tool-use id of the call that spawned this subagent.
    #[serde(deserialize_with = "required")]
    pub parent_tool_use_id: Option<String>,
}

/// One subagent type's rolled-up token usage, as returned by the ledger's
/// `getSubagentTotalsByType`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentUsageTotals {
    #[serde(deserialize_with = "required")]
    pub agent_type: Option<String>,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cache_creation_tokens: Number,
    pub cache_read_tokens: Number,
    pub turn_count: Number,
    /// Distinct subagents of this type in the window.
    pub subagent_count: Number,
    /// Turns run at depth 2 or deeper, i.e. by a subagent another subagent spawned.
    pub nested_turn_count: Number,
    /// Distinct subagents of this type at depth 2 or deeper.
    pub nested_subagent_count: Number,
    /// Deepest nesting seen for this type, or null when no row recorded a depth (a corrupt sidecar,
    /// or an agent that does not report one) - a real bucket, not missing data, same as a null
    /// `agentType`.
    #[serde(deserialize_with = "required")]
    pub max_spawn_depth: Option<Number>,
}

/// One fan-out: every subagent turn that traces back to a single spawning driver turn, folded
/// together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskFanOut {
    /// The driver turn that started this fan-out, or null for the bucket of subagents whose parent
    /// could not be resolved (a session indexed before spawn links existed, a corrupt sidecar, or a
    /// turn lost to transcript truncation).
    #[serde(deserialize_with = "required")]
    pub driver_turn_uuid: Option<String>,
    /// Epoch ms of the driver turn; null when it has no timestamp or no ledger row.
    #[serde(deserialize_with = "required")]
    pub driver_ts: Option<Number>,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cache_creation_tokens: Number,
    pub cache_read_tokens: Number,
    pub turn_count: Number,
    pub subagent_count: Number,
    /// Deepest nesting within this fan-out, or null when no row recorded a depth.
    #[serde(deserialize_with = "required")]
    pub max_spawn_depth: Option<Number>,
    /// Distinct subagent types in this fan-out.
    pub agent_types: Vec<String>,
}

/// One line of a board card's agent message trail: an assistant entry's prose, collapsed to one
/// plain line and capped (`assistantMessagePreviews` in
/// `src/main/agent/shared/message-preview.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantMessageTrailEntry {
    pub uuid: String,
    pub ts: Number,
    pub text: String,
}

string_enum! {
    /// Who approved a tool call, as a transcript records it (`TranscriptEntry` tool_result).
    pub enum TranscriptToolApproval {
        Automatic = "automatic",
        User = "user",
    }
}

/// Where a transcript entry sits in its conversation's source, so the Conversation viewer can place
/// it on a scrollbar that spans the whole transcript and page older history in around it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptEntryOrigin {
    /// The agent's own session id for the conversation (one transcript file, or one session's rows
    /// in a database).
    pub conversation_id: String,
    /// The entry's position in that source, in the adapter's unit: the byte its line starts at for
    /// a JSONL transcript.
    pub position: Number,
}

/// On a `truncated` system entry: how to read the history before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptEarlierHistory {
    pub conversation_id: String,
    pub cursor: String,
    pub position: Number,
}

string_enum! {
    /// How much of `TranscriptEntry.ts` the agent's clock recorded.
    pub enum TranscriptTimestampPrecision {
        Minute = "minute",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TranscriptEntry {
    User {
        uuid: String,
        ts: Number,
        #[serde(skip_serializing_if = "Option::is_none")]
        ts_precision: Option<TranscriptTimestampPrecision>,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<TranscriptEntryOrigin>,
        #[serde(skip_serializing_if = "Option::is_none")]
        interrupt: Option<bool>,
    },
    Assistant {
        uuid: String,
        ts: Number,
        #[serde(skip_serializing_if = "Option::is_none")]
        ts_precision: Option<TranscriptTimestampPrecision>,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        agent_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        usage: Option<TranscriptTurnUsage>,
        blocks: Vec<TranscriptBlock>,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<TranscriptEntryOrigin>,
    },
    ToolResult {
        uuid: String,
        ts: Number,
        #[serde(skip_serializing_if = "Option::is_none")]
        ts_precision: Option<TranscriptTimestampPrecision>,
        tool_use_id: String,
        content: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        is_error: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        approval: Option<OrUnknown<TranscriptToolApproval>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        plan: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        answers: Option<Vec<TranscriptQuestionAnswer>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<TranscriptEntryOrigin>,
    },
    System {
        uuid: String,
        ts: Number,
        #[serde(skip_serializing_if = "Option::is_none")]
        ts_precision: Option<TranscriptTimestampPrecision>,
        subtype: OrUnknown<TranscriptSystemSubtype>,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<TranscriptEntryOrigin>,
        #[serde(skip_serializing_if = "Option::is_none")]
        earlier_history: Option<TranscriptEarlierHistory>,
    },
    /// One with another tag, or with fields that do not fit its tag, kept as it was read.
    #[serde(untagged)]
    Unknown(Value),
}

string_enum! {
    /// The `kind: 'system'` entry variants.
    pub enum TranscriptSystemSubtype {
        Compaction = "compaction",
        Command = "command",
        CommandOutput = "command_output",
        SessionBoundary = "session_boundary",
        Truncated = "truncated",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TranscriptBlock {
    Text {
        text: String,
    },
    Thinking {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        asks_user: Option<bool>,
    },
    /// One with another tag, or with fields that do not fit its tag, kept as it was read.
    #[serde(untagged)]
    Unknown(Value),
}

/// One question of a question box, and what the person answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptQuestionAnswer {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptGetRequest {
    /// Kangentic session id (sessions.id) or the agent-native session id) - used only to resolve
    /// WHICH task to show; every session belonging to that task is included regardless of which one
    /// was passed.
    pub session_id: String,
    /// Interaction-time project id.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<Option<String>>,
    /// The `revision` of the last `TranscriptGetResponse` this caller received for this task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known_revision: Option<Number>,
}

string_enum! {
    /// Where a session's transcript was read from: the agent's own file (`live`), Kangentic's
    /// structured copy of it once the agent deleted the file (`archive`), the index's text-only
    /// chunks (`index`), or nowhere (`none`).
    pub enum TranscriptSource {
        Live = "live",
        Archive = "archive",
        Index = "index",
        None = "none",
    }
}

string_enum! {
    pub enum TranscriptUnavailableReason {
        UnsupportedAgent = "unsupported_agent",
        NoAgentSessionId = "no_agent_session_id",
        FileMissing = "file_missing",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptGetResponse {
    /// The LATEST contributing session's id (the one live-polling watches).
    pub session_id: String,
    #[serde(deserialize_with = "required")]
    pub task_id: Option<String>,
    pub task_title: String,
    /// The LATEST contributing session's agent.
    pub agent_name: String,
    /// ISO 8601 start of the LATEST contributing session.
    pub started_at: String,
    /// LATEST contributing session's record status.
    #[serde(deserialize_with = "required")]
    pub session_status: Option<OrUnknown<SessionRecordStatus>>,
    pub source: TranscriptSource,
    /// LATEST contributing session's located native history file/db path, or null.
    #[serde(deserialize_with = "required")]
    pub source_path: Option<String>,
    /// Every session's entries concatenated oldest-first, with a `session_boundary` system entry
    /// inserted between sessions.
    pub entries: Vec<TranscriptEntry>,
    /// True when ANY contributing session's content came from the index fallback (block structure
    /// lossy for that stretch).
    pub degraded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<TranscriptUnavailableReason>,
    /// Every session that contributed entries, oldest first - lets the viewer's session picker jump
    /// to where each one begins in the unified scroll.
    pub sessions: Vec<ConversationSessionMeta>,
    /// Bumps only when `entries` actually changed content (see `resolveTaskTranscript`'s stitch
    /// memo).
    pub revision: Number,
    /// The agent of the newest session read from Kangentic's archive because its own file is gone,
    /// or null when none was.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub archived_agent_name: Option<Option<String>>,
    /// Each contributing conversation's extent, once per agent session id, so the viewer can size a
    /// scrollbar over the whole transcript and page the part the tail left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversations: Option<Vec<ConversationExtent>>,
}

/// One conversation's size and how much of it the tail holds, in the unit of
/// `TranscriptEntryOrigin.position` (bytes for a JSONL transcript).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationExtent {
    /// The agent's own session id (`TranscriptEntryOrigin.conversationId`).
    pub conversation_id: String,
    /// The whole conversation's size.
    pub total_position: Number,
    /// Where the tail the response carries begins: 0 when it holds everything.
    pub tail_start_position: Number,
    /// Whether `transcripts.page` can read this conversation's earlier history.
    pub pageable: bool,
    /// False for an agent whose transcript records no timestamps: its entries are ordered by
    /// position and a drag over it shows no date.
    pub has_timestamps: bool,
}

string_enum! {
    /// Which way a history page reads from its cursor.
    pub enum TranscriptPageDirection {
        Before = "before",
        After = "after",
        Around = "around",
    }
}

/// A request for one page of a conversation's history (`transcripts.page`): the page ending at
/// `cursor` (`before`), starting at it (`after`), or centred on `position` (`around`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptPageRequest {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<Option<String>>,
    /// The agent's own session id (`ConversationExtent.conversationId`).
    pub conversation_id: String,
    pub direction: TranscriptPageDirection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until_position: Option<Number>,
    /// The token of the pages the caller holds; a mismatch answers `reset`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_token: Option<String>,
    /// The caller's window, so a newer request from it supersedes a queued older one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_key: Option<String>,
}

/// One page of a conversation's history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptHistoryPage {
    pub conversation_id: String,
    /// Identifies the source the cursors belong to; it changes when the file is rewritten.
    pub source_token: String,
    pub start_cursor: String,
    pub end_cursor: String,
    pub start_position: Number,
    pub end_position: Number,
    pub total_position: Number,
    pub reached_start: bool,
    pub reached_end: bool,
    pub entries: Vec<TranscriptEntry>,
}

string_enum! {
    /// Why a page could not be read.
    pub enum TranscriptPageUnavailableReason {
        UnsupportedAgent = "unsupported_agent",
        NotFound = "not_found",
        FileMissing = "file_missing",
        ReadFailed = "read_failed",
        RecordTooLarge = "record_too_large",
        WorkerUnavailable = "worker_unavailable",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TranscriptPageResponse {
    Ok(TranscriptHistoryPage),
    Reset {
        conversation_id: String,
    },
    Unavailable {
        reason: TranscriptPageUnavailableReason,
    },
    Superseded,
    Busy,
}

/// Find the page holding one turn, for a search palette hit in unloaded history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptLocateRequest {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<Option<String>>,
    /// Any session of the task (Kangentic or agent id).
    pub session_id: String,
    pub turn_uuid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_key: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub turn_ts: Option<Option<Number>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub chunk_id: Option<Option<Number>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TranscriptLocateResponse {
    Found {
        page: TranscriptHistoryPage,
    },
    InTail,
    NotFound,
    Unavailable {
        reason: TranscriptPageUnavailableReason,
    },
    Superseded,
    Busy,
}

/// A coarse map from position to time over one conversation, for the drag label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTimelineRequest {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<Option<String>>,
    pub conversation_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TranscriptTimelineResponseOkSample {
    pub position: Number,
    pub ts: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TranscriptTimelineResponse {
    Ok {
        conversation_id: String,
        samples: Vec<TranscriptTimelineResponseOkSample>,
    },
    Unavailable {
        reason: TranscriptPageUnavailableReason,
    },
    Superseded,
    Busy,
}

/// Returned by `transcripts.get` instead of a full `TranscriptGetResponse` when the caller's
/// `knownRevision` matches the task's current revision - nothing has changed, so there is nothing
/// to ship over IPC.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TranscriptUnchangedResponse {
    pub unchanged: Is<true>,
    pub revision: Number,
}

/// Returned by `transcripts.get` instead of a full `TranscriptGetResponse` when the caller's
/// `knownRevision` is one the reader still holds: only the entries that changed or were added
/// since, by index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptDeltaResponse {
    /// The LATEST contributing session's id (the one live-polling watches).
    pub session_id: String,
    #[serde(deserialize_with = "required")]
    pub task_id: Option<String>,
    pub task_title: String,
    /// The LATEST contributing session's agent.
    pub agent_name: String,
    /// ISO 8601 start of the LATEST contributing session.
    pub started_at: String,
    /// LATEST contributing session's record status.
    #[serde(deserialize_with = "required")]
    pub session_status: Option<OrUnknown<SessionRecordStatus>>,
    pub source: TranscriptSource,
    /// LATEST contributing session's located native history file/db path, or null.
    #[serde(deserialize_with = "required")]
    pub source_path: Option<String>,
    /// True when ANY contributing session's content came from the index fallback (block structure
    /// lossy for that stretch).
    pub degraded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<TranscriptUnavailableReason>,
    /// Every session that contributed entries, oldest first - lets the viewer's session picker jump
    /// to where each one begins in the unified scroll.
    pub sessions: Vec<ConversationSessionMeta>,
    /// Bumps only when `entries` actually changed content (see `resolveTaskTranscript`'s stitch
    /// memo).
    pub revision: Number,
    /// The agent of the newest session read from Kangentic's archive because its own file is gone,
    /// or null when none was.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub archived_agent_name: Option<Option<String>>,
    /// Each contributing conversation's extent, once per agent session id, so the viewer can size a
    /// scrollbar over the whole transcript and page the part the tail left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversations: Option<Vec<ConversationExtent>>,
    pub delta: Is<true>,
    pub base_revision: Number,
    /// How many entries the conversation has at `revision`.
    pub length: Number,
    /// `[index, entry]` for each entry that is new or changed since `baseRevision`.
    pub upserts: Vec<(Number, TranscriptEntry)>,
}

/// One selectable session in the conversation viewer's session picker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSessionMeta {
    pub session_id: String,
    /// The agent's own session id, when the session has one: the
    /// `TranscriptEntryOrigin.conversationId` its entries carry.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_session_id: Option<Option<String>>,
    pub agent_name: String,
    pub started_at: String,
    #[serde(deserialize_with = "required")]
    pub exited_at: Option<String>,
    #[serde(deserialize_with = "required")]
    pub isolated_swimlane_id: Option<String>,
    pub status: OrUnknown<SessionRecordStatus>,
}

impl TranscriptDeltaResponse {
    /// The conversation after this delta, from the entries the caller held at `base_revision`.
    ///
    /// It takes both, so the entries that did not change are moved and never copied. A caller that still
    /// needs its own list clones it first.
    ///
    /// An entry past the end of the list is dropped. JavaScript would leave a gap before it, and the reader
    /// never sends one, because it sends every new entry in order.
    #[must_use]
    pub fn apply(self, mut held: Vec<TranscriptEntry>) -> Vec<TranscriptEntry> {
        let count = |number: Number| {
            number
                .as_i64()
                .and_then(|whole| usize::try_from(whole).ok())
        };
        held.truncate(count(self.length).unwrap_or_default());
        for (index, entry) in self.upserts {
            match count(index) {
                Some(index) if index < held.len() => held[index] = entry,
                Some(index) if index == held.len() => held.push(entry),
                _ => {}
            }
        }
        held
    }
}

impl TranscriptEntry {
    /// What an entry is told apart by. One record can hold several entries under its uuid, so a tool result
    /// is also named by the call it answers.
    #[must_use]
    pub fn key(&self) -> Cow<'_, str> {
        match self {
            Self::ToolResult {
                uuid, tool_use_id, ..
            } => format!("{uuid}\0{tool_use_id}").into(),
            Self::User { uuid, .. } | Self::Assistant { uuid, .. } | Self::System { uuid, .. } => {
                uuid.into()
            }
            Self::Unknown(entry)
                if entry.get("kind").and_then(Value::as_str) == Some("tool_result") =>
            {
                format!(
                    "{}\0{}",
                    text_of(entry, "uuid"),
                    text_of(entry, "toolUseId")
                )
                .into()
            }
            Self::Unknown(entry) => entry
                .get("uuid")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
        }
    }
}

/// The text a JavaScript template gives a key: a missing one reads `undefined`.
fn text_of<'a>(entry: &'a Value, key: &str) -> Cow<'a, str> {
    match entry.get(key) {
        None => "undefined".into(),
        Some(Value::String(text)) => text.into(),
        Some(other) => other.to_string().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn applies_a_delta() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "apply-transcript-delta") {
            let held: Vec<TranscriptEntry> = case.argument(0);
            case.assert_returns(&case.argument::<TranscriptDeltaResponse>(1).apply(held));
        }
    }

    /// Not recorded, because this is where `apply` differs from the original on purpose: JavaScript would
    /// answer a list with gaps in it.
    #[test]
    fn drops_an_entry_past_the_end() {
        let case = &load(env!("CARGO_MANIFEST_DIR"), "apply-transcript-delta")[0];
        let mut delta: TranscriptDeltaResponse = case.argument(1);
        delta.length = Number::ZERO;
        for (index, _) in &mut delta.upserts {
            *index = Number::from(9);
        }
        assert_eq!(delta.apply(case.argument(0)), []);
    }

    #[test]
    fn names_an_entry() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "transcript-entry-key") {
            case.assert_returns(&case.argument::<TranscriptEntry>(0).key());
        }
    }
}
