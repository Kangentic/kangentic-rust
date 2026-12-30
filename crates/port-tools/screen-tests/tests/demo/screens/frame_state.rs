//! What `state=` may hold. A frame that cannot show what its address asks for says so, and does not show something else.
use std::time::Duration;

use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::frame::{Demo, encode_state};
use crate::locator::Find;
use crate::page::page_errors;
use crate::runner::File;
use crate::scenes::{id, list, text};

pub const FILE: File = File::free(&[
    (
        "loop=1 and still=1 together are refused rather than silently reconciled",
        still_and_loop,
    ),
    (
        "a state= blob carrying a pointer gesture as a step is refused",
        pointer_gesture,
    ),
    (
        "a state= blob naming only part of a nested config block is refused",
        part_of_a_block,
    ),
    (
        "a state= blob that resumes a stopped session is refused",
        stopped_and_resuming,
    ),
    (
        "a state= blob patching a session the sample install does not seed throws rather than silently no-op-ing",
        unknown_session,
    ),
])
.lasting(Duration::from_secs(30));

/// Goes to a still frame with this state, and does not wait for it.
#[track_caller]
fn goto_state(demo: &Demo, state: &Value) {
    let state = encode_state(state);
    demo.goto(&[("state", &state), ("embed", "1"), ("still", "1")]);
}

/// The same way with a state that is right, so that a refusal before it was about the state.
#[track_caller]
fn starts_with(demo: &Demo, state: &Value) {
    goto_state(demo, state);
    demo.wait_ready();
    expect(&demo.error_card()).to_have_count(0);
    expect(&demo.root()).to_have_attribute("data-demo-scene", "state");
}

/// The card says all of these words, and the frame is never ready.
#[track_caller]
fn refuses(demo: &Demo, words: &[&str]) {
    expect(&demo.error_card()).to_be_visible();
    for words in words {
        expect(&demo.error_card()).to_contain_text(*words);
    }
    expect(&demo.root())
        .not()
        .to_have_some_attribute("data-demo-ready");
}

/// Looked at only after the card is there, because a board would come before it.
#[track_caller]
fn has_no_board(demo: &Demo) {
    expect(&demo.page.locator("[data-swimlane-name]")).to_have_count(0);
}

fn still_and_loop() {
    let demo = Demo::open();
    demo.goto(&[
        ("view", "monitor"),
        ("embed", "1"),
        ("still", "1"),
        ("loop", "1"),
    ]);
    expect(&demo.error_card()).to_be_visible();
    expect(&demo.error_card()).to_contain_text("a still frame has no replay to loop");
}

/// The step has a click too. With the gesture alone it would be refused for having nothing to do.
fn pointer_gesture() {
    let demo = Demo::open();
    let lane = "[data-swimlane-name=\"Executing\"]";
    goto_state(
        &demo,
        &json!({ "steps": [{ "click": lane, "hover": lane }] }),
    );
    refuses(&demo, &["\"hover\" is not a boot step"]);
    has_no_board(&demo);
    starts_with(&demo, &json!({ "steps": [{ "press": "Mouse:Back" }] }));
}

/// A block takes the place of the usual one. So with a part of it, the rest would be missing and the picture quietly wrong.
fn part_of_a_block() {
    let demo = Demo::open();
    goto_state(
        &demo,
        &json!({ "config": { "monitor": { "layout": "table" } } }),
    );
    refuses(&demo, &["must name every field", "groupBy"]);
    let whole = json!({
        "layout": "table",
        "groupBy": "project",
        "sort": "longest-running",
        "liveOnly": false,
        "projectFilter": [],
        "stateFilter": [],
        "textFilter": "",
    });
    starts_with(&demo, &json!({ "config": { "monitor": whole } }));
}

/// Only a running agent can be on its way back, so the app never draws the other.
fn stopped_and_resuming() {
    let demo = Demo::open();
    let session = id("SESSION_WEBSOCKET");
    let with = |patch: Value| json!({ "sessions": { session: patch } });
    goto_state(
        &demo,
        &with(json!({ "resuming": true, "status": "suspended" })),
    );
    expect(&demo.error_card()).to_be_visible();
    expect(&demo.error_card()).to_contain_text("a resuming session is running");
    has_no_board(&demo);

    goto_state(&demo, &with(json!({ "resuming": true })));
    demo.wait_ready();
    let card = format!("[data-task-id=\"{}\"]", id("TASK_WEBSOCKET"));
    let bar = demo.page.locator(&card).get_by_test_id("usage-bar");
    expect(&bar).to_contain_text("Resuming agent...");
}

/// The names of the sessions are looked up later than the rest, where nobody catches the error. So there is no card.
fn unknown_session() {
    let demo = Demo::open();
    goto_state(
        &demo,
        &json!({ "sessions": { "sess-does-not-exist": { "status": "queued" } } }),
    );
    let words =
        "Scene patches session \"sess-does-not-exist\", which the sample install does not contain";
    let before = poll(page_errors).until(|all| all.iter().any(|error| error.contains(words)));

    let known = text(&list("sessions")[0]["id"]);
    goto_state(
        &demo,
        &json!({ "sessions": { known: { "status": "queued" } } }),
    );
    demo.wait_ready();
    assert_eq!(page_errors(), before, "a known session is an error too");
}
