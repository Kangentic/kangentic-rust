//! The port against the recordings of the original.

mod accounts;
mod ask;
mod asked;
#[path = "../../../automations/src/tests/bench.rs"]
mod bench;
mod board;
mod browser;
mod churn;
#[path = "../../task-handlers/src/tests/cleanup_world.rs"]
mod cleanup_world;
mod command_terminals;
mod disk;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../agent/launch/tests/recordings/fake_disk.rs"]
mod fake_disk;
mod files;
mod metrics;
mod names;
mod notices;
mod project_boards;
mod session_manager;
mod settings;
mod small;
mod tasks;
mod wiring;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../task-lifecycle/src/tests/world.rs"]
mod world;

use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
