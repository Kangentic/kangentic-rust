//! What the indexer and the archive do when the database fails, or a place may not be read.

use crate::common;

use std::sync::{Arc, Mutex};

use common::agents::World;
use common::{RecordedStamps, Shared, Timeline, query};
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::document_turn;
use kangentic_retrieval_index::store::index_builds::RETRIEVAL_INDEXES;
use kangentic_retrieval_index::store::vec::load_vec_extension;
use kangentic_retrieval_worker::archive::{ArchiveReader, TranscriptArchive};
use kangentic_retrieval_worker::conversation::indexer::{ConversationIndexer, IndexOutcome};
use kangentic_retrieval_worker::worker::upkeep::{
    LegacyTranscripts, after_of, build_indexes_when_quiet, migrate_vec_layout,
};
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Without its paths a stored distribution counts for none.
const STOPPED: &str = r#"{"kind":"wsl","distro":"Stopped","homeUnc":"\\\\wsl$\\Stopped\\home\\dev","uncRoot":"\\\\wsl$\\Stopped"}"#;

/// The lines this thread writes to the log.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<String>>>);

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0 = format!("{} {}={value:?}", self.0, field.name());
    }
}

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = Line(event.metadata().level().to_string());
        event.record(&mut line);
        self.0.lock().unwrap().push(line.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

fn put(world: &World, path: &str, modified_ms: u32, contents: &str) {
    let step = json!(["file", path, contents, modified_ms]);
    assert!(world.files.step(step.as_array().unwrap()));
}

fn write_sql(database: &Shared, sql: &str) {
    database.on(|connection| connection.execute_batch(sql).unwrap());
}

fn rows(database: &Shared, sql: &str) -> Value {
    database.on(|connection| query(connection, sql).unwrap())
}

fn found(database: &Shared, table_and_filter: &str) -> u64 {
    let sql = format!("SELECT count(*) AS found FROM {table_and_filter}");
    rows(database, &sql)[0]["found"].as_u64().unwrap()
}

fn session(database: &Shared, id: &str, conversation: &str, cli_target: Option<&str>) {
    database.on(|connection| {
        connection
            .execute(
                "INSERT INTO sessions
                   (id, task_id, session_type, agent_session_id, command, cwd, started_at, cli_target)
                 VALUES (?1, 't', 'claude_agent', ?2, 'c', '/w', '2026-12-01T00:00:00.000Z', ?3)",
                rusqlite::params![id, conversation, cli_target],
            )
            .unwrap();
    });
}

fn project() -> (Shared, World) {
    let database = Shared::project();
    write_sql(&database, "PRAGMA foreign_keys = OFF");
    (database, World::default())
}

fn indexer(database: &Shared, world: &World, window_bytes: u64) -> ConversationIndexer<Shared> {
    ConversationIndexer {
        databases: Arc::new(database.clone()),
        agents: world.agents(),
        files: Arc::new(world.files.clone()),
        stamps: Arc::new(RecordedStamps),
        clock: Arc::new(Timeline::default()),
        timer: common::no_timer(),
        window_bytes,
    }
}

fn archive(database: &Shared, world: &World) -> TranscriptArchive<Shared> {
    TranscriptArchive {
        databases: database.clone(),
        agents: world.agents(),
        files: Arc::new(world.files.clone()),
        window_bytes: 1 << 20,
        stamps: Arc::new(RecordedStamps),
        clock: Arc::new(Timeline::default()),
        reader: ArchiveReader::default(),
    }
}

fn lines(range: std::ops::Range<usize>) -> String {
    let line = |at: usize| {
        let text = format!("word {at} ").repeat(200);
        let entry = json!({ "kind": "user", "uuid": format!("u{at}"), "ts": at, "text": text });
        format!("{entry}\n")
    };
    range.map(line).collect()
}

/// Reading a stopped distribution would start it.
#[tokio::test]
async fn a_conversation_in_a_stopped_distribution_is_left_where_it_is() {
    let (database, world) = project();
    session(&database, "s", "c", Some(STOPPED));
    write_sql(
        &database,
        &format!(
            "INSERT INTO command_terminal_history
               (agent_session_id, agent_name, cwd, started_at, touched_at, updated_at, cli_target)
             VALUES ('d', 'claude', '/w', '', 'now', '', '{STOPPED}')"
        ),
    );
    put(&world, "/t/c.jsonl", 1, &lines(0..1));
    put(&world, "/t/d.jsonl", 1, &lines(0..1));
    let indexer = indexer(&database, &world, 1 << 20);
    let outcomes = [
        indexer.index_session("p", "s").await.unwrap(),
        indexer.index_command_terminal_conversation("p", "d").await,
        indexer.index_subagent_usage("p", "s").await.unwrap(),
    ];
    assert_eq!(outcomes, [IndexOutcome::Skipped; 3]);
    let archive = archive(&database, &world);
    let archived = archive.archive_session("p", "s").await.unwrap();
    assert_eq!(archived.as_str(), "skipped");
    assert_eq!(archive.sweep("p", &|| true).await.unwrap().archived, 0);
    let asked: Vec<Value> = world.take_asked();
    assert!(
        asked.iter().all(|question| question[0] == "place"),
        "{asked:?}"
    );
    assert_eq!(found(&database, "memory_index_state"), 0);
}

#[tokio::test]
async fn a_terminal_conversation_without_an_id_has_no_file_to_look_for() {
    let (database, world) = project();
    write_sql(
        &database,
        "INSERT INTO command_terminal_history
           (agent_session_id, agent_name, cwd, started_at, touched_at, updated_at)
         VALUES ('', 'claude', '/w', '', 'now', '')",
    );
    let indexer = indexer(&database, &world, 1 << 20);
    let outcome = indexer.index_command_terminal_conversation("p", "").await;
    assert_eq!(outcome, IndexOutcome::MissingSource);
    let asked: Vec<Value> = world.take_asked();
    assert!(
        asked.iter().all(|question| question[0] != "locate"),
        "{asked:?}"
    );
}

/// A document that could not be removed stays listed, so that the next run tries again, and the log names it.
#[tokio::test]
async fn a_deleted_sessions_document_that_will_not_go_is_not_counted_as_removed() {
    let heard = Lines::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening = tracing::subscriber::set_default(heard.clone());
    let (database, world) = project();
    write_sql(
        &database,
        "INSERT INTO memory_index_state (corpus, doc_id, session_id, indexed_at)
           VALUES ('conversation', 'kept-doc', 'gone', '');
         CREATE TRIGGER keep BEFORE DELETE ON memory_index_state
           BEGIN SELECT RAISE(ABORT, 'kept'); END",
    );
    let indexer = indexer(&database, &world, 1 << 20);
    let removed = indexer.purge_deleted_sessions("p", &|| true, false).await;
    assert_eq!(removed, 0);
    assert_eq!(found(&database, "memory_index_state"), 1);
    let said = heard.0.lock().unwrap().join("\n");
    assert!(said.contains("kept-doc failed to remove"), "{said}");
}

/// The index is emptied again the next time, rather than taken for one cut the new way.
#[tokio::test]
async fn a_sweep_that_cannot_note_how_it_cut_the_pieces_reads_nothing() {
    let (database, world) = project();
    session(&database, "s", "c", None);
    put(&world, "/t/c.jsonl", 1, &lines(0..1));
    write_sql(
        &database,
        "CREATE TRIGGER keep BEFORE INSERT ON memory_meta BEGIN SELECT RAISE(ABORT, 'kept'); END",
    );
    let indexer = indexer(&database, &world, 1 << 20);
    assert!(indexer.sweep_project("p", &|| true).await.is_err());
    assert_eq!(found(&database, "memory_chunks"), 0);
}

#[tokio::test]
async fn one_sweep_reads_the_subagents_of_a_hundred_sessions_and_the_next_goes_on() {
    let (database, world) = project();
    let indexer = indexer(&database, &world, 1 << 20);
    // The first sweep empties the index and notes how it cuts.
    indexer.sweep_project("p", &|| true).await.unwrap();
    for at in 0..101 {
        session(&database, &format!("s{at}"), &format!("c{at}"), None);
        // Read already, so that only the subagents are work.
        write_sql(
            &database,
            &format!(
                "INSERT INTO memory_index_state (corpus, doc_id, indexed_at)
                 VALUES ('conversation', 'c{at}', '')"
            ),
        );
    }
    let subagents = "memory_index_state WHERE doc_id LIKE '%#subagents'";
    indexer.sweep_project("p", &|| true).await.unwrap();
    assert_eq!(found(&database, subagents), 100);
    indexer.sweep_project("p", &|| true).await.unwrap();
    assert_eq!(found(&database, subagents), 101);
}

/// A removal made the read start over, and the whole file can no longer be read.
#[tokio::test]
async fn a_second_read_that_fails_is_noted_as_an_error() {
    const WINDOW: u64 = 40_000;
    let (database, world) = project();
    session(&database, "s", "c", None);
    let first = lines(0..100);
    put(&world, "/t/c.jsonl", 1, &first);
    let indexer = indexer(&database, &world, WINDOW);
    indexer.index_session("p", "s").await.unwrap();

    // The first line cannot be read any more. It keeps its length, so that reading on still works.
    let length = first.find('\n').unwrap() + 1;
    let broken = format!(
        "THROW{}{}",
        "\n".repeat(length - 5),
        &lines(0..120)[length..]
    );
    put(&world, "/t/c.jsonl", 2, &broken);
    let removal = document_turn(&database).await;
    let mut reading = std::pin::pin!(indexer.index_session("p", "s"));
    let waits = tokio::time::timeout(std::time::Duration::from_millis(500), &mut reading).await;
    assert!(waits.is_err(), "it has read on, and waits for its turn");
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        store.delete_document("conversation", "c").unwrap();
    });
    drop(removal);
    assert_eq!(reading.await.unwrap(), IndexOutcome::Error);
    assert_eq!(
        found(&database, "memory_index_state WHERE status = 'error'"),
        1
    );
    assert_eq!(found(&database, "memory_chunks"), 0);
}

