//! The port answers as the original did, on every recorded case. `fixtures/record.ts` says what was asked.

#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails its test"
)]

mod accounts;
mod board;
mod drop;
mod fake_page;
mod fakes;
mod fields;
mod focus;
mod formats;
mod keys;
mod panels;
mod progress;
mod shared_state;
mod terminal_grids;
mod text;
mod window;

use kangentic_port_fixtures::Case;
use serde::Serialize;

fn cases(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in cases(fixture) {
        case.assert_returns(&port(&case));
    }
}
