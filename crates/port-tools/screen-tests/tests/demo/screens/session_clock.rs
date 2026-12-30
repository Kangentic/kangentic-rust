//! A session runs on the clock of its recording, whether or not a terminal is open, and what its agent does on the way happens then.
use std::time::Duration;

use serde_json::{Value, json};

use super::recordings_loaded::{PEEK, changes_of};
use super::scene_boots::monitor;
use crate::expect::{expect, poll};
use crate::frame::{Demo, expect_no_errors};
use crate::locator::Find;
use crate::runner::File;
use crate::scenes::id;
use crate::steps::pause;
use crate::terminals::{USUAL_PLACE, streamed_bytes, window_at};

pub const FILE: File = File::free(&[
    (
        "loop=1 starts a finished session over, and without it the session stays finished",
        starts_over,
    ),
    (
        "task-mcp plays its kangentic_* calls through to the move, and loop=1 opens them again",
        moves_its_card,
    ),
    (
        "without loop=1 the timeline still moves the card once, and nothing puts it back",
        moves_it_once,
    ),
    (
        "loop=1 leaves a session that was never working alone",
        never_worked,
    ),
])
.lasting(Duration::from_secs(120));

#[track_caller]
fn becomes(demo: &Demo, session: &str, activity: &str, limit: u64) {
    poll(|| demo.monitor_field(session, "activity"))
        .timeout(limit)
        .to_be(json!(activity));
}

/// This recording takes 20 seconds, so a test can see it end and begin again.
fn starts_over() {
    let demo = Demo::open();
    let session = "sess-ob-currency-a11y";
    demo.goto_ready(&[("view", "monitor"), ("embed", "1"), ("loop", "1")]);
    monitor(&demo);
    assert_eq!(demo.monitor_field(session, "activity"), "thinking");
    becomes(&demo, session, "idle", 45_000);
    becomes(&demo, session, "thinking", 30_000);

    demo.goto_ready(&[("view", "monitor"), ("embed", "1")]);
    monitor(&demo);
    becomes(&demo, session, "idle", 45_000);
    // The loop would begin after six.
    pause(12_000);
    assert_eq!(demo.monitor_field(session, "activity"), "idle");
    expect_no_errors();
}

/// The column in which the board draws the card of the scene.
#[track_caller]
fn lane(demo: &Demo) -> Value {
    demo.page.evaluate_with(
        "(task) => document.querySelector(`[data-swimlane-name] [data-task-id=\"${task}\"]`)
          ?.closest('[data-swimlane-name]').getAttribute('data-swimlane-name') ?? null",
        id("TASK_VALIDATE"),
    )
}

/// Its agent moves the card. The answer to that stays in the Monitor's lines until the session begins again. The call itself is there for
/// only a second.
fn moves_its_card() {
    let demo = Demo::open();
    let session = id("SESSION_VALIDATE");
    let moved = "Moving \"Validate request bodies\" (#68) to Testing";
    let first_calls = "Merge: no automations.";
    let peek = || -> String { demo.page.read(PEEK, session) };
    let column = || demo.monitor_field(session, "columnName");
    demo.goto_ready(&[("view", "task-mcp"), ("embed", "1"), ("loop", "1")]);
    let title = demo.page.get_by_test_id("task-title-text");
    expect(&title).to_have_text("Validate request bodies");
    let opening = peek();
    assert!(opening.contains(first_calls), "{opening}");
    assert!(!opening.contains(moved), "{opening}");
    assert_eq!(lane(&demo), "Code Review");

    poll(peek).timeout(30_000).until(|now| now.contains(moved));
    poll(|| lane(&demo)).to_be(json!("Testing"));
    poll(column).to_be(json!("Testing"));

    poll(peek)
        .timeout(40_000)
        .until(|now| now.contains(first_calls));
    poll(|| lane(&demo)).to_be(json!("Code Review"));
    assert_eq!(column(), "Code Review");
    assert_eq!(demo.monitor_field(session, "activity"), "thinking");
    expect_no_errors();
}

fn moves_it_once() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "task-mcp"), ("embed", "1")]);
    demo.page.evaluate(
        "() => {
          const push = window.__mockFireTaskUpdatedByAgent;
          window.__moves = 0;
          window.__mockFireTaskUpdatedByAgent = (...all) => { window.__moves += 1; push?.(...all); };
        }",
    );
    let moves = || -> u32 { demo.page.read("() => window.__moves", Value::Null) };
    poll(|| lane(&demo)).timeout(30_000).to_be(json!("Testing"));
    poll(moves).to_be(1);
    // A terminal that opens now asks for the text, and the end comes at once for it. That must move nothing again.
    for _ in 0..2 {
        demo.painted(id("SESSION_VALIDATE"));
    }
    pause(1_500);
    assert_eq!(moves(), 1);
    assert_eq!(lane(&demo), "Testing");
    expect_no_errors();
}

/// It was at its end when the frame opened, so there is no picture with which it could begin again. Its terminal would be empty.
fn never_worked() {
    let demo = Demo::open();
    let session = id("SESSION_RATE_LIMIT");
    let state = window_at(id("TASK_RATE_LIMIT"), "Add rate limiting", USUAL_PLACE);
    demo.goto_ready(&[
        ("view", "task"),
        ("embed", "1"),
        ("loop", "1"),
        ("state", &state),
    ]);
    let title = demo.page.get_by_test_id("task-title-text");
    expect(&title).to_have_text("Add rate limiting");
    assert_eq!(demo.monitor_field(session, "activity"), "idle");
    assert_eq!(streamed_bytes(&demo, session, 15_000, None), 0);
    assert_eq!(changes_of(&demo, PEEK, session, 200, None), 0);
    assert_eq!(demo.monitor_field(session, "activity"), "idle");
    expect_no_errors();
}
