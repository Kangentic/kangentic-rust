//! The port beside what `fixtures/record.ts` recorded of the original.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod canvas;
mod logic;
#[path = "../../examples/pages/look.rs"]
mod look;
mod markup;
#[path = "../../examples/pages/quiet_app.rs"]
mod quiet_app;
mod scene;

use kangentic_port_fixtures::Case;

fn load(recording: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording)
}
