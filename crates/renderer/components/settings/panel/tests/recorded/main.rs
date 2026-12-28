//! The port beside what `fixtures/record.ts` recorded of the original.

#![expect(
    clippy::expect_used,
    reason = "a case that does not read as expected fails its test"
)]

mod charts;
mod settings;
mod stats;

use kangentic_port_fixtures::Case;

fn load(recording: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording)
}

/// For a recording with one case and no arguments.
fn only(recording: &str) -> Case {
    let mut cases = load(recording);
    assert_eq!(cases.len(), 1);
    cases.remove(0)
}
