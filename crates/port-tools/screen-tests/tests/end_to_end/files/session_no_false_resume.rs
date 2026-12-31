//! A new task never gets `--resume`, and a project that is opened again, as a live update does, leaves its running sessions alone. A
//! session that was taken for an orphan came back with `--resume` on a conversation that nobody had written.
use crate::agents::Desk;
use crate::board::project_id;
use crate::runner::File;
use crate::sessions::{scrollback, sessions_of, wait_for_task_scrollback, wait_for_task_session};
use crate::steps::pause;

pub const FILE: File = File::free(&[(
    "Claude Agent -- No False Resume on New Tasks > a new task starts afresh, and opening its project again leaves its session alone",
    starts_afresh_and_stays,
)]);

fn starts_afresh_and_stays() {
    let desk = Desk::start("session-no-false-resume", &["claude"], "default");
    let page = &desk.page;
    let task = desk.plan("Starts afresh", "Should use --session-id, not --resume");
    let session = wait_for_task_session(page, &task, 15_000);
    let text = wait_for_task_scrollback(page, &task, "MOCK_CLAUDE_SESSION:", 15_000).text;
    assert!(!text.contains("MOCK_CLAUDE_RESUMED:"));

    page.evaluate_with(
        "(id) => window.electronAPI.projects.open(id)",
        project_id(page),
    );
    // Nothing shows that nothing happens, so this gives it a second.
    pause(1_000);
    let mut rows = sessions_of(page, &task);
    rows.retain(|row| row.status == "running");
    assert_eq!(rows.first().map(|row| &row.id), Some(&session));
    assert!(scrollback(page, &session).contains("MOCK_CLAUDE_SESSION:"));
}
