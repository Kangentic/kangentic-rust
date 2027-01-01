//! `message-trail-read.ts`: the newest messages of one session, from the end of its conversation.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::place_from_stored;
use kangentic_agent_common::agent::prompt::agent_reply::{
    AgentReply, OwnerReply, QueuedMessage, TurnUserMessages, final_agent_reply,
    latest_turn_messages, owner_replies_after, turn_user_messages,
};
use kangentic_agent_launch::conversation::{TranscriptAnchor, assistant_message_previews};
use kangentic_agent_launch::launch::{TurnMessageReading, can_read_turn_user_messages};
use kangentic_agent_launch::running_work::ConversationFacts;
use kangentic_diagnostics::lag::event_loop_lag::time_sync_work;
use kangentic_remote_link::node_error::file_error;
use kangentic_shared_content::artifacts::platforms::{artifact_key, find_named_artifact_links};
use kangentic_shared_types::{
    AssistantMessageTrailEntry, StoredCliTarget, TaskArtifactInput, TranscriptBlock,
    TranscriptEntry,
};
use serde::{Deserialize, Serialize};

use super::cache::TranscriptCache;
use super::{Entries, TranscriptError};
use crate::adapter::{AgentAdapter, Conversation, Feature, WindowRequest, unblocked};

/// Lines kept for each session.
pub const MESSAGE_TRAIL_MAX_ENTRIES: usize = 5;
pub const MESSAGE_TRAIL_ENTRY_MAX_CHARS: usize = 400;
/// How far from the end the first read of a session starts.
pub const MESSAGE_TRAIL_TAIL_BYTES: u64 = 64 * 1024;
/// How much of the file is read at once.
pub const MESSAGE_TRAIL_WINDOW_BYTES: u64 = 256 * 1024;
const MESSAGE_TRAIL_MAX_WINDOWS_PER_READ: usize = 4;

const FINAL_REPLY_TAIL_BYTES: u64 = 1024 * 1024;
const FINAL_REPLY_MAX_WINDOWS: usize = 8;
/// A turn with more windows than this cannot be read.
pub const TURN_USER_MESSAGES_MAX_WINDOWS: usize = 128;
const OWNER_REPLIES_TAIL_BYTES: u64 = 4 * 1024 * 1024;
const OWNER_REPLIES_MAX_WINDOWS: usize = 24;

/// `MessageTrailReadFacts`: which conversation to read, and where it is.
pub type ReadFacts = ConversationFacts<StoredCliTarget>;

/// What one read of a session's newest messages found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrailRead {
    /// The newest messages of the agent among the entries read, the oldest first.
    pub previews: Vec<AssistantMessageTrailEntry>,
    /// Where the next read starts. `None` until a read found the file.
    pub cursor: Option<u64>,
    /// The agent has no way to read a part, so the end of its conversation was parsed again.
    pub used_fallback: bool,
    /// The links to artifacts the agent wrote in the entries read.
    #[serde(default)]
    pub artifact_links: Vec<TaskArtifactInput>,
}

/// How far a read goes.
struct Bounds {
    tail_bytes: u64,
    max_windows: usize,
}

/// What the windows held.
struct Windows {
    entries: Vec<TranscriptEntry>,
    cursor: Option<u64>,
    reached_end: bool,
    /// The file got shorter than the place the read started at.
    reanchored: bool,
}

/// The end of a conversation, with what was typed while the agent worked.
struct Tail {
    entries: Vec<TranscriptEntry>,
    queued: Vec<QueuedMessage>,
}

/// Reads the newest turns of a conversation. The search worker has one.
///
/// Every method takes the adapter of the session's agent. A caller with none has nothing to read.
#[derive(Clone)]
pub struct TurnReader {
    cache: Arc<TranscriptCache>,
}

fn conversation(facts: &ReadFacts) -> Conversation {
    Conversation {
        agent_session_id: facts.agent_session_id.clone(),
        cwd: facts.cwd.clone(),
        place: facts.cli_target.as_ref().and_then(place_from_stored),
        reported_path: facts.transcript_path.clone(),
    }
}

