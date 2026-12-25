//! The port against the recordings of the original.

mod backlog;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../automations/src/tests/bench.rs"]
mod bench;
mod board;
mod browser;
mod browser_payload;
mod churn;
mod detail_ownership;
mod disk;
mod metrics;
mod notices;
mod settings;
mod small;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../app-services/src/tests/world.rs"]
mod world;

use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
