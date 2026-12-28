//! The port beside the original, on what `fixtures/record.ts` recorded.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]
#![expect(
    clippy::unit_arg,
    reason = "an action that gives nothing back is one line of a table"
)]

mod board;
mod fake_window;
mod play;
mod rows;
mod sessions;

use kangentic_port_fixtures::load;
use kangentic_ui_stores_board::{BoardState, SessionState};
use serde_json::json;

#[test]
fn both_states_start_as_the_original() {
    let case = &load(env!("CARGO_MANIFEST_DIR"), "start-state")[0];
    case.assert_returns(
        &json!({ "board": BoardState::default(), "sessions": SessionState::default() }),
    );
}
