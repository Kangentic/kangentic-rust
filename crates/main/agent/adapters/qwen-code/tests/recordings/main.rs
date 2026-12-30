//! The port against what the original answered.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

#[path = "../../../antigravity/tests/recordings/bench.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod bench;
#[path = "../../../../launch/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
#[path = "../../../antigravity/tests/recordings/log.rs"]
mod log;
mod qwen;
mod qwen_files;
mod qwen_runs;
#[path = "../../../antigravity/tests/recordings/support.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod support;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
