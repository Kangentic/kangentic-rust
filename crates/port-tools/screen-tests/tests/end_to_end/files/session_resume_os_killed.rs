//! A conversation goes on after the computer ended the program and its agent, as a restart of the system or a loss of power does.
//!
//! Then nobody marked the session as paused. It stands in the database as ended, with the code of a hard end. A start that looks only for
//! paused sessions begins a new conversation, and the old one is lost to the user.
use rusqlite::Connection;
use serde_json::json;

use crate::board::{
    column_id, create_project, create_task, move_task, project_id, task_id, wait_for_board,
};
use crate::counted::present;
use crate::folders::{Data, Project, mock};
use crate::program::App;
use crate::runner::File;
use crate::sessions::{wait_for_running_session, wait_for_scrollback, wait_for_task_session};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Claude Agent -- OS-killed session recovery on startup > exited+abnormal-code session resumes via --resume, not a fresh session",
    goes_on_after_a_hard_end,
)]);

/// What Windows gives a program that it ends as it shuts down (0x40010004).
const HARD_END: i64 = 1_073_807_364;

fn write_settings(data: &Data) {
    data.write_settings(&json!({
        "agent": {
            "cliPaths": { "claude": mock("mock-claude") },
            "permissionMode": "default",
            "maxConcurrentSessions": 5,
        },
        "git": { "worktreesEnabled": false },
    }));
}

/// The id behind this marker of the mock.
fn id_after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let rest = text.split_once(marker)?.1;
    let end = rest.find(|letter: char| !letter.is_ascii_hexdigit() && letter != '-');
    Some(&rest[..end.unwrap_or(rest.len())]).filter(|id| !id.is_empty())
}

fn goes_on_after_a_hard_end() {
    set_timeout(120_000);
    let data = Data::new("session-resume-os-killed");
    let project = Project::new("session-resume-os-killed");
    write_settings(&data);
    let title = "Goes on after a hard end";

    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &project);
    create_task(&page, title, "OS-kill recovery test");
    let task = task_id(&page, title);
    move_task(&page, &task, &column_id(&page, "Planning"));
    page.reload();
    wait_for_board(&page);
    wait_for_running_session(&page);
    let text = wait_for_scrollback(&page, "MOCK_CLAUDE_SESSION:", 15_000);
    let conversation = present(id_after(&text, "MOCK_CLAUDE_SESSION:"), "conversation");
    let file = present(Some(project_id(&page)), "project");
    // Nobody else may have the database open while it is changed.
    drop(page);
    app.close_until_gone();

    // Closing has marked the session as paused, so it gets the state that a hard end leaves.
    let database = Connection::open(data.path().join("projects").join(format!("{file}.db")))
        .expect("the project's database");
    database
        .execute(
            "UPDATE sessions SET status = 'exited', exit_code = ?1, suspended_at = NULL, suspended_by = NULL WHERE task_id = ?2",
            (HARD_END, &task),
        )
        .expect("a session that ended hard");
    database
        .execute("UPDATE tasks SET session_id = NULL WHERE id = ?1", [&task])
        .expect("a task without a session");
    database
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .expect("all of it in one file");
    let kept: (String, i64, String) = database
        .query_row(
            "SELECT status, exit_code, agent_session_id FROM sessions WHERE task_id = ?1",
            [&task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("the session");
    drop(database);
    assert_eq!(kept.0, "exited");
    assert_eq!(kept.1, HARD_END);
    assert_eq!(kept.2, conversation);
    // Closing can have written them anew.
    write_settings(&data);

    let app = App::start(&data);
    let page = app.page();
    app.open_by_path(project.path());
    page.reload();
    wait_for_board(&page);
    // With `--session-id` in place of `--resume` the mock says another word and another id.
    let marker = format!("MOCK_CLAUDE_RESUMED:{conversation}");
    let text = wait_for_scrollback(&page, &marker, 40_000);
    assert!(text.contains(&marker));
    wait_for_task_session(&page, &task, 20_000);
}
