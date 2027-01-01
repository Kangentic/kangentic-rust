//! The port answers as the original did, on every recorded case. `fixtures/record.ts` says what was asked.

#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails its test"
)]

mod at_once;
mod branches;
mod cycle_targets;
mod data;
mod dictation;
mod dictation_hold;
mod drag;
mod drawing;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../utils/board/tests/recorded/fake_page.rs"]
mod fake_page;
mod fakes;
mod keys;
mod leftovers;
mod panels;
mod play;
mod reactive;
mod samples;
mod sessions;
mod sync;
mod terminal;
mod terminal_visibility;
mod texts;
mod times;
mod updates;

use kangentic_port_fixtures::Case;
use serde::Serialize;

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}
