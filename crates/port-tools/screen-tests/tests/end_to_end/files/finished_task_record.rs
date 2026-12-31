//! The window of a finished task is all that a user has of it later: how it ended, the columns it went through, what its agent used and what
//! it was about. The core answers here, not a stand-in.
use std::fs;

use serde_json::{Value, json};

use crate::agents::{Desk, write_event};
use crate::board::{column_id, done_column, move_task, wait_for_board};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};
use crate::runner::File;
use crate::sessions::wait_for_task_session;

pub const FILE: File = File::free(&[(
    "the window of a finished task shows its status, its route and its run",
    shows_its_record,
)]);

const TITLE: &str = "A task that is over";

/// Says that the agent of a session has started, as Claude's hook does, and waits until the program has read it.
fn mark_agent_started(desk: &Desk, session: &str) {
    let file = desk.session_folder(session).join("events.jsonl");
    write_event(&file, json!({ "type": "session_start" }));
    let has_read = || {
        let events: Vec<Value> = desk
            .page
            .read("(id) => window.electronAPI.sessions.getEvents(id)", session);
        events.iter().any(|event| event["type"] == "session_start")
    };
    poll(has_read).timeout(10_000).to_be(true);
}

/// What Claude's status line reports. The window lists only a run that said what it used, and the mock says nothing.
fn report_usage(desk: &Desk, session: &str) {
    let status = json!({
        "session_id": session,
        "model": { "id": "claude-sonnet-4-6", "display_name": "Sonnet 4.6" },
        "cost": { "total_cost_usd": 0.05, "total_duration_ms": 8000 },
        "context_window": {
            "total_input_tokens": 3000,
            "total_output_tokens": 800,
            "context_window_size": 200_000,
            "used_percentage": 2,
        },
    });
    let file = desk.session_folder(session).join("status.json");
    fs::write(file, status.to_string()).expect("the status of the session");
}

fn shows_its_record() {
    let desk = Desk::start("finished-task-record", &["claude"], "default");
    let page = &desk.page;
    let planning = column_id(page, "Planning");
    let task = desk.task_in(TITLE, "What it was about", &planning);
    let session = wait_for_task_session(page, &task, 15_000);
    mark_agent_started(&desk, &session);
    report_usage(&desk, &session);
    let usage = page.locator(&format!(
        "[data-task-id=\"{task}\"] [data-testid=\"usage-bar\"]"
    ));
    expect(&usage).timeout(15_000).to_contain_text("Sonnet 4.6");
    move_task(page, &task, &done_column(page));
    page.reload();
    wait_for_board(page);

    page.locator("[data-swimlane-name=\"Done\"]")
        .get_by_text(TITLE)
        .click();
    let view = page.get_by_test_id("completed-task-view");
    expect(&view.get_by_test_id("completed-header-strip")).to_be_visible();
    expect(&view.get_by_test_id("completed-status")).to_be_visible();
    expect(&view).not().to_contain_text("Could not read");
    let route = "[data-testid=\"route-column-pill\"][data-swimlane-name=\"Planning\"]";
    expect(&view.locator(route)).to_be_visible();

    view.get_by_role(&Role::named("tab", "Usage")).click();
    let runs = view.get_by_test_id("completed-run-row");
    expect(&runs).to_have_count(1);
    expect(&runs).to_contain_text("Sonnet 4.6");
    view.get_by_role(&Role::named("tab", "Description")).click();
    expect(&view).to_contain_text("What it was about");
}
