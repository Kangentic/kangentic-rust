//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod agents;
mod browser;
mod command_terminal;
mod config;
mod conversation;
mod git;
mod i18n;
mod js;
mod links;
mod sessions;
mod terminal;
mod windows;
mod workflows;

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

/// An argument that may be `null` or missing.
fn text(case: &Case, index: usize) -> Option<String> {
    case.argument(index)
}
