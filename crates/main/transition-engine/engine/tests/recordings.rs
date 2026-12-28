//! Every recorded call of the originals, made again on the port.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

#[path = "recordings/automations.rs"]
mod automations;
#[path = "recordings/cleanup.rs"]
mod cleanup;
#[path = "recordings/cleanup_world.rs"]
mod cleanup_world;
#[path = "recordings/columns.rs"]
mod columns;
#[path = "recordings/delivery.rs"]
mod delivery;
#[path = "recordings/disk.rs"]
mod disk;
#[path = "recordings/engine.rs"]
mod engine;
#[path = "recordings/harness.rs"]
mod harness;
#[path = "recordings/hosts.rs"]
mod hosts;
#[path = "recordings/prompts.rs"]
mod prompts;
#[path = "recordings/pruning.rs"]
mod pruning;
#[path = "recordings/resumes.rs"]
mod resumes;
#[path = "recordings/starts.rs"]
mod starts;
#[path = "recordings/worktrees.rs"]
mod worktrees;

use kangentic_port_fixtures::Case;

fn cases(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
