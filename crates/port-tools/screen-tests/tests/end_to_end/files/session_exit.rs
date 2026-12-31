//! A task that goes back to To Do has no agent any more, and starts afresh when it comes back.
use crate::agents::Desk;
use crate::board::{column_id, move_task, session_on_card};
use crate::counted::present;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{running, scrollback, wait_for_task_scrollback, wait_for_task_session};
use crate::steps::set_timeout;
use crate::terminal_text::{conversations, id_after};

pub const FILE: File = File::free(&[(
    "Claude Agent -- Session Exit Handling > moving a task to To Do ends its session, and moving it back starts a new one",
    ends_and_starts,
)]);

const NEW: &str = "MOCK_CLAUDE_SESSION:";

fn ends_and_starts() {
    set_timeout(135_000);
    let desk = Desk::start("session-exit", &["claude"], "default");
    let page = &desk.page;
    let task = desk.plan("Ends and starts", "Test session exit handling");
    wait_for_task_session(page, &task, 15_000);
    assert_eq!(running(page).len(), 1);
    let text = wait_for_task_scrollback(page, &task, NEW, 15_000).text;
    let first = present(id_after(&text, NEW), "conversation");

    move_task(page, &task, &column_id(page, "To Do"));
    poll(|| running(page).len()).timeout(13_000).to_be(0);
    poll(|| session_on_card(page, &task)).to_be(None::<String>);

    move_task(page, &task, &column_id(page, "Planning"));
    let session = wait_for_task_session(page, &task, 15_000);
    // The new terminal can begin with the words of the old one.
    poll(|| {
        let shown = conversations(&scrollback(page, &session), NEW);
        shown.iter().any(|conversation| *conversation != first)
    })
    .timeout(15_000)
    .to_be(true);
    assert!(!scrollback(page, &session).contains("MOCK_CLAUDE_RESUMED:"));
}
