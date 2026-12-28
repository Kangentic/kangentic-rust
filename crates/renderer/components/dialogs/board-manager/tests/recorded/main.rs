//! The port beside recordings of the original.
#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod automation_drafts;
mod column_drafts;
mod conditions;
#[path = "../../../forms/tests/shared/mod.rs"]
mod dialogs;
mod manager;

use kangentic_port_fixtures::Case;

fn load(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
