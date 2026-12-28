//! The port beside what `fixtures/record.ts` recorded of the original.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod body;
mod canvas;
#[path = "../../examples/pages/cases.rs"]
mod cases;
mod chat;
mod logic;
#[path = "../../examples/pages/look.rs"]
mod look;
mod markup;
mod panels;
#[path = "../../examples/pages/quiet_app/mod.rs"]
#[expect(
    dead_code,
    reason = "the walks also give answers and hear what was asked"
)]
mod quiet_app;
mod scene;

use kangentic_port_fixtures::Case;

fn load(recording: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording)
}
