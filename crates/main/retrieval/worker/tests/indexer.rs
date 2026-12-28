//! How the conversations get into the index, step by step beside the original.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::cell::Cell;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use common::agents::World;
use common::{RecordedStamps, Shared, Timeline, query};
use kangentic_port_fixtures::load;
use kangentic_retrieval_index::connection::document_turn;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_worker::conversation::indexer::{ConversationIndexer, IndexOutcome};
use kangentic_retrieval_worker::error::WorkerError;
use serde::Serialize;
use serde_json::{Value, json};

/// What a step answers. The original's text of a failure is not told.
fn told(outcome: Result<impl Serialize, WorkerError>) -> Value {
    outcome.map_or_else(|_| json!("failed"), |outcome| json!(outcome))
}

#[expect(clippy::panic, reason = "a step the test does not know")]
async fn answer(indexer: &ConversationIndexer<Shared>, step: &[Value]) -> Value {
    let database = &indexer.databases;
    let text = |index: usize| step.get(index).and_then(Value::as_str);
    let project = |index: usize| text(index).unwrap_or("p");
    let asked = Cell::new(0);
    let should_continue = || {
        asked.set(asked.get() + 1);
        asked.get() <= step[1].as_u64().unwrap()
    };
    match text(0).unwrap() {
        "sql" => {
            database.on(|connection| connection.execute_batch(text(1).unwrap()).unwrap());
            Value::Null
        }
        "query" => database.on(|connection| query(connection, text(1).unwrap()).unwrap()),
        "session" => told(indexer.index_session(project(2), text(1).unwrap()).await),
        "subagents" => told(
            indexer
                .index_subagent_usage(project(2), text(1).unwrap())
                .await,
        ),
        "terminal" => {
            let read = indexer.index_command_terminal_conversation(project(2), text(1).unwrap());
            json!(read.await)
        }
        "offTask" => {
            let run = serde_json::from_value(step[1].clone()).unwrap();
            json!(indexer.record_off_task_agent_turns(project(2), &run).await)
        }
        "terminals" => {
            indexer
                .sweep_command_terminal_conversations(project(2), &should_continue)
                .await;
            json!(asked.get())
        }
        "sweep" => {
            let swept = indexer.sweep_project(project(2), &should_continue).await;
            told(swept.map(|()| asked.get()))
        }
        "purge" => {
            let from_chunks = step[2].as_bool().unwrap();
            let removed = indexer
                .purge_deleted_sessions(project(3), &should_continue, from_chunks)
                .await;
            json!([removed, asked.get()])
        }
        "close" => {
            database.close();
            Value::Null
        }
        other => panic!("no step {other}"),
    }
}

#[tokio::test]
async fn reads_the_conversations_into_the_index() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "indexer") {
        let (database, world) = (Shared::project(), World::default());
        database.on(|connection| {
            connection
                .execute_batch("PRAGMA foreign_keys = OFF")
                .unwrap()
        });
        let timed = world.clone();
        let indexer = ConversationIndexer {
            databases: Arc::new(database),
            agents: world.agents(),
            files: Arc::new(world.files.clone()),
            stamps: Arc::new(RecordedStamps),
            clock: Arc::new(Timeline::default()),
            timer: Arc::new(move |label, _| timed.ask(json!(["work", label]))),
            window_bytes: case.argument(1),
        };
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let answer = if world.files.step(&step) {
                Value::Null
            } else {
                answer(&indexer, &step).await
            };
            answers.push((answer, world.take_asked()));
        }
        case.assert_returns(&answers);
    }
}

/// The lines of a long conversation.
fn lines(range: std::ops::Range<usize>, word: &str) -> String {
    let line = |at: usize| {
        let text = format!("{word} {at} ").repeat(200);
        let entry = json!({ "kind": "user", "uuid": format!("u{at}"), "ts": at, "text": text });
        format!("{entry}\n")
    };
    range.map(line).collect()
}