/// The old text is the only copy until its pieces are written.
#[tokio::test]
async fn an_old_transcript_stays_until_its_pieces_are_written() {
    let (database, _) = project();
    session(&database, "s", "c", None);
    write_sql(
        &database,
        "INSERT INTO session_transcripts (session_id, transcript, created_at, updated_at)
           VALUES ('s', 'words', '', '');
         CREATE TRIGGER keep BEFORE INSERT ON session_transcript_chunks
           BEGIN SELECT RAISE(ABORT, 'kept'); END",
    );
    let clock = Timeline::default();
    let legacy = LegacyTranscripts {
        databases: &database,
        clock: &clock,
        should_continue: &|| true,
        is_closed: &|_| false,
    };
    assert!(legacy.convert("p", &[]).await.is_err());
    assert_eq!(found(&database, "session_transcripts"), 1);
    assert_eq!(found(&database, "session_transcript_chunks"), 0);
}

/// A move that is stopped after the copy goes on the next time, and says what it freed.
#[tokio::test]
async fn a_move_of_the_vectors_that_is_stopped_does_not_switch() {
    let heard = Lines::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening = tracing::subscriber::set_default(heard.clone());
    let database = Shared::project();
    database.on(|connection| {
        load_vec_extension(connection).unwrap();
        connection
            .execute_batch(
                "CREATE VIRTUAL TABLE memory_chunks_vec USING vec0(embedding float[4]);
                 INSERT INTO memory_meta (key, value) VALUES ('vec_dims', '4');
                 INSERT INTO memory_chunks
                   (id, corpus, doc_id, seq, role, text, content_hash, token_estimate, embedded_model,
                    created_at)
                   VALUES (1, 'conversation', 'a', 0, 'user', 'words', 'h', 1, 'm', '');
                 INSERT INTO memory_chunks_vec (rowid, embedding) VALUES (1, '[1,2,3,4]')",
            )
            .unwrap();
    });
    let clock = Timeline::default();
    let asked = std::cell::Cell::new(0);
    let twice = || {
        asked.set(asked.get() + 1);
        asked.get() <= 2
    };
    let stopped = migrate_vec_layout(&database, "p", &clock, twice)
        .await
        .unwrap();
    assert_eq!((stopped.copied, stopped.switched), (1, false));
    let finished = migrate_vec_layout(&database, "p", &clock, || true)
        .await
        .unwrap();
    assert_eq!((finished.copied, finished.switched), (0, true));
    assert!(finished.freed_blocks > 0);
    let said = heard.0.lock().unwrap().join("\n");
    assert!(said.contains("0 copied"), "{said}");
}

