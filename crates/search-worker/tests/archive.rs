//! The archive of the conversations, step by step beside the original.
#![expect(clippy::unwrap_used, reason = "a helper of a test fails it by panicking")]

mod common;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

use common::{RecordedStamps, Shared, Timeline, query};
use indexmap::IndexSet;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_port_fixtures::load;
use kangentic_search_worker::agents::{ArchiveAgents, Conversation, ParsedTranscriptWindow, WindowRequest};
use kangentic_search_worker::archive::{
    ArchiveFiles, ArchiveReader, ArchivedConversation, SourceStat, TranscriptArchive, archive_row_line_start,
    read_archived_page,
};
use serde_json::{Value, json};

/// What a file holds, and when that was written.
type FileAt = (Vec<u8>, f64);

/// Files by their path, with the time a step gives them.
#[derive(Clone, Default)]
struct Files(Arc<Mutex<HashMap<String, FileAt>>>);

impl Files {
    fn bytes(&self, path: &str) -> io::Result<Vec<u8>> {
        let files = self.0.lock().unwrap();
        let (bytes, _) = files.get(path).ok_or(io::ErrorKind::NotFound)?;
        Ok(bytes.clone())
    }

    fn put(&self, path: &str, bytes: Vec<u8>, modified_ms: f64) {
        self.0
            .lock()
            .unwrap()
            .insert(path.to_owned(), (bytes, modified_ms));
    }
}

impl ArchiveFiles for Files {
    fn stat(&self, path: &str) -> io::Result<SourceStat> {
        let files = self.0.lock().unwrap();
        let (bytes, modified_ms) = files.get(path).ok_or(io::ErrorKind::NotFound)?;
        Ok(SourceStat {
            size: bytes.len() as u64,
            modified_ms: *modified_ms,
        })
    }

    fn read_at(&self, path: &str, position: u64, length: usize) -> io::Result<Vec<u8>> {
        let start = usize::try_from(position).unwrap();
        let bytes = self.bytes(path)?;
        Ok(bytes.into_iter().skip(start).take(length).collect())
    }
}

fn line_end(bytes: &[u8], from: usize) -> Option<usize> {
    let found = bytes.get(from..)?.iter().position(|byte| *byte == b'\n')?;
    Some(from + found)
}

/// `windowOf` of the recording.
fn window_of(
    bytes: &[u8],
    conversation_id: &str,
    window: WindowRequest,
) -> Result<ParsedTranscriptWindow, Caught> {
    let (total, mut seen) = (bytes.len(), window.attributed_message_ids);
    let start = usize::try_from(window.start_byte).unwrap();
    let stop = total.min(start + usize::try_from(window.max_bytes).unwrap());
    let mut end = bytes[..stop].iter().rposition(|byte| *byte == b'\n');
    if end.is_none_or(|end| end <= start) && stop < total {
        end = line_end(bytes, stop);
    }
    let mut entries = Vec::new();
    let mut position = if start == 0 { 0 } else { start + 1 };
    while let Some(next) = end
        .filter(|end| position < *end)
        .and_then(|_| line_end(bytes, position))
    {
        let text = String::from_utf8_lossy(&bytes[position..next]);
        if text == "THROW" {
            return Err(Caught::named("Error", "bad window"));
        }
        if !text.is_empty() {
            let mut entry: Value = serde_json::from_str(&text).unwrap();
            let members = entry.as_object_mut().unwrap();
            if let Some(Value::String(message)) = members.shift_remove("message")
                && !seen.insert(message)
            {
                members.shift_remove("usage");
            }
            members.insert(
                "origin".to_owned(),
                json!({ "conversationId": conversation_id, "position": position }),
            );
            entries.push(serde_json::from_value(entry).unwrap());
        }
        position = next + 1;
    }
    let next = end.filter(|_| stop < total).unwrap_or(total);
    Ok(ParsedTranscriptWindow {
        entries,
        next_byte_offset: next as u64,
        total_bytes: total as u64,
        attributed_message_ids: seen,
    })
}

/// One agent whose lines are entries already, and one that reads no windows. Notes what it is asked.
struct Agents<'test> {
    files: Files,
    calls: &'test RefCell<Vec<Value>>,
}

fn kind_of(place: Option<&CliPlace>) -> Option<&'static str> {
    place.map(|place| if place.is_wsl() { "wsl" } else { "ssh" })
}

impl ArchiveAgents for Agents<'_> {
    fn reads_windows(&self, session_type: &str) -> bool {
        session_type == "claude_agent"
    }

    async fn locate(&self, _session_type: &str, conversation: &Conversation) -> Option<String> {
        let Conversation {
            agent_session_id: id,
            cwd,
            place,
            reported_path,
        } = conversation;
        self.calls
            .borrow_mut()
            .push(json!(["locate", id, cwd, kind_of(place.as_ref()), reported_path]));
        match id.as_str() {
            "broken" => None,
            "blank" => Some(String::new()),
            _ if reported_path.as_ref().is_some_and(|path| !path.is_empty()) => reported_path.clone(),
            _ => {
                let path = format!("/t/{id}.jsonl");
                (id == "vanished" || self.files.bytes(&path).is_ok()).then_some(path)
            }
        }
    }

    async fn read_window(
        &self,
        _session_type: &str,
        conversation: &Conversation,
        window: WindowRequest,
    ) -> Result<ParsedTranscriptWindow, Caught> {
        let id = &conversation.agent_session_id;
        let seen: &IndexSet<String> = &window.attributed_message_ids;
        self.calls
            .borrow_mut()
            .push(json!(["window", id, window.start_byte, window.max_bytes, seen]));
        let path = conversation
            .reported_path
            .clone()
            .unwrap_or_else(|| format!("/t/{id}.jsonl"));
        window_of(&self.files.bytes(&path).unwrap(), id, window)
    }

    async fn may_read_place(&self, place: Option<&CliPlace>) -> bool {
        self.calls.borrow_mut().push(json!(["place", kind_of(place)]));
        !matches!(place, Some(CliPlace::Wsl(place)) if place.distro == "Stopped")
    }
}

