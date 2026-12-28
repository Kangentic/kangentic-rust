//! How a transcript is cut, the ledger of what each turn used, and the search of the Command Terminals, each compared
//! with the original.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use common::{Shared, query};
use kangentic_port_fixtures::load;
use kangentic_retrieval_worker::conversation::chunker::{CHUNKER_VERSION, chunk_transcript};
use kangentic_retrieval_worker::conversation::terminal_search::search_command_terminal_conversations;
use kangentic_retrieval_worker::conversation::usage::{
    ConversationUsageStore, SubagentSpawnLink, TurnUsageInput, TurnUsageOwner, turn_spawn_links,
    turn_usage_records,
};
use kangentic_shared_types::{Number, TranscriptEntry};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn number(value: &Value) -> Option<Number> {
    value.as_f64().map(Number::new)
}

/// The recording has every number as JavaScript prints it, so `1.0` and `1` are the same.
fn plain(value: Value) -> Value {
    match value {
        Value::Number(number) => json!(Number::new(number.as_f64().unwrap())),
        Value::Array(values) => values.into_iter().map(plain).collect(),
        Value::Object(members) => Value::Object(
            members
                .into_iter()
                .map(|(name, value)| (name, plain(value)))
                .collect(),
        ),
        other => other,
    }
}

#[test]
fn cuts_a_transcript() {
    assert_eq!(CHUNKER_VERSION, 1);
    for case in load(env!("CARGO_MANIFEST_DIR"), "chunk-transcript") {
        let chunks = chunk_transcript(&case.argument::<Vec<TranscriptEntry>>(0));
        let chunks: Vec<Value> = chunks
            .into_iter()
            .map(|chunk| {
                json!({
                    "seq": chunk.seq,
                    "text": chunk.text,
                    "contentHash": chunk.content_hash,
                    "tokenEstimate": chunk.token_estimate,
                    "role": chunk.role,
                    "tsStart": chunk.ts_start,
                    "tsEnd": chunk.ts_end,
                    "turnUuidStart": chunk.turn_uuid_start,
                    "turnUuidEnd": chunk.turn_uuid_end,
                })
            })
            .collect();
        case.assert_returns(&chunks);
    }
}

fn turn_of(turn: &Value) -> TurnUsageInput {
    TurnUsageInput {
        turn_uuid: text(&turn["turnUuid"]).unwrap(),
        ts: number(&turn["ts"]),
        model: text(&turn["model"]),
        usage: serde_json::from_value(turn["usage"].clone()).unwrap(),
        subagent_id: text(&turn["subagentId"]),
        agent_type: text(&turn["agentType"]),
        spawn_depth: number(&turn["spawnDepth"]),
        parent_tool_use_id: text(&turn["parentToolUseId"]),
    }
}

fn link_of(link: &Value) -> SubagentSpawnLink {
    SubagentSpawnLink {
        tool_use_id: text(&link["toolUseId"]).unwrap(),
        turn_uuid: text(&link["turnUuid"]).unwrap(),
    }
}

fn all<T>(values: &Value, read: impl Fn(&Value) -> T) -> Vec<T> {
    values.as_array().unwrap().iter().map(read).collect()
}

#[test]
fn takes_what_each_turn_used() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "turn-usage-records") {
        let records: Vec<Value> = turn_usage_records(&case.argument::<Vec<TranscriptEntry>>(0))
            .into_iter()
            .map(|record| {
                json!({
                    "turnUuid": record.turn_uuid,
                    "ts": record.ts,
                    "model": record.model,
                    "usage": record.usage,
                })
            })
            .collect();
        case.assert_returns(&records);
    }
}

#[test]
fn takes_the_calls_that_start_a_subagent() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "turn-spawn-links") {
        let names = case.argument::<Vec<String>>(1);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let links: Vec<Value> = turn_spawn_links(&case.argument::<Vec<TranscriptEntry>>(0), &names)
            .into_iter()
            .map(|link| json!({ "toolUseId": link.tool_use_id, "turnUuid": link.turn_uuid }))
            .collect();
        case.assert_returns(&links);
    }
}

