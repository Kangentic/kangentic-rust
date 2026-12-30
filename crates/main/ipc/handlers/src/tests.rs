//! The port against the recordings of the original.

mod account_world;
mod accounts;
mod ask;
mod asked;
mod asked_boards;
mod asked_failures;
mod asked_git;
mod asked_phones;
mod asked_system;
mod asked_windows;
mod backlog;
#[path = "../../../automations/src/tests/bench.rs"]
mod bench;
mod board;
mod board_files;
mod browser;
mod browser_payload;
mod churn;
#[path = "../../task-handlers/src/tests/cleanup_world.rs"]
mod cleanup_world;
mod command_terminals;
mod deleted_tasks;
mod detail_ownership;
mod disk;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../agent/launch/tests/recordings/fake_disk.rs"]
mod fake_disk;
mod files;
mod metrics;
mod names;
mod notices;
mod session_manager;
mod settings;
mod small;
mod start_checkout;
mod terminal_world;
#[path = "../../../boards/shared/src/testing_log.rs"]
mod testing_log;
mod wiring;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../helpers/src/tests/world.rs"]
mod world;

use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
