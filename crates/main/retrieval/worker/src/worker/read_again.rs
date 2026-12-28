//! The conversations that the tools read last.
//!
//! An agent's reader goes on behind what it read when a conversation has grown, and reads one that did not from its start.
//! Agents ask for the same conversation again and again: its end, then a search, then the turns around a hit.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_core::adapter::{Asked, Conversation, ParsedTranscript};
use kangentic_agent_core::transcripts::truncate_entries;
use kangentic_analytics::analytics::caught::Caught;

use crate::lock;

const KEPT: usize = 4;
/// How large their files may be together. The parsed text takes about as much memory again.
const KEPT_BYTES: u64 = 64 * 1024 * 1024;
/// A file that changed less than this before it was read can have changed while it was read.
const AT_REST_MS: i64 = 2000;

/// What a file is known by.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified_ns: i128,
}

#[derive(Clone)]
struct Kept {
    session_type: String,
    /// With all that says where it is, because it can move.
    conversation: Conversation,
    path: String,
    stamp: Stamp,
    /// With the long texts cut.
    parsed: ParsedTranscript,
}

pub(super) struct ReadAgain {
    files: Arc<dyn Files>,
    clock: Arc<dyn Clock>,
    /// The newest is first.
    kept: Mutex<VecDeque<Kept>>,
}

impl ReadAgain {
    pub(super) fn new(files: Arc<dyn Files>, clock: Arc<dyn Clock>) -> Self {
        Self {
            files,
            clock,
            kept: Mutex::default(),
        }
    }

    /// The conversation with its long texts cut. `parse` is asked unless its file is still the one of the last read.
    pub(super) async fn read(
        &self,
        session_type: &str,
        conversation: Conversation,
        parse: Asked<ParsedTranscript>,
    ) -> Result<ParsedTranscript, Caught> {
        let is_it =
            |kept: &Kept| kept.session_type == session_type && kept.conversation == conversation;
        let known = lock(&self.kept).iter().find(|kept| is_it(kept)).cloned();
        if let Some(known) = known
            && self.stamp(&known.path).await.as_ref() == Some(&known.stamp)
        {
            return Ok(known.parsed);
        }
        let began = self.clock.now_ms();
        let read = parse.await?;
        let parsed = ParsedTranscript {
            entries: truncate_entries(read.entries),
            ..read
        };
        // A place of another system has a clock of its own, and a store with a position of its own is more than one file.
        let is_plain_file = conversation.place.is_none() && parsed.total_position.is_none();
        let path = parsed.source_path.clone().filter(|_| is_plain_file);
        let stamp = match &path {
            Some(path) => self.stamp(path).await,
            None => None,
        };
        let at_rest_before = i128::from(began - AT_REST_MS) * 1_000_000;
        // A read that failed gives nothing too, and the next one can find something.
        let is_read = !parsed.entries.is_empty();
        let stamp = stamp.filter(|stamp| is_read && stamp.modified_ns < at_rest_before);
        let mut kept = lock(&self.kept);
        kept.retain(|kept| !is_it(kept));
        if let (Some(path), Some(stamp)) = (path, stamp) {
            kept.push_front(Kept {
                session_type: session_type.to_owned(),
                conversation: conversation.clone(),
                path,
                stamp,
                parsed: parsed.clone(),
            });
            kept.truncate(KEPT);
            while kept.iter().map(|kept| kept.stamp.size).sum::<u64>() > KEPT_BYTES {
                kept.pop_back();
            }
        }
        Ok(parsed)
    }

