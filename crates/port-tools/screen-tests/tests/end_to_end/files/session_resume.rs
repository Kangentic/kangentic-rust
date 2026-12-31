//! A restart brings each agent back to its conversation, and nobody loses one when the setting says that agents stay paused.
//!
//! The mock says `MOCK_CLAUDE_SESSION:<id>` for a new conversation and `MOCK_CLAUDE_RESUMED:<id>` for one that goes on. Moving to Done
//! and back within one run of the program is in `session_move_lifecycle`.
use serde_json::json;

use crate::agents::{Desk, settings};
use crate::board::{
    column_id, done_column, is_archived, move_task, session_on_card, unarchive, wait_for_board,
};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::folders::Data;
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::{
    resume, sessions_of, wait_for_task_scrollback, wait_for_task_session, words_of_task,
};
use crate::steps::set_timeout;
use crate::terminal_text::id_after;

pub const FILE: File = File::free(&[
    (
        "Claude Agent -- Session Resume across App Restart > closing and relaunching the app resumes sessions with --resume",
        comes_back,
    ),
    (
        "Claude Agent -- Session Recovery with autoResumeSessionsOnRestart=false > a restart leaves the sessions paused, and Resume or Done and back brings each to its conversation",
        stays_paused,
    ),
]);

/// A task whose agent runs.
struct Working {
    task: String,
    conversation: String,
}

fn working(desk: &Desk, title: &str) -> Working {
    let task = desk.plan(title, "Test resume across app restart");
    wait_for_task_session(&desk.page, &task, 30_000);
    let text = wait_for_task_scrollback(&desk.page, &task, "MOCK_CLAUDE_SESSION:", 20_000).text;
    let conversation = present(id_after(&text, "MOCK_CLAUDE_SESSION:"), "conversation");
    Working { task, conversation }
}

fn wait_for_card(page: &Page, title: &str) {
    page.locator("[data-swimlane-name=\"Planning\"]")
        .locator("[data-task-id]")
        .having_text(title)
        .wait_visible(20_000);
}

/// Claims that the task goes on with the conversation it had. Its old words can come back too, so only this one word shows it.
fn goes_on(page: &Page, working: &Working) {
    let word = format!("MOCK_CLAUDE_RESUMED:{}", working.conversation);
    poll(|| words_of_task(page, &working.task))
        .timeout(30_000)
        .until(|text| text.contains(&word));
}

fn comes_back() {
    set_timeout(180_000);
    let desk = Desk::start("session-resume-restart", &["claude"], "default");
    let title = "Comes back";
    let working = working(&desk, title);
    let page = &desk.page;
    page.reload();
    wait_for_board(page);
    let planning = page.locator("[data-swimlane-name=\"Planning\"]");
    expect(&planning.locator(&format!("text={title}")).first())
        .timeout(15_000)
        .to_be_visible();
    expect(&page.locator("text=/[1-9]\\d* agents?/"))
        .timeout(15_000)
        .to_be_visible();
    // The panel below the board has a tab for the session.
    expect(&page.locator(".resize-handle ~ div button").first()).to_be_visible();

    let desk = desk.restart(&settings(&["claude"], "default"));
    let page = &desk.page;
    wait_for_card(page, title);
    wait_for_task_session(page, &working.task, 30_000);
    goes_on(page, &working);
    assert_ne!(session_on_card(page, &working.task), None);
}

fn stays_paused() {
    set_timeout(240_000);
    let name = "session-resume-no-auto-resume";
    let mut settings = settings(&["claude"], "acceptEdits");
    settings["agent"]["autoResumeSessionsOnRestart"] = json!(false);
    let desk = Desk::open(Data::new(name), name, &settings, &[]);
    let resumed = working(&desk, "Resumed by its button");
    let moved = working(&desk, "Moved to Done and back");
    let desk = desk.restart(&settings);
    let page = &desk.page;
    wait_for_card(page, "Resumed by its button");
    wait_for_card(page, "Moved to Done and back");
    let states = |working: &Working| {
        let rows = sessions_of(page, &working.task).into_iter();
        rows.map(|row| row.status).collect::<Vec<_>>()
    };
    poll(|| [states(&resumed), states(&moved)])
        .timeout(15_000)
        .to_be([["suspended"], ["suspended"]]);

    // The button asks for this. The card once still named the terminal of the run before, and then it was refused.
    resume(page, &resumed.task);
    wait_for_task_session(page, &resumed.task, 20_000);
    goes_on(page, &resumed);
    poll(|| session_on_card(page, &resumed.task).is_some()).to_be(true);

    // Nobody paused this one, so a move starts it. A quit once counted as a pause by the user.
    move_task(page, &moved.task, &done_column(page));
    poll(|| is_archived(page, &moved.task))
        .timeout(10_000)
        .to_be(true);
    unarchive(page, &moved.task, &column_id(page, "Planning"));
    wait_for_task_session(page, &moved.task, 20_000);
    goes_on(page, &moved);
}
