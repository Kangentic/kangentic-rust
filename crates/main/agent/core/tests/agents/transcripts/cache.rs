//! When a conversation is read from its file again, with real files.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::adapter::ParsedTranscript;
use kangentic_agent_core::transcripts::{CachedTranscript, TranscriptCache};
use kangentic_shared_types::TranscriptEntry;
use rusqlite::{Connection, OpenFlags};
use serde_json::json;

fn entry(text: &str) -> TranscriptEntry {
    serde_json::from_value(json!({ "kind": "user", "uuid": text, "ts": 1, "text": text }))
        .expect("an entry")
}

fn text_of(entry: &TranscriptEntry) -> &str {
    match entry {
        TranscriptEntry::User { text, .. } => text,
        _ => unreachable!("only messages are written here"),
    }
}

fn texts(read: &CachedTranscript) -> Vec<&str> {
    read.entries.iter().map(text_of).collect()
}

fn append(path: &Path, text: &str) {
    let mut before = fs::read_to_string(path).unwrap_or_default();
    before.push_str(text);
    fs::write(path, before).expect("a file");
}

/// A cache, and how often its conversation was parsed.
struct Reads {
    cache: TranscriptCache,
    parses: AtomicUsize,
}

impl Reads {
    fn new() -> Self {
        Self {
            cache: TranscriptCache::new(Arc::new(SystemFiles)),
            parses: AtomicUsize::new(0),
        }
    }

    fn parses(&self) -> usize {
        self.parses.load(Ordering::SeqCst)
    }

    /// `lines` reads the file, and may do something more once it has.
    async fn read(
        &self,
        path: &Path,
        lines: impl FnOnce() -> Vec<String> + Send,
    ) -> CachedTranscript {
        let parse = || async {
            self.parses.fetch_add(1, Ordering::SeqCst);
            Ok(ParsedTranscript {
                entries: Arc::new(lines().iter().map(|line| entry(line)).collect()),
                source_path: Some(path.to_string_lossy().into_owned()),
                total_position: None,
            })
        };
        let read = self.cache.get("whole_agent", "c1", parse).await;
        read.expect("a conversation")
    }

    async fn read_lines(&self, path: &Path) -> CachedTranscript {
        self.read(path, || lines_of(path)).await
    }
}

fn lines_of(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).expect("a file");
    text.lines().map(str::to_owned).collect()
}

fn size_and_time(path: &Path) -> (u64, std::time::SystemTime) {
    let about = fs::metadata(path).expect("a file");
    (about.len(), about.modified().expect("a time"))
}

/// An agent with a database writes a new message to the log beside it, and the database stays as it was.
#[tokio::test]
async fn a_message_that_is_only_in_the_log_of_a_database_is_read() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("sessions.db");
    let writer = Connection::open(&path).expect("a database");
    writer
        .execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
             CREATE TABLE message (text TEXT); INSERT INTO message VALUES ('first');
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .expect("a table");
    let rows = || {
        let reader =
            Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("a reader");
        let mut statement = reader
            .prepare("SELECT text FROM message ORDER BY rowid")
            .expect("a statement");
        let rows = statement.query_map([], |row| row.get(0)).expect("rows");
        rows.collect::<Result<Vec<String>, _>>().expect("texts")
    };
    let reads = Reads::new();

    let first = reads.read(&path, rows).await;
    let before = size_and_time(&path);
    writer
        .execute("INSERT INTO message VALUES ('second')", [])
        .expect("a row");
    assert_eq!(size_and_time(&path), before, "the database itself changed");
    let second = reads.read(&path, rows).await;
    let third = reads.read(&path, rows).await;

    assert_eq!(texts(&first), ["first"]);
    assert_eq!(texts(&second), ["first", "second"]);
    assert!(Arc::ptr_eq(&second.entries, &third.entries));
    assert_eq!(reads.parses(), 2);
}

/// To open a database for reading can leave an empty log. A file that is no database has none.
#[tokio::test]
async fn an_empty_log_and_the_neighbor_of_another_file_are_no_change() {
    for (name, neighbor, text) in [
        ("sessions.db", "sessions.db-wal", ""),
        ("session.jsonl", "session.jsonl-wal", "a row"),
    ] {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join(name);
        append(&path, "line\n");
        let reads = Reads::new();
        reads.read_lines(&path).await;
        fs::write(folder.path().join(neighbor), text).expect("a file");
        reads.read_lines(&path).await;
        assert_eq!(reads.parses(), 1, "{name}");
    }
}

/// The last line of a turn has no line after it that would show it.
#[tokio::test]
async fn a_line_that_came_while_the_file_was_read_is_there_the_next_time() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("session.jsonl");
    append(&path, "one\n");
    let reads = Reads::new();
    reads.read_lines(&path).await;
    append(&path, "two\n");
    let raced = reads
        .read(&path, || {
            let lines = lines_of(&path);
            append(&path, "three\n");
            lines
        })
        .await;
    let next = reads.read_lines(&path).await;

    assert_eq!(texts(&raced), ["one", "two"]);
    assert_eq!(texts(&next), ["one", "two", "three"]);
    assert_eq!(reads.parses(), 3);
}

/// The signature of the old file would hide every line the new one gets.
#[tokio::test]
async fn a_conversation_that_moved_is_followed_to_its_new_file() {
    let folder = tempfile::tempdir().expect("a folder");
    let old = folder.path().join("old.jsonl");
    let new = folder.path().join("new.jsonl");
    append(&old, "one\n");
    let reads = Reads::new();
    reads.read_lines(&old).await;

    // A change of the old file is what has it read again.
    append(&old, "two\n");
    append(&new, "one\ntwo\n");
    let moved = reads.read_lines(&new).await;
    append(&new, "three\n");
    let grown = reads.read_lines(&new).await;

    assert_eq!(moved.source_path.as_deref(), new.to_str());
    assert_eq!(texts(&grown), ["one", "two", "three"]);
}
