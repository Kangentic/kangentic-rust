//! A card that is moved to and fro faster than its agent can start and end leaves no agent behind, and the program stays up.
use serde_json::json;

use crate::agents::Desk;
use crate::board::{column_id, column_of, create_task, move_task, session_on_card, task_id};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::runner::File;
use crate::sessions::{running, scrollback, wait_for_task_session};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Claude Agent -- Rapid Task Moves > six fast moves leave the task in To Do without a session, and the next move starts one",
    settles_after_fast_moves,
)]);

fn settles_after_fast_moves() {
    set_timeout(135_000);
    let desk = Desk::start("session-rapid-moves", &["claude"], "default");
    let page = &desk.page;
    create_task(
        page,
        "Moves fast",
        "Test rapid column moves do not corrupt session state",
    );
    let task = task_id(page, "Moves fast");
    let planning = column_id(page, "Planning");
    let to_do = column_id(page, "To Do");
    page.evaluate_with(
        "async ({ task, columns }) => {
          for (const column of columns) {
            await window.electronAPI.tasks.move({ taskId: task, targetSwimlaneId: column, targetPosition: 0 });
          }
        }",
        json!({ "task": task, "columns": [planning, to_do, planning, to_do, planning, to_do] }),
    );

    assert_eq!(column_of(page, &task), Some(to_do));
    poll(|| running(page).len()).timeout(13_000).to_be(0);
    assert_eq!(session_on_card(page, &task), None);
    // Else the card would say for ever that its agent starts.
    let card = page
        .locator("[data-swimlane-name=\"To Do\"]")
        .locator(&format!("[data-task-id=\"{task}\"]"));
    expect(&card).to_be_visible();
    expect(&card.locator(".animate-spin")).to_have_count(0);

    move_task(page, &task, &planning);
    let session = wait_for_task_session(page, &task, 15_000);
    poll(|| scrollback(page, &session))
        .timeout(15_000)
        .until(|text| text.contains("MOCK_CLAUDE_"));
    assert_eq!(session_on_card(page, &task), Some(session));
}
