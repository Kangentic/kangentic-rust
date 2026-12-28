//! Sends a phone what changed in a conversation, and pages of what came before.
//!
//! A phone reads its first page itself. After that it is sent only the entries that are new or that grew, in
//! parts small enough for a frame.

use std::sync::Arc;

use kangentic_agent_core::transcripts::ResolvedTaskTranscript;
use kangentic_protocol::events::payloads::{
    TranscriptEntry as EntryWire, TranscriptEventPayload, TranscriptUpsert,
};
use kangentic_shared_types::{TranscriptEntry, TranscriptSource};

use super::wire_mappers::{json_text, transcript_entry_wire};

/// How much text one part holds, in UTF-16 units of JSON.
pub const DELTA_CHUNK_BUDGET: usize = 192 * 1024;
/// How many entries a page has when the phone does not say.
pub const WINDOW_DEFAULT_LIMIT: u64 = 60;
pub const WINDOW_MAX_LIMIT: u64 = 200;

/// A conversation as it is read now: what is needed here of `ResolvedTaskTranscript`.
#[derive(Debug, Clone, Copy)]
pub struct Conversation<'a> {
    /// Another number whenever anything in it changed.
    pub revision: u64,
    /// An entry that did not change is the same `Arc` as before.
    pub entries: &'a [Arc<TranscriptEntry>],
    pub source: TranscriptSource,
    pub degraded: bool,
}

impl<'a> From<&'a ResolvedTaskTranscript> for Conversation<'a> {
    fn from(resolved: &'a ResolvedTaskTranscript) -> Self {
        Self {
            revision: resolved.revision,
            entries: &resolved.entries,
            source: resolved.source,
            degraded: resolved.degraded,
        }
    }
}

impl Conversation<'_> {
    /// Whether its entries keep their ids. The ones put together from the search index do not.
    fn keeps_its_ids(&self) -> bool {
        !self.degraded
            && matches!(
                self.source,
                TranscriptSource::Live | TranscriptSource::Archive
            )
    }
}

struct SentEntry {
    source: Arc<TranscriptEntry>,
    serialized: String,
    length: usize,
}

fn count(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

fn mapped(entry: &Arc<TranscriptEntry>) -> (EntryWire, SentEntry) {
    let wire = transcript_entry_wire(entry);
    let (serialized, length) = json_text(&wire);
    let sent = SentEntry {
        source: Arc::clone(entry),
        serialized,
        length,
    };
    (wire, sent)
}

/// The id alone. [`TranscriptEntry::key`] adds the call of a tool result, which the original does not look at.
fn uuid(entry: &TranscriptEntry) -> &str {
    match entry {
        TranscriptEntry::User { uuid, .. }
        | TranscriptEntry::Assistant { uuid, .. }
        | TranscriptEntry::ToolResult { uuid, .. }
        | TranscriptEntry::System { uuid, .. } => uuid,
        TranscriptEntry::Unknown(entry) => entry
            .get("uuid")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default(),
    }
}

/// What one phone was sent of one conversation.
#[derive(Default)]
pub struct TranscriptSync {
    last_revision: Option<u64>,
    sent: Vec<SentEntry>,
}

impl TranscriptSync {
    /// Takes the conversation as known, because the phone reads it itself. It does nothing after a
    /// [`diff`](Self::diff), which can come first.
    pub fn seed(&mut self, conversation: Conversation<'_>) {
        if self.last_revision.is_some() {
            return;
        }
        self.last_revision = Some(conversation.revision);
        self.sent = conversation
            .entries
            .iter()
            .map(|entry| mapped(entry).1)
            .collect();
    }

    /// What the phone has to be sent now. A `Reset` when its copy cannot be put right by adding to it.
    pub fn diff(&mut self, conversation: Conversation<'_>) -> Vec<TranscriptEventPayload> {
        let revision = conversation.revision;
        if self.last_revision == Some(revision) {
            return Vec::new();
        }
        self.last_revision = Some(revision);
        let entries = conversation.entries;
        let total_entries = count(entries.len());
        let kept_its_ids = conversation.keeps_its_ids()
            && entries.len() >= self.sent.len()
            && (self.sent.iter().zip(entries))
                .all(|(sent, entry)| uuid(&sent.source) == uuid(entry));
        if !kept_its_ids {
            self.sent = entries.iter().map(|entry| mapped(entry).1).collect();
            return vec![TranscriptEventPayload::Reset {
                revision,
                total_entries,
            }];
        }
        let mut before = std::mem::take(&mut self.sent).into_iter();
        let mut parts = Vec::new();
        let (mut upserts, mut length) = (Vec::new(), 0);
        let part = |upserts| TranscriptEventPayload::Delta {
            revision,
            total_entries,
            upserts,
        };
        for (index, entry) in entries.iter().enumerate() {
            let before = match before.next() {
                Some(same) if Arc::ptr_eq(&same.source, entry) => {
                    self.sent.push(same);
                    continue;
                }
                before => before,
            };
            let (wire, sent) = mapped(entry);
            let is_the_same = before.is_some_and(|before| before.serialized == sent.serialized);
            if !is_the_same {
                if !upserts.is_empty() && length + sent.length > DELTA_CHUNK_BUDGET {
                    parts.push(part(std::mem::take(&mut upserts)));
                    length = 0;
                }
                length += sent.length;
                upserts.push(TranscriptUpsert {
                    index: count(index),
                    entry: wire,
                });
            }
            self.sent.push(sent);
        }
        if !upserts.is_empty() {
            parts.push(part(upserts));
        }
        parts
    }
}

/// A page of a conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptWindowSlice {
    pub revision: u64,
    pub total_entries: u64,
    /// Where the page begins. An earlier page ends there.
    pub start_index: u64,
    pub entries: Vec<EntryWire>,
}

/// The last `limit` entries before `before_index`, or fewer when they are long. One is always there, so a phone
/// gets past an entry that is too long.
#[must_use]
pub fn slice_transcript_window(
    conversation: Conversation<'_>,
    before_index: Option<u64>,
    limit: Option<u64>,
) -> TranscriptWindowSlice {
    let total = conversation.entries.len();
    let end = before_index.map_or(total, |before| {
        usize::try_from(before).unwrap_or(usize::MAX).min(total)
    });
    let limit = limit.unwrap_or(WINDOW_DEFAULT_LIMIT).min(WINDOW_MAX_LIMIT);
    let mut entries = Vec::new();
    let mut length = 0;
    for entry in conversation.entries[..end].iter().rev() {
        if count(entries.len()) >= limit {
            break;
        }
        let wire = transcript_entry_wire(entry);
        length += json_text(&wire).1;
        if !entries.is_empty() && length > DELTA_CHUNK_BUDGET {
            break;
        }
        entries.push(wire);
    }
    entries.reverse();
    TranscriptWindowSlice {
        revision: conversation.revision,
        total_entries: count(total),
        start_index: count(end - entries.len()),
        entries,
    }
}
