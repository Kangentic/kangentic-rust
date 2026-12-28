//! The port against what the original did with the same input.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod bridges;
mod gate;
mod gestures;
mod markup;
#[path = "../../../components/common/tests/pieces/mod.rs"]
mod pieces;
mod places;
mod pure;
mod samples;
mod scene;
mod store;
mod task_panels;
mod unsaved_edits;
mod workspaces;

use kangentic_port_fixtures::Case;

fn cases(fixture: &str) -> impl Iterator<Item = Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture).into_iter()
}
