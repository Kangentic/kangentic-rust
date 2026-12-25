//! The port beside what `fixtures/record.ts` recorded of the original.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod logic;
mod scene;

use kangentic_port_fixtures::Case;

fn load(recording: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording)
}
