//! The port against recordings of the original.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers here run only in tests"
)]

mod fakes;
mod lag;
mod memory;
mod preview;
mod scroll_latency;
mod terminal;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
