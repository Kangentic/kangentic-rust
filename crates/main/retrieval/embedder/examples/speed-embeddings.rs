//! The port's half of `node scripts/port-speed.mjs embeddings`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use jiff::tz::TimeZone;
use kangentic_retrieval_embedder::code::code_chunks;
use kangentic_retrieval_embedder::task::{TaskRecordSource, task_record_chunks};
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_speed_kit::{Counted, Speed};
use serde::Deserialize;

#[global_allocator]
static COUNTED: Counted = Counted;

#[derive(Deserialize)]
struct File {
    path: String,
    text: String,
}

#[derive(Deserialize)]
struct Records {
    files: Vec<File>,
    tasks: Vec<TaskRecordSource>,
}

/// Each hash is over the text of its passage, so their starts say that the cuts are the same.
fn cuts(passages: &[ChunkInput]) -> String {
    let tokens: i64 = passages.iter().map(|passage| passage.token_estimate).sum();
    let hashes: String = passages
        .iter()
        .map(|passage| &passage.content_hash[..4])
        .collect();
    format!("{} {tokens} {hashes}", passages.len())
}

fn main() {
    let speed = Speed::start();
    let Records { files, tasks } = serde_json::from_str(&speed.read("records.json")).unwrap();
    speed.case(
        "cut 5 source files into passages",
        || {
            files
                .iter()
                .flat_map(|file| code_chunks(&file.path, &file.text))
                .collect::<Vec<_>>()
        },
        |passages| cuts(passages),
    );
    speed.case(
        "cut 200 tasks into passages",
        || {
            let passages = tasks
                .iter()
                .flat_map(|task| task_record_chunks(task, &TimeZone::UTC));
            passages.collect::<Vec<_>>()
        },
        |passages| cuts(passages),
    );
}
