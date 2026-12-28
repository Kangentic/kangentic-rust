//! The port against what the original answered.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

#[path = "../../../opencode/tests/recordings/bench.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod bench;
#[path = "../../../claude/adapter/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
#[path = "../../../opencode/tests/recordings/fake_server.rs"]
mod fake_server;
mod kilo;
mod kilo_adapter;
#[path = "../../../opencode/tests/recordings/support.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod support;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// A recording of OpenCode, whose database Kilo keeps.
fn load_open_code(fixture: &str) -> Vec<Case> {
    let crate_directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../opencode");
    kangentic_port_fixtures::load(crate_directory, fixture)
}
