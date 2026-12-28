//! The port against recordings of the original.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers here run only in tests"
)]

mod artifact_picture;
mod cookie_jars;
mod fakes;
mod lag;
mod memory;
mod preview;
mod preview_clones;
mod preview_stop;
mod saved_artifacts;
mod scroll_latency;
mod seed_runs;
mod seeds;
mod server;
mod server_scene;
mod terminal;
mod workflow_launch;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