struct World<'test> {
    database: Shared,
    files: Files,
    archive: TranscriptArchive<Shared, Agents<'test>>,
    last_read: RefCell<Option<Arc<ArchivedConversation>>>,
}

impl World<'_> {
    fn rows(&self, sql: &str) -> Value {
        self.database.on(|connection| query(connection, sql).unwrap())
    }

    #[expect(clippy::panic, reason = "a step the test does not know")]
    async fn step(&self, step: &[Value]) -> Value {
        let text = |index: usize| step.get(index).and_then(Value::as_str);
        let number = |index: usize| step[index].as_f64().unwrap();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "whole and small"
        )]
        let bytes = |index: usize| number(index) as u64;
        let project = |index: usize| text(index).unwrap_or("p");
        match text(0).unwrap() {
            "file" => {
                let path = text(1).unwrap();
                match text(2) {
                    Some(contents) => self.files.put(path, contents.into(), number(3)),
                    None => drop(self.files.0.lock().unwrap().remove(path)),
                }
                Value::Null
            }
            "append" => {
                let path = text(1).unwrap();
                let contents = [self.files.bytes(path).unwrap(), text(2).unwrap().into()].concat();
                self.files.put(path, contents, number(3));
                Value::Null
            }
            "sql" => {
                self.database
                    .on(|connection| connection.execute_batch(text(1).unwrap()).unwrap());
                Value::Null
            }
            "archive" => {
                let outcome = self.archive.archive_session(project(2), text(1).unwrap());
                json!(outcome.await.unwrap().as_str())
            }
            "sweep" => {
                let asked = Cell::new(0);
                let should_continue = || {
                    asked.set(asked.get() + 1);
                    asked.get() <= bytes(1)
                };
                let sweep = self.archive.sweep(project(2), &should_continue).await.unwrap();
                json!([{ "archived": sweep.archived, "purged": sweep.purged }, asked.get()])
            }
            "state" => self.rows("SELECT * FROM transcript_archive_state ORDER BY agent_session_id"),
            "rows" => self.rows(
                "SELECT agent_session_id, row_start, piece, piece_count, source_end, entry_count
                 FROM transcript_archive_rows ORDER BY agent_session_id, row_start, piece",
            ),
            "count" => self.rows("SELECT COUNT(*) AS found FROM transcript_archive_rows"),
            "read" => {
                let reader = &self.archive.reader;
                let read = reader.conversation(&self.database, text(1).unwrap(), bytes(2));
                let read = read.await.unwrap();
                let last = self.last_read.replace(read.clone());
                let is_kept = matches!((&read, &last), (Some(read), Some(last)) if Arc::ptr_eq(read, last));
                json!(read.map(|read| (read.entries.to_vec(), read.starts_at, read.total_bytes, is_kept)))
            }
            "page" => {
                let direction = serde_json::from_value(step[2].clone()).unwrap();
                let page = read_archived_page(&self.database, text(1).unwrap(), direction, bytes(3));
                json!(page.await.unwrap().map(|page| json!({
                    "entries": page.entries,
                    "revision": page.revision,
                    "startPosition": page.start_position,
                    "endPosition": page.end_position,
                    "totalPosition": page.total_position,
                    "reachedStart": page.reached_start,
                })))
            }
            "close" => {
                self.database.close();
                Value::Null
            }
            other => panic!("no step {other}"),
        }
    }
}

#[tokio::test]
async fn archives_and_reads_back() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "archive") {
        let calls = RefCell::default();
        let (database, files) = (Shared::project(), Files::default());
        database.on(|connection| connection.execute_batch("PRAGMA foreign_keys = OFF").unwrap());
        let world = World {
            archive: TranscriptArchive {
                databases: database.clone(),
                agents: Agents {
                    files: files.clone(),
                    calls: &calls,
                },
                files: Arc::new(files.clone()),
                window_bytes: case.argument(1),
                stamps: Arc::new(RecordedStamps),
                clock: Arc::new(Timeline::default()),
                reader: ArchiveReader::default(),
            },
            database,
            files,
            last_read: RefCell::default(),
        };
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let answer = world.step(&step).await;
            answers.push((answer, calls.take()));
        }
        case.assert_returns(&answers);
    }
}

#[test]
fn a_row_starts_after_a_line_end() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "row-line-start") {
        case.assert_returns(&archive_row_line_start(case.argument(0)));
    }
}
