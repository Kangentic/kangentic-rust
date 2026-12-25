//! How the conversations get into the index, step by step beside the original.
#![expect(clippy::unwrap_used, reason = "a helper of a test fails it by panicking")]

mod common;

use std::cell::Cell;
use std::sync::Arc;

use common::agents::World;
use common::{RecordedStamps, Shared, Timeline, query};
use kangentic_port_fixtures::load;
use kangentic_search_worker::conversation::indexer::ConversationIndexer;
use kangentic_search_worker::error::WorkerError;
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
        "subagents" => told(indexer.index_subagent_usage(project(2), text(1).unwrap()).await),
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
        database.on(|connection| connection.execute_batch("PRAGMA foreign_keys = OFF").unwrap());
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
