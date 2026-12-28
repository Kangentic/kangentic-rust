//! The entry that stands for the part of a conversation that was not read.
//!
//! The original keeps the size of the window in a variable its tests change. Here it is an argument, and
//! [`MAX_PARSE_SOURCE_BYTES`] is what the app passes.

use kangentic_shared_domain::conversation::truncation_notice_text;
use kangentic_shared_types::{
    Number, TranscriptEarlierHistory, TranscriptEntry, TranscriptSystemSubtype,
};

use crate::js;

/// How much of a conversation file is read at once.
pub const MAX_PARSE_SOURCE_BYTES: u64 = 16 * 1024 * 1024;

/// Where the part before the window can be read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TruncatedHistory {
    pub conversation_id: String,
    pub cursor: String,
}

#[must_use]
pub fn build_truncation_marker(
    omitted_bytes: u64,
    total_bytes: u64,
    first_entry_ts: Option<Number>,
    history: Option<&TruncatedHistory>,
) -> TranscriptEntry {
    let uuid = match history {
        Some(history) => format!(
            "kangentic-truncated:{}:{omitted_bytes}",
            history.conversation_id
        ),
        None => format!("kangentic-truncated:{omitted_bytes}"),
    };
    TranscriptEntry::System {
        uuid,
        ts: first_entry_ts.unwrap_or(Number::ZERO),
        ts_precision: None,
        subtype: TranscriptSystemSubtype::Truncated.into(),
        text: truncation_notice_text(omitted_bytes, total_bytes),
        origin: None,
        earlier_history: history.map(|history| TranscriptEarlierHistory {
            conversation_id: history.conversation_id.clone(),
            cursor: history.cursor.clone(),
            position: Number::from(omitted_bytes),
        }),
    }
}

/// Puts the marker before the entries when something was left out.
#[must_use]
pub fn prepend_truncation_marker(
    mut entries: Vec<TranscriptEntry>,
    omitted_bytes: u64,
    total_bytes: u64,
    history: Option<&TruncatedHistory>,
) -> Vec<TranscriptEntry> {
    if omitted_bytes > 0 {
        let first_entry_ts = entries.first().and_then(entry_ts);
        let marker = build_truncation_marker(omitted_bytes, total_bytes, first_entry_ts, history);
        entries.insert(0, marker);
    }
    entries
}

fn entry_ts(entry: &TranscriptEntry) -> Option<Number> {
    match entry {
        TranscriptEntry::User { ts, .. }
        | TranscriptEntry::Assistant { ts, .. }
        | TranscriptEntry::ToolResult { ts, .. }
        | TranscriptEntry::System { ts, .. } => Some(*ts),
        TranscriptEntry::Unknown(value) => value.get("ts")?.as_f64().map(Number::new),
    }
}

/// The newest entries whose JSON fits in the window, for an agent that keeps its conversation in a database.
/// The newest one always stays.
#[must_use]
pub fn cap_to_newest_entries(
    mut entries: Vec<TranscriptEntry>,
    window_bytes: u64,
) -> Vec<TranscriptEntry> {
    let sizes: Vec<u64> = entries.iter().map(json_length).collect();
    let total: u64 = sizes.iter().sum();
    if total <= window_bytes {
        return entries;
    }
    let mut start = entries.len();
    let mut kept = 0;
    for (index, size) in sizes.iter().enumerate().rev() {
        if start < entries.len() && kept + size > window_bytes {
            break;
        }
        start = index;
        kept += size;
    }
    let newest = entries.split_off(start);
    prepend_truncation_marker(newest, total - kept, total, None)
}

/// `JSON.stringify(entry).length`
fn json_length(entry: &TranscriptEntry) -> u64 {
    let json = serde_json::to_value(entry).unwrap_or_default();
    js::length(&js::stringify(&json)) as u64
}
