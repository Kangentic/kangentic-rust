//! The port against the recordings of the original.

mod app_thread;
#[path = "../../../automations/src/tests/bench.rs"]
mod bench;
mod conversations;
mod dictation;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../agent/launch/tests/recordings/fake_disk.rs"]
mod fake_disk;
mod hosts;
mod sessions;
mod sessions_in_app;
mod small;
mod system;
mod tasks;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../helpers/src/tests/world.rs"]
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