fn reading(adapter: &dyn AgentAdapter) -> TurnMessageReading {
    TurnMessageReading {
        parses_transcript_window: adapter.has(Feature::ParsesTranscriptWindow),
        locates_session_history_file: true,
        reads_queued_user_messages: adapter.has(Feature::ReadsQueuedUserMessages),
    }
}

impl TurnReader {
    #[must_use]
    pub const fn new(cache: Arc<TranscriptCache>) -> Self {
        Self { cache }
    }

    /// `readTrail(adapter, facts, cursor)`
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    pub async fn read_trail(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
        cursor: Option<u64>,
    ) -> Result<TrailRead, TranscriptError> {
        if adapter.has(Feature::ParsesTranscriptWindow) {
            let bounds = Bounds {
                tail_bytes: MESSAGE_TRAIL_TAIL_BYTES,
                max_windows: MESSAGE_TRAIL_MAX_WINDOWS_PER_READ,
            };
            let read = self.read_windows(adapter, facts, cursor, &bounds).await?;
            return Ok(TrailRead {
                previews: previews_of(&read.entries),
                cursor: read.cursor,
                used_fallback: false,
                artifact_links: artifact_links_of(&read.entries),
            });
        }
        let Some(entries) = self.parsed(adapter, facts).await? else {
            return Ok(TrailRead {
                cursor,
                ..TrailRead::default()
            });
        };
        Ok(TrailRead {
            previews: previews_of(&entries),
            cursor,
            used_fallback: true,
            artifact_links: artifact_links_of(&entries),
        })
    }

    /// `readFinalReply(adapter, facts, since)`: the agent's last message. With `since`, never one from before it.
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    pub async fn read_final_reply(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
        since: Option<&TranscriptAnchor>,
    ) -> Result<Option<AgentReply>, TranscriptError> {
        if adapter.has(Feature::ParsesTranscriptWindow) {
            let since = since.filter(|since| since.agent_session_id == facts.agent_session_id);
            let start = match since {
                Some(since) => {
                    self.anchored_start(adapter, facts, since.byte_offset)
                        .await?
                }
                None => None,
            };
            let bounds = Bounds {
                tail_bytes: FINAL_REPLY_TAIL_BYTES,
                max_windows: FINAL_REPLY_MAX_WINDOWS,
            };
            let read = self.read_windows(adapter, facts, start, &bounds).await?;
            return Ok(reply_of(&read.entries));
        }
        let entries = self.parsed(adapter, facts).await?;
        Ok(entries.and_then(|entries| reply_of(&entries)))
    }

    /// `readTurnUserMessages(adapter, facts, since)`: what the user typed in the turn that began at `since`.
    /// `None` when that cannot be told for certain.
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    pub async fn read_turn_user_messages(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
        since: Option<&TranscriptAnchor>,
    ) -> Result<Option<TurnUserMessages>, TranscriptError> {
        if !can_read_turn_user_messages(reading(adapter)) {
            return Ok(None);
        }
        let Some(since) = since.filter(|since| since.agent_session_id == facts.agent_session_id)
        else {
            return Ok(None);
        };
        let skips_opening = since.opens_conversation;
        let start = since.byte_offset;
        if skips_opening && start != 0 {
            return Ok(None);
        }
        let Some(size) = self.size_of(adapter, facts).await? else {
            return Ok(None);
        };
        if start > size {
            return Ok(None);
        }
        let bounds = Bounds {
            tail_bytes: FINAL_REPLY_TAIL_BYTES,
            max_windows: TURN_USER_MESSAGES_MAX_WINDOWS,
        };
        let tail = self.read_to_end(adapter, facts, start, &bounds).await?;
        Ok(tail.map(|Tail { entries, queued }| {
            time_sync_work("transcript:turn-user-messages", || {
                turn_user_messages(&entries, &queued, skips_opening)
            })
        }))
    }

