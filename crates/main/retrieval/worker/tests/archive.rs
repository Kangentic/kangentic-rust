//! The archive of the conversations, step by step beside the original.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use common::agents::World as Agents;
use common::{RecordedStamps, Shared, Timeline, query};
use kangentic_port_fixtures::load;
use kangentic_retrieval_worker::archive::{
    ArchiveReader, ArchivedConversation, TranscriptArchive, archive_row_line_start,
    read_archived_page,
};
use serde_json::{Value, json};

struct World {
    database: Shared,
    archive: TranscriptArchive<Shared>,
    last_read: RefCell<Option<Arc<ArchivedConversation>>>,
}

impl World {
    fn rows(&self, sql: &str) -> Value {
        self.database
            .on(|connection| query(connection, sql).unwrap())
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
                let sweep = self
                    .archive
                    .sweep(project(2), &should_continue)
                    .await
                    .unwrap();
                json!([{ "archived": sweep.archived, "purged": sweep.purged }, asked.get()])
            }
            "state" => {
                self.rows("SELECT * FROM transcript_archive_state ORDER BY agent_session_id")
            }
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
                let is_kept =
                    matches!((&read, &last), (Some(read), Some(last)) if Arc::ptr_eq(read, last));
                json!(read.map(|read| (
                    read.entries.to_vec(),
                    read.starts_at,
                    read.total_bytes,
                    is_kept
                )))
            }
            "page" => {
                let direction = serde_json::from_value(step[2].clone()).unwrap();
                let page =
                    read_archived_page(&self.database, text(1).unwrap(), direction, bytes(3));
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
        let (database, agents) = (Shared::project(), Agents::default());
        database.on(|connection| {
            connection
                .execute_batch("PRAGMA foreign_keys = OFF")
                .unwrap()
        });
        let world = World {
            archive: TranscriptArchive {
                databases: database.clone(),
                agents: agents.agents(),
                files: Arc::new(agents.files.clone()),
                window_bytes: case.argument(1),
                stamps: Arc::new(RecordedStamps),
                clock: Arc::new(Timeline::default()),
                reader: ArchiveReader::default(),
            },
            database,
            last_read: RefCell::default(),
        };
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let answer = if agents.files.step(&step) {
                Value::Null
            } else {
                world.step(&step).await
            };
            answers.push((answer, agents.take_asked()));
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