fn tables(connection: &Connection, columns: &str) -> Value {
    let rows = ["conversation_turn_usage", "turn_spawn_links"].map(|table| {
        query(
            connection,
            &format!("SELECT {columns} FROM {table} ORDER BY rowid"),
        )
        .unwrap()
    });
    json!(rows)
}

#[expect(clippy::panic, reason = "a step the test does not know")]
fn step(connection: &Connection, step: &[Value]) -> Value {
    let store = ConversationUsageStore::new(connection);
    let value = |index: usize| step.get(index).cloned().unwrap_or_default();
    let named = |index: usize| text(&value(index)).unwrap();
    match named(0).as_str() {
        "turns" => {
            let owner = TurnUsageOwner {
                agent_session_id: text(&value(1)["agentSessionId"]),
                session_id: text(&value(1)["sessionId"]),
                task_id: text(&value(1)["taskId"]),
            };
            store
                .record_turns(&owner, &all(&value(2), turn_of), &named(3))
                .unwrap();
            Value::Null
        }
        "links" => {
            store
                .record_spawn_links(&all(&value(1), link_of), &named(2))
                .unwrap();
            Value::Null
        }
        "sql" => {
            connection.execute_batch(&named(1)).unwrap();
            Value::Null
        }
        "forTask" => json!(store.for_task(&named(1)).unwrap()),
        "forSession" => json!(store.for_session(&named(1)).unwrap()),
        "forTurns" => {
            let turns = all(&value(1), |turn| text(turn).unwrap());
            json!(store.for_turns(&turns).unwrap())
        }
        "grouped" => {
            let (cost_since, cost_until) = (text(&value(4)), text(&value(5)));
            let grouped = store.grouped_usage_since(
                number(&value(1)),
                number(&value(2)).unwrap(),
                number(&value(3)),
                cost_since.as_deref(),
                cost_until.as_deref(),
            );
            json!(grouped.unwrap())
        }
        "conversations" => json!(store.task_conversation_usage(&named(1)).unwrap()),
        "byType" => {
            let task = text(&value(3));
            let totals = store.subagent_totals_by_type(
                number(&value(1)),
                number(&value(2)),
                task.as_deref(),
            );
            json!(totals.unwrap())
        }
        "fanOuts" => json!(store.task_fan_outs(&named(1)).unwrap()),
        "earliest" => json!(store.earliest_turn_ms().unwrap()),
        "count" => tables(connection, "COUNT(*) AS found"),
        "rows" => tables(connection, "*"),
        other => panic!("no step {other}"),
    }
}

#[test]
fn keeps_the_ledger() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "usage-ledger") {
        let answers = Shared::project().on(|connection| {
            let steps = case.argument::<Vec<Vec<Value>>>(0);
            steps
                .iter()
                .map(|taken| plain(step(connection, taken)))
                .collect::<Vec<_>>()
        });
        case.assert_returns(&answers);
    }
}

#[test]
fn searches_the_command_terminals() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "terminal-search") {
        let hits = Shared::project().on(|connection| {
            for (index, piece) in case.argument::<Vec<Value>>(0).iter().enumerate() {
                let corpus = piece["corpus"].as_str().unwrap_or("command_terminal");
                connection
                    .execute(
                        "INSERT INTO memory_chunks
                           (corpus, doc_id, seq, agent_session_id, role, text, content_hash, token_estimate, created_at)
                         VALUES (?, ?, 0, ?, 'user', ?, ?, 1, '2026-12-01T00:00:00.000Z')",
                        params![
                            corpus,
                            format!("doc-{index}"),
                            piece["conversation"].as_str(),
                            piece["text"].as_str(),
                            index.to_string(),
                        ],
                    )
                    .unwrap();
            }
            if let Some(before) = case.raw_argument(2).and_then(Value::as_str) {
                connection.execute_batch(before).unwrap();
            }
            search_command_terminal_conversations(connection, &case.argument::<String>(1))
        });
        case.assert_returns(&hits);
    }
}