    /// `readOwnerReplies(adapter, facts, marker)`: what the user answered after the agent was handed `marker`.
    /// `None` when that cannot be told for certain.
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    pub async fn read_owner_replies(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
        marker: &str,
    ) -> Result<Option<Vec<OwnerReply>>, TranscriptError> {
        let tail = self.read_conversation_tail(adapter, facts).await?;
        Ok(tail.and_then(|Tail { entries, queued }| {
            time_sync_work("transcript:owner-replies", || {
                owner_replies_after(&entries, &queued, marker)
            })
        }))
    }

    /// `readLatestTurnMessages(adapter, facts)`: what the user typed in the newest turn. `None` when that cannot be
    /// told for certain.
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    pub async fn read_latest_turn_messages(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
    ) -> Result<Option<Vec<String>>, TranscriptError> {
        let tail = self.read_conversation_tail(adapter, facts).await?;
        Ok(tail.and_then(|Tail { entries, queued }| {
            time_sync_work("transcript:latest-turn-messages", || {
                latest_turn_messages(&entries, &queued)
            })
        }))
    }

    /// The whole end of the conversation, for an agent that reads no part of one. `None` when it reads neither.
    async fn parsed(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
    ) -> Result<Option<Entries>, TranscriptError> {
        let Some(parse) = adapter.parse_transcript(conversation(facts)) else {
            return Ok(None);
        };
        let read = self
            .cache
            .get(&facts.session_type, &facts.agent_session_id, || parse)
            .await?;
        Ok(Some(read.entries))
    }

    /// How large the conversation's file is. `None` without one.
    async fn size_of(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
    ) -> Result<Option<u64>, TranscriptError> {
        let path = adapter
            .locate_session_history_file(conversation(facts))
            .await?;
        let Some(path) = path.filter(|path| !path.is_empty()) else {
            return Ok(None);
        };
        let files = Arc::clone(self.cache.files());
        let size = unblocked(move || {
            let stat = files.stat(&path);
            stat.map(|stat| stat.size)
                .map_err(|error| file_error(&error, "stat", Some(&path)))
        });
        Ok(Some(size.await?))
    }

    /// Where a read for the reply of a turn starts. `None` for the end of the file, as without an anchor.
    async fn anchored_start(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
        byte_offset: u64,
    ) -> Result<Option<u64>, TranscriptError> {
        let Some(size) = self.size_of(adapter, facts).await? else {
            return Ok(None);
        };
        if byte_offset > size {
            let id: String = facts.agent_session_id.chars().take(8).collect();
            tracing::warn!(
                "[final-reply] The turn's anchor (byte {byte_offset}) is past the end of {id}'s transcript \
                 ({size} bytes), so the reply is read from the tail."
            );
            return Ok(None);
        }
        Ok(Some(
            byte_offset.max(size.saturating_sub(FINAL_REPLY_TAIL_BYTES)),
        ))
    }

    async fn read_conversation_tail(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
    ) -> Result<Option<Tail>, TranscriptError> {
        if !can_read_turn_user_messages(reading(adapter)) {
            return Ok(None);
        }
        let Some(size) = self.size_of(adapter, facts).await? else {
            return Ok(None);
        };
        let bounds = Bounds {
            tail_bytes: OWNER_REPLIES_TAIL_BYTES,
            max_windows: OWNER_REPLIES_MAX_WINDOWS,
        };
        let start = size.saturating_sub(OWNER_REPLIES_TAIL_BYTES);
        self.read_to_end(adapter, facts, start, &bounds).await
    }

    /// Everything from `start` on. `None` when the read did not get to the end, or the file is another one now: a
    /// message nobody saw could be the one that takes a yes back.
    async fn read_to_end(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
        start: u64,
        bounds: &Bounds,
    ) -> Result<Option<Tail>, TranscriptError> {
        let read = self
            .read_windows(adapter, facts, Some(start), bounds)
            .await?;
        if !read.reached_end || read.reanchored {
            return Ok(None);
        }
        let queued = match adapter.read_queued_user_messages(conversation(facts), start) {
            Some(queued) => queued.await?,
            None => None,
        };
        Ok(queued.map(|queued| Tail {
            entries: read.entries,
            queued: queued
                .into_iter()
                .map(|message| QueuedMessage {
                    text: message.text,
                    ts: message.ts.into(),
                })
                .collect(),
        }))
    }

