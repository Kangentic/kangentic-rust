//! A person loses the record of how long their agents worked when it is only written at a quit.
use rusqlite::{Connection, OpenFlags};

use crate::agents::Desk;
use crate::board::project_id;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::wait_for_task_session;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "the intervals of a turn are on disk while the agent runs, and none stays open once it is paused",
    writes_down_when_it_worked,
)]);

/// What the task did, in its order, and whether that still goes on.
fn intervals(desk: &Desk, project: &str, task: &str) -> Vec<(String, bool)> {
    let file = desk
        .data
        .path()
        .join("projects")
        .join(format!("{project}.db"));
    let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("the project's database");
    let mut rows = database
        .prepare("SELECT state, ended_ms IS NULL FROM session_activity_intervals WHERE task_id = ?1 ORDER BY id")
        .expect("the table of the intervals");
    rows.query_map([task], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("the intervals")
        .map(|row| row.expect("an interval"))
        .collect()
}

fn writes_down_when_it_worked() {
    set_timeout(120_000);
    let environment = [("MOCK_CLAUDE_TURN_END", "1")];
    let desk = Desk::start_with("activity-intervals", &["claude"], "default", &environment);
    let project = project_id(&desk.page);
    let task = desk.plan("Records its time", "Works for a while");
    wait_for_task_session(&desk.page, &task, 30_000);
    let read = || intervals(&desk, &project, &task);
    let open = || read().iter().filter(|(_, is_open)| *is_open).count();

    // The turn has ended and the agent waits. Nothing has quit.
    poll(read).timeout(30_000).until(|rows| {
        rows.contains(&("thinking".to_owned(), false)) && rows.contains(&("idle".to_owned(), true))
    });
    assert_eq!(open(), 1);

    desk.page.evaluate_with(
        "(id) => window.electronAPI.sessions.suspend(id)",
        task.as_str(),
    );
    poll(open).timeout(30_000).to_be(0);
}
