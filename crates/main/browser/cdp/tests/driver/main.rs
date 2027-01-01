//! The driver on a page made of a script.
//!
//! The recordings under `fixtures/session-*.json` hold what the original sent to the same page, command by
//! command and millisecond by millisecond.

mod capture;
mod fake_page;
mod letting_go;
mod scenario;
mod screenshot;

use std::sync::Arc;

use fake_page::{FakePage, ReplyRule};
use kangentic_browser_cdp::{EvaluateOptions, PageDriver, fetch_pattern_for_substring};
use kangentic_port_fixtures::load;
use scenario::plays_as_recorded;
use serde_json::json;
use tokio::runtime::Handle;

/// A page can throw something that is no error, and then Chromium names less of it.
#[tokio::test(start_paused = true)]
async fn an_expression_that_threw_says_what_the_page_threw_or_that_it_did() {
    let error = json!({ "text": "Uncaught", "exception": { "description": "Error: no such row" } });
    let cases = [
        (error, "Error: no such row"),
        (json!({ "text": "Uncaught", "exception": {} }), "Uncaught"),
        (json!({}), "evaluation error"),
    ];
    for (details, told) in cases {
        let page = FakePage::new(vec![ReplyRule {
            on: "Runtime.evaluate".to_owned(),
            value: Some(json!({ "exceptionDetails": details, "result": { "value": 1 } })),
            ..ReplyRule::default()
        }]);
        let driver = PageDriver::new(Arc::new(page.clone()), Arc::new(page), Handle::current());
        assert!(driver.attach());
        let answer = driver.evaluate("rows()", EvaluateOptions::default()).await;
        assert_eq!(answer.unwrap_err().to_string(), told);
    }
}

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

/// An action that takes the wrong element, or a hidden twin of the right one, still reports success.
#[tokio::test(start_paused = true)]
async fn finds_an_element_and_reads_it() {
    plays_as_recorded("elements").await;
}

/// An observe tool reaches none of these, and an ambiguous selector touches nothing.
#[tokio::test(start_paused = true)]
async fn moves_the_mouse_as_a_hand_does() {
    plays_as_recorded("mouse").await;
}

/// A key meant for the page must not land in the user's terminal.
#[tokio::test(start_paused = true)]
async fn types_into_the_page_and_nowhere_else() {
    plays_as_recorded("keyboard").await;
}

/// A plan made from a wrong reading gives a tiled or a cropped image.
#[tokio::test(start_paused = true)]
async fn reads_what_a_screenshot_is_planned_from() {
    plays_as_recorded("page-states").await;
}

#[tokio::test(start_paused = true)]
async fn lays_a_page_out_in_a_viewport_of_its_own() {
    plays_as_recorded("session-viewports").await;
}