    async fn read_windows(
        &self,
        adapter: &dyn AgentAdapter,
        facts: &ReadFacts,
        start: Option<u64>,
        bounds: &Bounds,
    ) -> Result<Windows, TranscriptError> {
        let mut read = Windows {
            entries: Vec::new(),
            cursor: None,
            reached_end: false,
            reanchored: false,
        };
        let mut cursor = match start {
            Some(start) => start,
            None => match self.size_of(adapter, facts).await? {
                Some(size) => size.saturating_sub(bounds.tail_bytes),
                None => return Ok(read),
            },
        };
        for _ in 0..bounds.max_windows {
            let request = WindowRequest {
                start_byte: cursor,
                max_bytes: MESSAGE_TRAIL_WINDOW_BYTES,
                ..WindowRequest::default()
            };
            let Some(window) = adapter.parse_transcript_window(conversation(facts), request) else {
                break;
            };
            let window = window.await?;
            if window.total_bytes < cursor {
                cursor = window.total_bytes.saturating_sub(bounds.tail_bytes);
                read.reanchored = true;
                continue;
            }
            read.entries.extend(window.entries);
            if window.next_byte_offset >= window.total_bytes {
                // One byte back, on the last newline: a read drops everything up to the first newline it finds, and
                // would drop the next record.
                cursor = window.next_byte_offset.saturating_sub(1);
                read.reached_end = true;
                break;
            }
            if window.next_byte_offset <= cursor {
                break;
            }
            cursor = window.next_byte_offset;
        }
        read.cursor = Some(cursor);
        Ok(read)
    }
}

fn reply_of(entries: &[TranscriptEntry]) -> Option<AgentReply> {
    time_sync_work("transcript:final-reply", || final_agent_reply(entries))
}

fn previews_of(entries: &[TranscriptEntry]) -> Vec<AssistantMessageTrailEntry> {
    if entries.is_empty() {
        return Vec::new();
    }
    time_sync_work("transcript:previews", || {
        assistant_message_previews(
            entries,
            MESSAGE_TRAIL_MAX_ENTRIES,
            MESSAGE_TRAIL_ENTRY_MAX_CHARS,
        )
    })
}

/// `artifactLinksOf(entries)`: the designs, diagrams and generated apps the agent itself linked to. Never a
/// document, which agents cite in passing.
fn artifact_links_of(entries: &[TranscriptEntry]) -> Vec<TaskArtifactInput> {
    if entries.is_empty() {
        return Vec::new();
    }
    time_sync_work("transcript:artifact-links", || {
        let mut found: IndexMap<String, TaskArtifactInput> = IndexMap::new();
        for link in entries
            .iter()
            .flat_map(prose_with_links)
            .flat_map(|text| find_named_artifact_links(text, false))
        {
            // A link keeps the first way it was written, and the first name any message gives it.
            let earlier =
                found
                    .entry(artifact_key(&link.url))
                    .or_insert_with(|| TaskArtifactInput {
                        name: None,
                        name_from: None,
                        ..link.clone()
                    });
            if earlier.name.is_none() {
                earlier.name = link.name;
                earlier.name_from = link.name_from;
            }
        }
        found.into_values().collect()
    })
}

/// The agent's own words. Each text is a Markdown document of its own, as it is shown.
fn prose_with_links(entry: &TranscriptEntry) -> impl Iterator<Item = &str> {
    let blocks: &[TranscriptBlock] = match entry {
        TranscriptEntry::Assistant { blocks, .. } => blocks,
        _ => &[],
    };
    blocks.iter().filter_map(|block| match block {
        TranscriptBlock::Text { text } if text.contains("://") => Some(text.as_str()),
        _ => None,
    })
}
