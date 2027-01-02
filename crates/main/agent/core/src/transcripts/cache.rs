//! `transcript-cache.ts`: parsed conversations, for as long as their files stay as they were.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_agent_launch::conversation::MAX_PARSE_SOURCE_BYTES;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_diagnostics::lag::event_loop_lag::time_sync_work;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, TranscriptBlock, TranscriptEntry};

use super::{Entries, number};
use crate::adapter::{ParsedTranscript, unblocked};
use crate::lock;

/// The longest text one entry shows. Longer ones are cut, and say by how much.
pub const MAX_SPAN_CHARS: usize = 20_000;
const CACHE_LIMIT: usize = 64;
const CACHE_BYTE_BUDGET: u64 = 192 * 1024 * 1024;

/// `clampSpan(text)`
#[must_use]
pub fn clamp_span(text: &str) -> Cow<'_, str> {
    // A text is never longer in JavaScript's units than in bytes.
    if text.len() <= MAX_SPAN_CHARS {
        return Cow::Borrowed(text);
    }
    match js::length(text) {
        length if length <= MAX_SPAN_CHARS => Cow::Borrowed(text),
        length => Cow::Owned(format!(
            "{}\n[truncated {} chars]",
            js::first_units(text, MAX_SPAN_CHARS),
            length - MAX_SPAN_CHARS
        )),
    }
}

/// The texts of an entry that may be cut. What a tool was called with stays whole.
fn spans(entry: &TranscriptEntry) -> impl Iterator<Item = &str> {
    let (text, blocks): (Option<&str>, &[TranscriptBlock]) = match entry {
        TranscriptEntry::User { text, .. } | TranscriptEntry::System { text, .. } => {
            (Some(text), &[])
        }
        TranscriptEntry::ToolResult { content, .. } => (Some(content), &[]),
        TranscriptEntry::Assistant { blocks, .. } => (None, blocks),
        TranscriptEntry::Unknown(_) => (None, &[]),
    };
    let of_blocks = blocks.iter().filter_map(|block| match block {
        TranscriptBlock::Text { text } | TranscriptBlock::Thinking { text } => Some(text.as_str()),
        _ => None,
    });
    text.into_iter().chain(of_blocks)
}

fn is_too_long(text: &str) -> bool {
    matches!(clamp_span(text), Cow::Owned(_))
}

fn clamp(text: &mut String) {
    if let Cow::Owned(clamped) = clamp_span(text) {
        *text = clamped;
    }
}

pub(super) fn clamp_entry(entry: &mut TranscriptEntry) {
    match entry {
        TranscriptEntry::User { text, .. } | TranscriptEntry::System { text, .. } => clamp(text),
        TranscriptEntry::ToolResult { content, .. } => clamp(content),
        TranscriptEntry::Assistant { blocks, .. } => {
            for block in blocks {
                if let TranscriptBlock::Text { text } | TranscriptBlock::Thinking { text } = block {
                    clamp(text);
                }
            }
        }
        TranscriptEntry::Unknown(_) => {}
    }
}

/// `truncateEntries(entries)`: every long text cut. It is the same list when there is none.
#[must_use]
pub fn truncate_entries(mut entries: Entries) -> Entries {
    let is_long = |entry: &TranscriptEntry| spans(entry).any(is_too_long);
    if entries.iter().any(is_long) {
        for entry in Arc::make_mut(&mut entries) {
            clamp_entry(entry);
        }
    }
    entries
}

/// The log beside a SQLite file, when it holds something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSignature {
    pub size: u64,
    pub modified_ns: i128,
}

/// The file a conversation was read from, as it was then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSignature {
    pub source_path: String,
    /// Without the log.
    pub size: u64,
    pub modified_ns: i128,
    pub log: Option<LogSignature>,
}

/// An agent that keeps its conversations in SQLite names the database as their file. A new row goes to the log beside
/// it, and the database itself stays as it was until somebody writes the log back.
fn log_of(files: &dyn Files, source_path: &str) -> Option<LogSignature> {
    let end = source_path.len().checked_sub(".db".len())?;
    let is_database = source_path
        .get(end..)
        .is_some_and(|end| end.eq_ignore_ascii_case(".db"));
    if !is_database {
        return None;
    }
    let stat = files.stat(&format!("{source_path}-wal")).ok()?;
    // To open the database for reading can leave an empty one.
    (stat.size > 0).then_some(LogSignature {
        size: stat.size,
        modified_ns: stat.modified_ns,
    })
}

impl FileSignature {
    fn read(files: &dyn Files, source_path: String) -> Option<Self> {
        let stat = files.stat(&source_path).ok()?;
        Some(Self {
            log: log_of(files, &source_path),
            source_path,
            size: stat.size,
            modified_ns: stat.modified_ns,
        })
    }

    async fn read_unblocked(files: &Arc<dyn Files>, source_path: String) -> Option<Self> {
        let files = Arc::clone(files);
        unblocked(move || Self::read(&*files, source_path)).await
    }

    /// Whether the file is still as it was. It blocks.
    pub(super) fn holds(&self, files: &dyn Files) -> bool {
        Self::read(files, self.source_path.clone()).as_ref() == Some(self)
    }
}

