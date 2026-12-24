//! The port against what the original answered.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod antigravity;
mod antigravity_files;
mod antigravity_runs;
mod bench;
#[path = "../../../agent-launch/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
mod qwen;
mod qwen_files;
mod qwen_runs;
mod support;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