/// Someone who never stops writing does not keep an index from being built for ever.
#[tokio::test]
async fn an_index_is_built_after_ten_minutes_also_where_someone_always_writes() {
    let heard = Lines::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening = tracing::subscriber::set_default(heard.clone());
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("p.db");
    Shared::project().on(|connection| {
        connection
            .execute("VACUUM INTO ?", [path.to_str().unwrap()])
            .unwrap();
    });
    let database = Shared::new(rusqlite::Connection::open(&path).unwrap());
    let other = rusqlite::Connection::open(&path).unwrap();
    // One index is left to build, and a write costs no wait for the disk.
    other
        .execute_batch("PRAGMA synchronous=OFF; PRAGMA journal_mode=MEMORY")
        .unwrap();
    for index in &RETRIEVAL_INDEXES[1..] {
        other.execute_batch(index.sql).unwrap();
    }
    other
        .execute_batch(&format!(
            "DROP INDEX IF EXISTS {}",
            RETRIEVAL_INDEXES[0].name
        ))
        .unwrap();
    let written = std::cell::Cell::new(0);
    let and_somebody_writes = || {
        written.set(written.get() + 1);
        // Asked twice in each quarter second, so this writes well within the two seconds of quiet.
        if written.get() % 6 != 0 {
            return true;
        }
        other
            .execute(
                "INSERT OR REPLACE INTO memory_meta (key, value) VALUES ('busy', ?)",
                [written.get()],
            )
            .unwrap();
        true
    };
    let clock = Timeline::default();
    let timer = common::no_timer();
    let (built, ()) = tokio::join!(
        build_indexes_when_quiet(&database, "p", &clock, &timer, and_somebody_writes),
        clock.run(|| false)
    );
    let built = built.unwrap();
    assert_eq!(built.len(), 1);
    assert!(built.iter().all(|index| after_of(index) == "cap"));
    let said = heard.0.lock().unwrap().join("\n");
    assert!(
        said.contains("after the 10 minute wait for quiet ran out"),
        "{said}"
    );
}

