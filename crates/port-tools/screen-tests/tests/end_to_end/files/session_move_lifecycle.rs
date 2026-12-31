//! What becomes of an agent when its card moves: a column starts it, a column with the same rights keeps it, Done pauses it, and a card
//! that comes back from Done gets its own conversation again, unless it never had one.
//!
//! The mock says `MOCK_CLAUDE_SESSION:<id>` for a new conversation and `MOCK_CLAUDE_RESUMED:<id>` for one that goes on.
use std::rc::Rc;

use serde_json::json;

use crate::agents::{Desk, settings};
use crate::board::{column_id, column_of, done_column, is_archived, move_task, unarchive};
use crate::counted::present;
use crate::expect::poll;
use crate::folders::Data;
use crate::page::Page;
use crate::runner::{File, shared};
use crate::sessions::{
    kill, sessions_of, wait_for_task_session, wait_for_task_to_stop, words_of_task,
};
use crate::steps::pause;
use crate::terminal_text::id_after;

pub const FILE: File = File::sharing(&[
    (
        "Claude Agent -- Session Move Lifecycle > To Do → Code Review spawns a fresh session (non-agent column)",
        starts_in_code_review,
    ),
    (
        "Claude Agent -- Session Move Lifecycle > active session survives move between same-permission columns (Executing → Code Review → Testing)",
        keeps_its_agent,
    ),
    (
        "Claude Agent -- Session Move Lifecycle > Done suspends + archives, unarchive to Code Review resumes session",
        goes_to_done_and_back,
    ),
    (
        "Claude Agent -- Session Move Lifecycle > To Do → Done → Unarchive to Code Review spawns fresh agent (no prior session)",
        never_had_an_agent,
    ),
    (
        "Claude Agent -- Session Move Lifecycle > Exited session preserved for resume through Done → Unarchive cycle",
        ended_by_itself,
    ),
    (
        "Claude Agent -- Session Move Lifecycle > To Do → Planning → To Do → Done: no false resume from exited session",
        was_thrown_away,
    ),
]);

const NEW: &str = "MOCK_CLAUDE_SESSION:";
const RESUMED: &str = "MOCK_CLAUDE_RESUMED:";

fn desk() -> Rc<Desk> {
    shared(|| {
        let name = "session-move-lifecycle";
        let mut settings = settings(&["claude"], "default");
        settings["agent"]["maxConcurrentSessions"] = json!(10);
        // The mock writes a transcript, as Claude does. Else a session that was paused early starts afresh.
        let environment = [("MOCK_CLAUDE_TRANSCRIPT_FOLDER", name)];
        Desk::open(Data::new(name), name, &settings, &environment)
    })
}

fn task_in(desk: &Desk, title: &str, column: &str) -> String {
    desk.task_in(title, "Test the moves of a session", column)
}

/// Waits for this word of the mock at the task's running session, and gives back the conversation behind it.
fn conversation(page: &Page, task: &str, marker: &str) -> Option<String> {
    wait_for_task_session(page, task, 15_000);
    let text = poll(|| words_of_task(page, task))
        .timeout(15_000)
        .until(|text| text.contains(marker));
    id_after(&text, marker)
}

fn wait_until_archived(page: &Page, task: &str) {
    poll(|| is_archived(page, task)).to_be(true);
}

fn starts_in_code_review() {
    let desk = desk();
    let page = &desk.page;
    let task = task_in(
        &desk,
        "Straight to Code Review",
        &column_id(page, "Code Review"),
    );
    present(conversation(page, &task, NEW), "conversation");
    assert!(!words_of_task(page, &task).contains(RESUMED));
}

fn keeps_its_agent() {
    let desk = desk();
    let page = &desk.page;
    let task = task_in(&desk, "Keeps its agent", &column_id(page, "Executing"));
    let session = wait_for_task_session(page, &task, 15_000);
    conversation(page, &task, NEW);
    for name in ["Code Review", "Testing"] {
        let column = column_id(page, name);
        move_task(page, &task, &column);
        poll(|| column_of(page, &task))
            .timeout(3_000)
            .to_be(Some(column.clone()));
        let mut rows = sessions_of(page, &task);
        rows.retain(|row| row.status == "running");
        let running: Vec<String> = rows.into_iter().map(|row| row.id).collect();
        assert_eq!(running, [session.as_str()]);
    }
}

fn goes_to_done_and_back() {
    let desk = desk();
    let page = &desk.page;
    // Into the column it came from, and into another one.
    for column in ["Code Review", "Planning"] {
        let title = format!("Done and back to {column}");
        let task = task_in(&desk, &title, &column_id(page, "Planning"));
        let original = present(conversation(page, &task, NEW), "conversation");
        move_task(page, &task, &done_column(page));
        wait_for_task_to_stop(page, &task, 15_000);
        wait_until_archived(page, &task);
        unarchive(page, &task, &column_id(page, column));
        assert_eq!(conversation(page, &task, RESUMED), Some(original));
    }
}

fn never_had_an_agent() {
    let desk = desk();
    let page = &desk.page;
    let task = task_in(&desk, "Never had an agent", &done_column(page));
    wait_until_archived(page, &task);
    unarchive(page, &task, &column_id(page, "Code Review"));
    present(conversation(page, &task, NEW), "conversation");
}

fn ended_by_itself() {
    let desk = desk();
    let page = &desk.page;
    let task = task_in(&desk, "Ended by itself", &column_id(page, "Planning"));
    let original = present(conversation(page, &task, NEW), "conversation");
    // As the sweep ends a session whose agent has gone. Nobody paused it, so it is over and not suspended.
    kill(page, &wait_for_task_session(page, &task, 15_000));
    wait_for_task_to_stop(page, &task, 15_000);
    // Its row can be gone already. That the conversation comes back shows that its record is not.
    let mut rows = sessions_of(page, &task);
    rows.retain(|row| row.status != "exited");
    assert!(rows.is_empty(), "{rows:?}");
    move_task(page, &task, &done_column(page));
    wait_until_archived(page, &task);
    unarchive(page, &task, &column_id(page, "Code Review"));
    assert_eq!(conversation(page, &task, RESUMED), Some(original));
}

fn was_thrown_away() {
    let desk = desk();
    let page = &desk.page;
    let task = task_in(&desk, "Thrown away", &column_id(page, "Planning"));
    conversation(page, &task, NEW);
    move_task(page, &task, &column_id(page, "To Do"));
    wait_for_task_to_stop(page, &task, 15_000);
    move_task(page, &task, &done_column(page));
    wait_until_archived(page, &task);
    // Nothing shows that nothing starts, so this gives it a second.
    pause(1_000);
    let rows = sessions_of(page, &task);
    assert!(!rows.iter().any(|row| row.status == "running"));
}