    async fn stamp(&self, path: &str) -> Option<Stamp> {
        let (files, path) = (Arc::clone(&self.files), path.to_owned());
        let stat = tokio::task::spawn_blocking(move || files.stat(&path).ok()).await;
        let stat = stat
            .ok()
            .flatten()
            .filter(|stat| stat.kind == EntryKind::File)?;
        Some(Stamp {
            size: stat.size,
            modified_ns: stat.modified_ns,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    use kangentic_agent_common::clock::SystemClock;
    use kangentic_agent_common::files::SystemFiles;
    use kangentic_shared_types::TranscriptEntry;
    use serde_json::json;

    use super::*;

    /// Each line of the file is one message.
    fn parse(path: &Path, reads: &Arc<AtomicUsize>) -> Asked<ParsedTranscript> {
        let (path, reads) = (path.to_path_buf(), Arc::clone(reads));
        Box::pin(async move {
            reads.fetch_add(1, Ordering::Relaxed);
            let text = std::fs::read_to_string(&path).unwrap();
            let entry = |line: &str| -> TranscriptEntry {
                serde_json::from_value(
                    json!({ "kind": "user", "uuid": line, "ts": 0, "text": line }),
                )
                .unwrap()
            };
            Ok(ParsedTranscript {
                entries: Arc::new(text.lines().map(entry).collect()),
                source_path: Some(path.to_string_lossy().into_owned()),
                total_position: None,
            })
        })
    }

    fn write(path: &Path, text: &str, age: Duration) {
        write_at(path, text, SystemTime::now() - age);
    }

    fn write_at(path: &Path, text: &str, modified: SystemTime) {
        std::fs::write(path, text).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(modified).unwrap();
    }

    #[tokio::test]
    async fn a_conversation_at_rest_is_read_once_and_one_that_changed_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("conversation.jsonl");
        let again = ReadAgain::new(Arc::new(SystemFiles), Arc::new(SystemClock));
        let reads = Arc::<AtomicUsize>::default();
        let conversation = Conversation::new("one", "/mock/project");
        let read = async |conversation: &Conversation| {
            let parsed = again.read("claude_agent", conversation.clone(), parse(&path, &reads));
            (
                parsed.await.unwrap().entries.len(),
                reads.load(Ordering::Relaxed),
            )
        };

        write(&path, "a\nb\n", Duration::from_secs(60));
        assert_eq!(read(&conversation).await, (2, 1));
        assert_eq!(read(&conversation).await, (2, 1));
        // The same session in another folder can have another file.
        assert_eq!(read(&Conversation::new("one", "/mock/other")).await, (2, 2));

        // While somebody writes to it, each call reads it.
        write_at(
            &path,
            "a\nb\nc\n",
            SystemTime::now() + Duration::from_secs(60),
        );
        assert_eq!(read(&conversation).await, (3, 3));
        assert_eq!(read(&conversation).await, (3, 4));
        write(&path, "a\nb\nd\n", Duration::from_secs(30));
        assert_eq!(read(&conversation).await, (3, 5));
        assert_eq!(read(&conversation).await, (3, 5));

        // Nothing was read, which can be the fault of the read.
        write(&path, "", Duration::from_secs(40));
        assert_eq!(read(&conversation).await, (0, 6));
        assert_eq!(read(&conversation).await, (0, 7));
    }

    #[tokio::test]
    async fn a_very_large_conversation_is_not_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("conversation.jsonl");
        write(&path, "a\n", Duration::from_secs(60));
        // The rest of the file holds nothing, and no reader here looks at it.
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_len(KEPT_BYTES + 1).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        drop(file);
        let again = ReadAgain::new(Arc::new(SystemFiles), Arc::new(SystemClock));
        let conversation = Conversation::new("one", "/mock/project");
        let source_path = Some(path.to_string_lossy().into_owned());
        let entry = json!({ "kind": "user", "uuid": "a", "ts": 0, "text": "a" });
        let entry: TranscriptEntry = serde_json::from_value(entry).unwrap();
        let parsed = ParsedTranscript {
            entries: Arc::new(vec![entry]),
            source_path,
            total_position: None,
        };
        let parse = Box::pin(std::future::ready(Ok(parsed)));
        again
            .read("claude_agent", conversation, parse)
            .await
            .unwrap();
        assert!(lock(&again.kept).is_empty());
    }

    #[tokio::test]
    async fn a_long_text_is_cut_once() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("conversation.jsonl");
        write(&path, &"x".repeat(30_000), Duration::from_secs(60));
        let again = ReadAgain::new(Arc::new(SystemFiles), Arc::new(SystemClock));
        let reads = Arc::<AtomicUsize>::default();
        let conversation = Conversation::new("one", "/mock/project");
        let mut texts = Vec::new();
        for _ in 0..2 {
            let parsed = again.read("claude_agent", conversation.clone(), parse(&path, &reads));
            let Some(TranscriptEntry::User { text, .. }) =
                parsed.await.unwrap().entries.first().cloned()
            else {
                panic!("no message");
            };
            texts.push(text);
        }
        assert!(
            texts[0].ends_with("[truncated 10000 chars]"),
            "{}",
            texts[0].len()
        );
        assert_eq!(texts[0], texts[1]);
    }
}
