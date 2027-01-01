//! The port against the recordings of the original.

mod adapters;
mod agents;
mod app_thread;
#[path = "../../../automations/src/tests/bench.rs"]
mod bench;
#[path = "../../task-handlers/src/tests/cleanup_world.rs"]
mod cleanup_world;
mod closing;
mod conversations;
mod counts;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../pop-out/tests/pop_out/desk.rs"]
mod desk;
mod dictation;
mod dictation_parts;
mod ended_tasks;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../agent/launch/tests/recordings/fake_disk.rs"]
mod fake_disk;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../transcription/tests/app/fake_worker.rs"]
mod fake_worker;
mod git_parts;
mod handed_on;
mod hosts;
mod in_app;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../transcription/tests/app/outside.rs"]
mod outside;
mod picker_start;
mod resume_parts;
mod sessions;
mod sessions_in_app;
mod small;
mod system;
mod tasks;
mod window_parts;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../agent/commands/src/tests/workflow_app.rs"]
mod workflow_app;
mod workflow_parts;
mod worktrees;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../task-lifecycle/src/tests/world.rs"]
mod world;

use kangentic_port_fixtures::Case;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use bench::Answer;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}

/// An answer of the app as the port's own type.
fn typed<T: DeserializeOwned>(answer: Value) -> T {
    serde_json::from_value(answer.clone()).unwrap_or_else(|error| panic!("{answer}: {error}"))
}

fn now(answer: impl Serialize) -> Answer {
    Answer::Now(Ok(json!(answer)))
}
