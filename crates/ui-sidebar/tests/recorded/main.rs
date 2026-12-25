//! The port beside recordings of the original.
#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod automation_drafts;
mod column_drafts;
mod completed_tasks;
mod conditions;
#[path = "../../../ui-dialogs/tests/drawn/mod.rs"]
mod drawn;
mod manager;
mod markup;
#[path = "../../../ui-dialogs/tests/send/mod.rs"]
mod send;
#[path = "../shared/mod.rs"]
mod shared;
mod sidebar_drop;

use kangentic_port_fixtures::Case;

fn load(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
