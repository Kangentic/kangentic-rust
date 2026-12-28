//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod answer;
mod approval;
mod conversation;
mod css;
mod fake_disk;
mod folders;
mod hooks;
mod issues;
mod launch;
mod outside;
mod owner;
mod plan_writer;
mod plans;
mod prompt;
mod prompts;
mod start;
mod task_vars;
mod terminal;
mod terminal_namer;
mod transcripts;

use std::future::Future;

use kangentic_port_fixtures::Case;
use serde::Serialize;

/// Runs `check` on every recorded case.
fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}

/// A recording of values that take no argument.
fn assert_constant(fixture: &str, actual: &impl Serialize) {
    each_case(fixture, |case| case.assert_returns(actual));
}

/// The answer of work that never waits for anything outside the test.
fn finish<Work: Future>(work: Work) -> Work::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(work)
}