/// What could not be written is not taken for archived, so it is read again.
#[tokio::test]
async fn an_archive_that_cannot_be_written_is_an_error_and_is_tried_again() {
    for (broken, mend) in [
        (
            "CREATE TRIGGER keep BEFORE INSERT ON transcript_archive_rows
           BEGIN SELECT RAISE(ABORT, 'kept'); END",
            "DROP TRIGGER keep",
        ),
        (
            "ALTER TABLE transcript_archive_state RENAME COLUMN check_hash TO renamed",
            "ALTER TABLE transcript_archive_state RENAME COLUMN renamed TO check_hash",
        ),
    ] {
        let (database, world) = project();
        session(&database, "s", "c", None);
        put(&world, "/t/c.jsonl", 1, &lines(0..2));
        write_sql(&database, broken);
        let archive = archive(&database, &world);
        let outcome = archive.archive_session("p", "s").await.unwrap();
        assert_eq!(outcome.as_str(), "error", "{broken}");
        assert_eq!(found(&database, "transcript_archive_rows"), 0);
        assert_eq!(
            found(
                &database,
                "transcript_archive_state WHERE resume_offset > 0"
            ),
            0
        );
        write_sql(&database, mend);
        let outcome = archive.archive_session("p", "s").await.unwrap();
        assert_eq!(outcome.as_str(), "archived", "{broken}");
    }
}

#[tokio::test]
async fn an_archive_whose_database_does_not_answer_says_so() {
    let (database, world) = project();
    session(&database, "s", "c", None);
    write_sql(
        &database,
        "ALTER TABLE sessions RENAME COLUMN cli_target TO renamed",
    );
    assert!(
        archive(&database, &world)
            .archive_session("p", "s")
            .await
            .is_err()
    );

    let (database, world) = project();
    write_sql(
        &database,
        "ALTER TABLE transcript_archive_rows RENAME COLUMN agent_session_id TO renamed",
    );
    assert!(
        archive(&database, &world)
            .sweep("p", &|| true)
            .await
            .is_err()
    );

    let (database, world) = project();
    write_sql(
        &database,
        "ALTER TABLE sessions RENAME COLUMN started_at TO renamed",
    );
    assert!(
        archive(&database, &world)
            .sweep("p", &|| true)
            .await
            .is_err()
    );

    // A file that is no database.
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("p.db");
    std::fs::write(&path, "not a database".repeat(100)).unwrap();
    let database = Shared::new(rusqlite::Connection::open(path).unwrap());
    let outcome = archive(&database, &World::default())
        .archive_session("p", "s")
        .await
        .unwrap();
    assert_eq!(outcome.as_str(), "error");
}
