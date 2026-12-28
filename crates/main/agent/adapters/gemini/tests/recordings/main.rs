//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod computer;
mod failures;
mod fake_disk;
mod gemini_files;
mod gemini_folders;
mod gemini_texts;
mod grok_files;
mod grok_folders;
mod grok_texts;
mod inputs;
mod outside;
mod overlaps;

use std::future::Future;

use kangentic_port_fixtures::Case;
use serde::Serialize;
use serde_json::Value;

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

/// An argument with what `$js` stands for left as it was recorded. `None` for `undefined`.
fn value_argument(case: &Case, index: usize) -> Option<Value> {
    let recorded = case.raw_argument(index)?;
    (recorded.get("$js").and_then(Value::as_str) != Some("undefined")).then(|| recorded.clone())
}

/// The answer of work that never waits for anything outside the test.
fn finish<Work: Future>(work: Work) -> Work::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(work)
}

/// The same, with time that passes at once when every task waits.
fn finish_paused<Work: Future>(work: Work) -> Work::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(work)
}
