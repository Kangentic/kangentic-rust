//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

#[expect(dead_code, reason = "the start of a project needs the rest")]
mod agent;
mod continuation;
#[path = "../../../agent/launch/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
mod folder;
mod links;
mod lists;
mod login;
mod order_follow;
mod report;
mod script;
mod service;
mod session_move;
mod task_switch;
mod usage;

use std::sync::{Mutex, MutexGuard, PoisonError};

use kangentic_port_fixtures::Case;
use kangentic_shared_types::Number;

/// Runs `check` on every recorded case.
fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}

/// The second every sample of `fixtures/record/samples.ts` is made for.
const NOW_SECONDS: Number = Number::new(1_800_000_000.0);

fn lock<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
