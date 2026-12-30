//! The port against what the original answered.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod bench;
#[path = "../../../../launch/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
mod fake_server;
#[path = "../../../antigravity/tests/recordings/log.rs"]
mod log;
mod opencode;
mod opencode_adapter;
mod opencode_answers;
mod opencode_plugin;
mod opencode_remote;
mod opencode_store;
mod support;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
