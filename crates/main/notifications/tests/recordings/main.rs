//! The port against what the original answered.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod custom_sound;
#[path = "../../../agent/adapters/claude/adapter/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