fn put(world: &World, modified_ms: u32, contents: &str) {
    let step = json!(["file", "/t/c.jsonl", contents, modified_ms]);
    assert!(world.files.step(step.as_array().unwrap()));
}

fn pieces(database: &Shared) -> u64 {
    let count = "SELECT count(*) AS pieces FROM memory_chunks";
    let counted = database.on(|connection| query(connection, count).unwrap());
    counted[0]["pieces"].as_u64().unwrap()
}

/// A project with one session, whose conversation is `/t/c.jsonl`.
fn one_session(window_bytes: u64) -> (Shared, World, ConversationIndexer<Shared>) {
    let (database, world) = (Shared::project(), World::default());
    database.on(|connection| {
        let session = "PRAGMA foreign_keys = OFF;
             INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, started_at)
             VALUES ('s', 't', 'claude_agent', 'c', 'c', '/w', '2026-12-01T00:00:00.000Z')";
        connection.execute_batch(session).unwrap();
    });
    let indexer = ConversationIndexer {
        databases: Arc::new(database.clone()),
        agents: world.agents(),
        files: Arc::new(world.files.clone()),
        stamps: Arc::new(RecordedStamps),
        clock: Arc::new(Timeline::default()),
        timer: common::no_timer(),
        window_bytes,
    };
    (database, world, indexer)
}

/// What waits while a long conversation is written gets a turn after each transaction, and never finds fewer pieces
/// than there were.
#[tokio::test]
async fn a_search_goes_between_the_pieces_of_a_long_conversation() {
    let (database, world, indexer) = one_session(u64::MAX / 4);
    let pieces = || pieces(&database);
    let read = async |modified_ms: u32, contents: String| {
        put(&world, modified_ms, &contents);
        let mut seen = vec![pieces()];
        let mut reading = std::pin::pin!(indexer.index_session("p", "s"));
        // Each step of the read ends where the worker's thread could begin something else.
        loop {
            let step =
                std::future::poll_fn(|context| Poll::Ready(reading.as_mut().poll(context))).await;
            seen.push(pieces());
            if let Poll::Ready(outcome) = step {
                assert_eq!(outcome.unwrap(), IndexOutcome::Indexed);
                return seen;
            }
            tokio::task::yield_now().await;
        }
    };

    let seen = read(1, lines(0..100, "first")).await;
    let whole = *seen.last().unwrap();
    assert!(whole > 80, "{whole} pieces are not a long conversation");
    let most = seen.windows(2).map(|pair| pair[1] - pair[0]).max();
    assert_eq!(most, Some(16));

    // All of it is another text now, and longer.
    let seen = read(2, lines(0..200, "other")).await;
    assert!(seen.iter().all(|pieces| *pieces >= whole), "{seen:?}");
    assert!(*seen.last().unwrap() > whole + 80);
}

/// The original writes in one go, so nothing can remove the pieces that a read goes on behind.
#[tokio::test]
async fn a_read_that_waited_for_a_removal_writes_all_of_it() {
    const WINDOW: u64 = 40_000;
    let whole = {
        let (database, world, indexer) = one_session(WINDOW);
        put(&world, 2, &lines(0..120, "first"));
        indexer.index_session("p", "s").await.unwrap();
        pieces(&database)
    };
    let (database, world, indexer) = one_session(WINDOW);
    put(&world, 1, &lines(0..100, "first"));
    indexer.index_session("p", "s").await.unwrap();
    put(&world, 2, &lines(0..120, "first"));
    let removal = document_turn(&database).await;
    let mut reading = std::pin::pin!(indexer.index_session("p", "s"));
    let waits = tokio::time::timeout(Duration::from_millis(500), &mut reading).await;
    assert!(
        waits.is_err(),
        "it has read the new lines, and waits for its turn"
    );
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        store.delete_document("conversation", "c").unwrap();
    });
    drop(removal);
    assert_eq!(reading.await.unwrap(), IndexOutcome::Indexed);
    assert_eq!(pieces(&database), whole);
}
