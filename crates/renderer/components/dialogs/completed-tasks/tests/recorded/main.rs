//! The port beside recordings of the original.

mod completed_tasks;
#[expect(
    clippy::expect_used,
    reason = "markup that does not read fails its test"
)]
#[path = "../../../forms/tests/drawn/mod.rs"]
mod drawn;

use kangentic_port_fixtures::Case;

fn load(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
