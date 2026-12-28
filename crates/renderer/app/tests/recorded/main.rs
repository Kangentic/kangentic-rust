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
mod forwards;
mod hooks;
#[path = "../shared/messages.rs"]
mod messages;
mod onboarding;
#[path = "../../../components/common/tests/pieces/mod.rs"]
mod pieces;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../hooks/tests/recorded/play.rs"]
mod play;
mod popover;
mod project_switch;
mod terminal;
mod terminal_pane;
#[path = "../shared/window.rs"]
mod window;

use kangentic_port_fixtures::Case;
use serde::Serialize;
use serde_json::{Value, json};

/// The lines of a scene, with what it left unhandled as a last answer of its own. `fixtures/record/unhandled.ts` says
/// why.
fn with_unhandled(mut lines: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    let mut unhandled = vec![json!("unhandled")];
    for step in &mut lines {
        step.retain(|line| {
            let is_left = line[0] == "unhandled";
            if is_left {
                unhandled.push(line[1].clone());
            }
            !is_left
        });
    }
    if unhandled.len() > 1 {
        lines.push(unhandled);
    }
    lines
}

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}
