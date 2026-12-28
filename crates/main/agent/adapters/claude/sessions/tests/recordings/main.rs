//! The port against what the original answered.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]
#![recursion_limit = "256"]

#[path = "../../../../opencode/tests/recordings/bench.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod bench;
mod claude_adapter;
mod claude_bench;
mod claude_files;
mod claude_launch;
mod claude_models;
mod claude_parsers;
mod computer;
#[path = "../../../adapter/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
#[path = "../../../../opencode/tests/recordings/fake_server.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_server;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
