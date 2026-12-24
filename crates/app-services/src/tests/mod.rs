//! The port against the recordings of the original.

#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../automations/src/tests/bench.rs"]
mod bench;
mod columns;
mod delivery;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../agent-launch/tests/recordings/fake_disk.rs"]
mod fake_disk;
mod files;
mod hosts;
mod projects;
mod real_git;
mod report;
mod session_files;
mod small;
mod spawns;
mod start_world;
mod task_cleanup;
mod task_git;
mod terminals;
mod world;

use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
