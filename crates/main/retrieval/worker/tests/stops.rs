//! Where a read of the archive or of a conversation cannot go on: it says so, and keeps nothing half.

use std::sync::Arc;

use kangentic_retrieval_worker::archive::{ArchiveReader, TranscriptArchive, read_archived_page};
use kangentic_retrieval_worker::conversation::indexer::{ConversationIndexer, IndexOutcome};
use kangentic_retrieval_worker::conversation::usage::{ConversationUsageStore, SubagentSpawnLink};
use kangentic_shared_types::TranscriptPageDirection;
use serde_json::json;

use crate::common;
use common::agents::World;
use common::{RecordedStamps, Shared, Timeline, query};

fn put(world: &World, path: &str, contents: &str) {
    let step = json!(["file", path, contents, 1]);
    assert!(world.files.step(step.as_array().unwrap()));
}

/// A project with the conversation `c` of the session `s`.
fn project(contents: &str) -> (Shared, World) {
    let database = Shared::project();
    database.on(|connection| {
        connection
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 INSERT INTO sessions
                   (id, task_id, session_type, agent_session_id, command, cwd, started_at)
                   VALUES ('s', 't', 'claude_agent', 'c', 'c', '/w', '2026-12-01T00:00:00.000Z')",
            )
            .unwrap();
    });
    let world = World::default();
    put(&world, "/t/c.jsonl", contents);
    (database, world)
}

fn line() -> String {
    let entry = json!({ "kind": "user", "uuid": "u", "ts": 1, "text": "words" });
    format!("{entry}\n")
}

fn indexer(database: &Shared, world: &World) -> ConversationIndexer<Shared> {
    ConversationIndexer {
        databases: Arc::new(database.clone()),
        agents: world.agents(),
        files: Arc::new(world.files.clone()),
        stamps: Arc::new(RecordedStamps),
        clock: Arc::new(Timeline::default()),
        timer: common::no_timer(),
        window_bytes: 1 << 20,
    }
}

#[tokio::test]
async fn an_archive_whose_columns_are_not_there_says_so_instead_of_showing_a_part() {
    for column in ["payload", "source_end", "piece_count"] {
        let (database, world) = project(&line());
        let archive = TranscriptArchive {
            databases: database.clone(),
            agents: world.agents(),
            files: Arc::new(world.files.clone()),
            window_bytes: 1 << 20,
            stamps: Arc::new(RecordedStamps),
            clock: Arc::new(Timeline::default()),
            reader: ArchiveReader::default(),
        };
        let archived = archive.archive_session("p", "s").await.unwrap();
        assert_eq!(archived.as_str(), "archived");
        let around = TranscriptPageDirection::Around;
        let page = read_archived_page(&database, "c", around, 0).await;
        assert!(page.unwrap().is_some());
        database.on(|connection| {
            connection
                .execute_batch(&format!(
                    "ALTER TABLE transcript_archive_rows RENAME COLUMN {column} TO renamed"
                ))
                .unwrap();
        });
        let reader = ArchiveReader::default();
        let whole = reader.conversation(&database, "c", 1 << 20).await;
        assert!(whole.is_err(), "{column}");
        let page = read_archived_page(&database, "c", around, 0).await;
        assert!(page.is_err(), "{column}");
    }
}

/// The first read of a conversation, and of what its subagents used, when the files cannot be parsed.
#[tokio::test]
async fn a_conversation_that_cannot_be_parsed_is_noted_as_an_error() {
    let (database, world) = project("THROW\n");
    put(&world, "/t/c.jsonl.subagents", "THROW");
    let indexer = indexer(&database, &world);
    assert_eq!(
        indexer.index_session("p", "s").await.unwrap(),
        IndexOutcome::Error
    );
    assert_eq!(
        indexer.index_subagent_usage("p", "s").await.unwrap(),
        IndexOutcome::Error
    );
    let noted = database.on(|connection| {
        query(
            connection,
            "SELECT doc_id, status FROM memory_index_state ORDER BY doc_id",
        )
        .unwrap()
    });
    assert_eq!(
        noted,
        json!([
            { "doc_id": "c", "status": "error" },
            { "doc_id": "c#subagents", "status": "error" },
        ])
    );
}

#[test]
fn spawn_links_that_cannot_be_written_are_an_error() {
    let database = Shared::project();
    let links = [SubagentSpawnLink {
        tool_use_id: "use".to_owned(),
        turn_uuid: "turn".to_owned(),
    }];
    database.on(|connection| {
        let store = ConversationUsageStore::new(connection);
        assert!(store.record_spawn_links(&links, "now").is_ok());
        connection
            .execute_batch("DROP TABLE turn_spawn_links")
            .unwrap();
        assert!(store.record_spawn_links(&links, "now").is_err());
    });
}
