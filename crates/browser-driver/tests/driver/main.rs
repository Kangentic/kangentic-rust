//! The driver on a page made of a script.
//!
//! The recordings under `fixtures/session-*.json` hold what the original sent to the same page, command by
//! command and millisecond by millisecond.
#![expect(clippy::panic, clippy::unwrap_used, reason = "a test fails by panicking")]

mod fake_page;
mod scenario;

use kangentic_browser_driver::fetch_pattern_for_substring;
use kangentic_port_fixtures::load;
use scenario::plays_as_recorded;

#[test]
fn escapes_the_wildcards_of_a_request_pattern() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "fetch-pattern") {
        case.assert_returns(&fetch_pattern_for_substring(&case.argument::<String>(0)));
    }
}

/// Each session starts over, except that one the browser ended still hears the next, as in the original.
#[tokio::test(start_paused = true)]
async fn attaches_and_detaches() {
    plays_as_recorded("session-attaching").await;
}

/// A dialog nobody answers blocks the user's page for good, so every one is answered.
#[tokio::test(start_paused = true)]
async fn keeps_what_the_page_said_and_answers_its_dialogs() {
    plays_as_recorded("session-events").await;
}

/// A paused request that is never sent on hangs the user's page.
#[tokio::test(start_paused = true)]
async fn slows_a_page_and_lets_it_go() {
    plays_as_recorded("session-throttling").await;
}

#[tokio::test(start_paused = true)]
async fn slows_the_frames_of_a_page() {
    plays_as_recorded("session-frames").await;
}

#[tokio::test(start_paused = true)]
async fn stands_in_for_passkeys() {
    plays_as_recorded("session-passkeys").await;
}

#[tokio::test(start_paused = true)]
async fn lays_a_page_out_in_a_viewport_of_its_own() {
    plays_as_recorded("session-viewports").await;
}
