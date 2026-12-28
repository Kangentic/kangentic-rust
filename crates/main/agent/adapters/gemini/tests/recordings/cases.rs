//! How a recording is compared.

use std::future::Future;

use kangentic_port_fixtures::Case;
use serde::Serialize;
use serde_json::Value;

/// Runs `check` on every recorded case.
pub fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}

/// A recording of values that take no argument.
pub fn assert_constant(fixture: &str, actual: &impl Serialize) {
    each_case(fixture, |case| case.assert_returns(actual));
}

/// An argument with what `$js` stands for left as it was recorded. `None` for `undefined`.
pub fn value_argument(case: &Case, index: usize) -> Option<Value> {
    let recorded = case.raw_argument(index)?;
    (recorded.get("$js").and_then(Value::as_str) != Some("undefined")).then(|| recorded.clone())
}

/// The answer of work that never waits for anything outside the test.
pub fn finish<Work: Future>(work: Work) -> Work::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(work)
}

/// The same, with time that passes at once when every task waits.
pub fn finish_paused<Work: Future>(work: Work) -> Work::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(work)
}
