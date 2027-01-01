//! The port answers as the original did, on every recorded case. `fixtures/record.ts` says what was asked.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails its test"
)]

mod agent_pushes;
mod app;
mod app_stores;
mod auto_focus;
mod auto_names;
#[path = "../../../utils/board/tests/recorded/fakes.rs"]
mod board_fakes;
#[path = "../../../hooks/tests/recorded/drawing.rs"]
mod drawing;
mod errors;
mod event_sounds;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../utils/board/tests/recorded/fake_page.rs"]
mod fake_page;
mod fakes;
mod forwards;
mod hooks;
mod idle_toast;
#[path = "../shared/messages.rs"]
mod messages;
mod notices;
mod onboarding;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../utils/text/tests/recorded/page.rs"]
mod page;
#[path = "../../../components/common/tests/pieces/mod.rs"]
mod pieces;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../hooks/tests/recorded/play.rs"]
mod play;
mod popover;
mod project_switch;
mod spinner_wait;
mod start_notices;
mod terminal;
mod terminal_link_handler;
mod terminal_output;
mod terminal_pane;
mod top_board_terminal;
#[path = "../../../hooks/tests/recorded/updates.rs"]
mod updates;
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

/// Every case of a recording in this crate.
fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}
