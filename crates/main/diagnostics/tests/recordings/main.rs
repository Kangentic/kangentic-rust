//! The port against recordings of the original.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers here run only in tests"
)]

mod append_queue;
mod census_reports;
mod crashes;
mod facts;
mod health;
mod lag;
mod lines;
mod logs;
mod memory;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
