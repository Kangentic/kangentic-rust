//! A user sees that `OpenCode` waits, and Done ends it. It has no hooks, so its silent terminal says so.
use crate::agents::Desk;
use crate::board::{done_column, move_task};
use crate::counted::present;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{
    session_of_task, some_session_is, wait_for_running_session, wait_for_scrollback,
};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "OpenCode Agent - Activity Detection > an OpenCode session starts in Planning, settles to idle, and stops in Done",
    settles_and_stops,
)]);

fn settles_and_stops() {
    set_timeout(135_000);
    let desk = Desk::start("opencode-activity-detection", &["opencode"], "acceptEdits");
    let page = &desk.page;
    let task = desk.plan("OpenCode activity", "Verify pty-only activity detection");
    wait_for_running_session(page);
    let text = wait_for_scrollback(page, "MOCK_OPENCODE_SESSION:", 15_000);
    assert!(text.contains("MOCK_OPENCODE_SESSION:"));
    // The program takes the session's id from this line.
    assert!(text.contains("session id: ses_2349b5c91ffeKd6qajuUTR4clq"));
    poll(|| some_session_is(page, "idle"))
        .timeout(20_000)
        .to_be(true);
    let running = session_of_task(page, &task).filter(|session| session["status"] == "running");
    present(running, "session of the task that runs");

    move_task(page, &task, &done_column(page));
    poll(|| session_of_task(page, &task).is_some_and(|session| session["status"] == "running"))
        .timeout(15_000)
        .to_be(false);
}
