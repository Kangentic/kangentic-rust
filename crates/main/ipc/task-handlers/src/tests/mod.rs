//! The port against the recordings of the original.

mod artifacts;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../../automations/src/tests/bench.rs"]
mod bench;
mod directory_move;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../../agent/launch/tests/recordings/fake_disk.rs"]
mod fake_disk;
mod folders;
mod git;
mod leftovers;
mod projects;
mod relocations;
mod resumes;
mod search;
mod sendable;
mod sessions;
mod task_move;
mod windows;
#[expect(dead_code, reason = "app-services uses more of it")]
#[path = "../../../helpers/src/tests/world.rs"]
mod world;

use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
