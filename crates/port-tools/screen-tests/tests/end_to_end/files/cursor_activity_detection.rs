//! How Cursor starts: with its screen open where a user can talk to it, and as a single print run where nobody is asked.
use serde_json::json;

use crate::agents::Desk;
use crate::board::{column_id, done_column, move_task};
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{
    some_session_is, wait_for_running_session, wait_for_scrollback, wait_for_task_scrollback,
    wait_for_task_to_stop,
};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Cursor Agent - Activity Detection > a Cursor session starts in Planning in plan mode with its prompt, settles to idle, and stops in Done",
        plans_on_its_screen,
    ),
    (
        "Cursor Agent - Activity Detection > bypassPermissions emits stream-json (non-interactive)",
        prints_when_nobody_is_asked,
    ),
]);

fn plans_on_its_screen() {
    set_timeout(135_000);
    let desk = Desk::start("cursor-activity-detection", &["cursor"], "default");
    let page = &desk.page;
    let task = desk.plan("Cursor plan", "Verify plan mode opens the session screen");
    wait_for_running_session(page);
    wait_for_scrollback(page, "MOCK_CURSOR_SESSION:", 15_000);
    // The mock says this after its other mode, so both are there.
    let shown = wait_for_task_scrollback(page, &task, "MOCK_CURSOR_STARTUP_MODE:plan", 15_000);
    assert!(shown.text.contains("MOCK_CURSOR_MODE:interactive"));
    assert!(!shown.text.contains("\"subtype\":\"init\""));
    let text = wait_for_scrollback(page, "MOCK_CURSOR_PROMPT:", 15_000);
    assert!(text.contains("MOCK_CURSOR_PROMPT:"));
    poll(|| some_session_is(page, "idle"))
        .timeout(15_000)
        .to_be(true);

    move_task(page, &task, &done_column(page));
    wait_for_task_to_stop(page, &task, 15_000);
}

fn prints_when_nobody_is_asked() {
    let desk = Desk::start("cursor-print", &["cursor"], "default");
    let page = &desk.page;
    page.evaluate_with(
        "(column) => window.electronAPI.swimlanes.update(column)",
        json!({ "id": column_id(page, "Planning"), "permission_mode": "bypassPermissions" }),
    );
    let task = desk.plan("Cursor print", "Verify non-interactive stream-json mode");
    // The mock says this after its mode. Only a print run tells the model and the session.
    let shown = wait_for_task_scrollback(page, &task, "\"subtype\":\"init\"", 15_000);
    assert!(shown.text.contains("MOCK_CURSOR_MODE:noninteractive"));
    wait_for_task_scrollback(page, &task, "\"type\":\"result\"", 15_000);
}
