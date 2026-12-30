//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

#[path = "../../../../accounts/tests/recordings/agent.rs"]
#[expect(dead_code, reason = "a test of the accounts needs the rest")]
mod agent;
#[path = "../../../../agent/launch/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
#[path = "../../../../accounts/tests/recordings/script.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod script;
mod startup;
mod startup_worktrees;
mod turns;
#[path = "../../../../agent/commands/src/tests/workflow_app.rs"]
#[expect(
    dead_code,
    clippy::panic,
    reason = "these tests need less of it, and a helper of it panics to fail a test"
)]
mod workflow_app;

use std::sync::{Mutex, MutexGuard, PoisonError};

use kangentic_port_fixtures::Case;

/// Runs `check` on every recorded case.
fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}

fn lock<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
