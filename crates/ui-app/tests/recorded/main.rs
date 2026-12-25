//! The port answers as the original did, on every recorded case. `fixtures/record.ts` says what was asked.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails its test"
)]

mod app;
mod app_stores;
mod errors;
mod fakes;
mod hooks;
mod index;
#[path = "../shared/messages.rs"]
mod messages;
mod onboarding;
#[path = "../../../ui-common/tests/pieces/mod.rs"]
mod pieces;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../ui-hooks/tests/recorded/play.rs"]
mod play;
mod popover;
mod project_switch;
mod terminal;
mod terminal_pane;

use kangentic_port_fixtures::Case;
use serde::Serialize;

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}
