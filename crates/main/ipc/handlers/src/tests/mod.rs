//! The port against the recordings of the original.

mod account_world;
mod accounts;
mod backlog;
#[path = "../../../../automations/src/tests/bench.rs"]
mod bench;
mod board;
mod browser;
mod browser_payload;
mod churn;
mod command_terminals;
mod detail_ownership;
mod disk;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../../agent/launch/tests/recordings/fake_disk.rs"]
mod fake_disk;
mod metrics;
mod names;
mod notices;
mod settings;
mod small;
mod start_checkout;
mod terminal_world;
mod wiring;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../helpers/src/tests/world.rs"]
mod world;

use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