/// `ParsedTranscriptResult`
#[derive(Debug, Clone, PartialEq)]
pub struct CachedTranscript {
    pub entries: Entries,
    pub source_path: Option<String>,
    pub total_position: Option<Number>,
}

#[derive(Clone)]
struct CacheRecord {
    file: FileSignature,
    total_position: Number,
    entries: Entries,
}

type CacheKey = (String, String);

/// The parsed conversations of the app, by session type and the agent's own session id.
pub struct TranscriptCache {
    files: Arc<dyn Files>,
    window_bytes: u64,
    records: Mutex<IndexMap<CacheKey, CacheRecord>>,
}

impl TranscriptCache {
    #[must_use]
    pub fn new(files: Arc<dyn Files>) -> Self {
        Self::with_window(files, MAX_PARSE_SOURCE_BYTES)
    }

    /// For a test whose adapters read less of a file at once: `setParseWindowBytesForTests`.
    #[must_use]
    pub fn with_window(files: Arc<dyn Files>, window_bytes: u64) -> Self {
        Self {
            files,
            window_bytes,
            records: Mutex::default(),
        }
    }

    pub(super) const fn files(&self) -> &Arc<dyn Files> {
        &self.files
    }

    /// `parseWindowBytes()`
    pub(super) const fn window_bytes(&self) -> u64 {
        self.window_bytes
    }

    /// `retainedSourceBytes(fileSize)`: how much of a file its parsed entries can come from. A parser that reads on
    /// behind its window keeps up to two of them.
    #[must_use]
    pub fn retained_source_bytes(&self, file_size: u64) -> u64 {
        file_size.min(2 * self.window_bytes)
    }

    fn touch(&self, key: CacheKey, record: CacheRecord) {
        let options = BoundedLruOptions {
            limit: CACHE_LIMIT,
            byte_budget: CACHE_BYTE_BUDGET,
            size_of: |held: &CacheRecord| self.retained_source_bytes(held.file.size),
            min_retained: 1,
        };
        touch_bounded(&mut lock(&self.records), key, record, &options);
    }

    /// `getCachedTranscript(sessionType, agentSessionId, parse)`: the conversation with its long texts cut. It is
    /// parsed again when its file changed, and the list stays the same one until then.
    ///
    /// # Errors
    ///
    /// The one of `parse`.
    pub async fn get<Parsing>(
        &self,
        session_type: &str,
        agent_session_id: &str,
        parse: impl FnOnce() -> Parsing + Send,
    ) -> Result<CachedTranscript, Caught>
    where
        Parsing: Future<Output = Result<ParsedTranscript, Caught>> + Send,
    {
        let key = (session_type.to_owned(), agent_session_id.to_owned());
        let cached = lock(&self.records).get(&key).cloned();
        let mut before = None;
        if let Some(cached) = cached {
            before =
                FileSignature::read_unblocked(&self.files, cached.file.source_path.clone()).await;
            if before.as_ref() == Some(&cached.file) {
                self.touch(key, cached.clone());
                return Ok(CachedTranscript {
                    entries: cached.entries,
                    source_path: Some(cached.file.source_path),
                    total_position: Some(cached.total_position),
                });
            }
        }
        let parsed = parse().await?;
        let entries = time_sync_work("transcript:truncate", || truncate_entries(parsed.entries));
        let source_path = parsed.source_path;
        let after = match source_path.clone().filter(|path| !path.is_empty()) {
            Some(path) => FileSignature::read_unblocked(&self.files, path).await,
            None => None,
        };
        let mut total_position = parsed.total_position;
        if let Some(after) = after {
            let total_position = *total_position.get_or_insert_with(|| number(after.size));
            // A line that came between the parse and the look after it is in that look and not in the entries. It
            // would stay hidden until the next one, and the last line of a turn has no next one. The first read of a
            // file has only the look after it.
            let file = before
                .filter(|before| before.source_path == after.source_path)
                .unwrap_or(after);
            let record = CacheRecord {
                file,
                total_position,
                entries: Arc::clone(&entries),
            };
            self.touch(key, record);
        } else {
            lock(&self.records).shift_remove(&key);
        }
        Ok(CachedTranscript {
            entries,
            source_path,
            total_position,
        })
    }

    /// `peekCachedFileSignature(sessionType, agentSessionId)`
    #[must_use]
    pub fn signature_of(
        &self,
        session_type: &str,
        agent_session_id: &str,
    ) -> Option<FileSignature> {
        let key = (session_type.to_owned(), agent_session_id.to_owned());
        lock(&self.records)
            .get(&key)
            .map(|record| record.file.clone())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The original cuts the texts of the kinds it knows, and hands any other entry on as it is.
    #[test]
    fn a_long_entry_of_a_kind_nobody_knows_is_not_cut() {
        let long = "a".repeat(MAX_SPAN_CHARS + 1);
        let unknown = TranscriptEntry::Unknown(json!({ "kind": "later", "text": long }));
        let said = TranscriptEntry::User {
            uuid: "u".to_owned(),
            ts: Number::ZERO,
            ts_precision: None,
            text: long.clone(),
            origin: None,
            interrupt: None,
        };

        let cut = truncate_entries(Arc::new(vec![unknown.clone(), said]));

        assert_eq!(cut[0], unknown);
        assert!(spans(&cut[1]).all(|text| text.ends_with("[truncated 1 chars]")));
    }
}
