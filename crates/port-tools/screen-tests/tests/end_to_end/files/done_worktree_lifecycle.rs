//! What becomes of a task's work tree in Done. The folder goes, so that finished tasks do not fill the disk. The branch stays, so a task
//! that comes back has its work and its conversation again.
use std::path::Path;
use std::rc::Rc;

use serde::Deserialize;
use serde_json::json;

use crate::agents::{Desk, settings};
use crate::board::{column_id, create_task, done_column, move_task, task_id, unarchive};
use crate::counted::present;
use crate::expect::poll;
use crate::folders::Data;
use crate::page::Page;
use crate::runner::{File, shared};
use crate::sessions::{
    sessions_of, wait_for_task_scrollback, wait_for_task_session, words_of_task,
};
use crate::terminal_text::conversations;

pub const FILE: File = File::sharing(&[
    (
        "Done worktree lifecycle (worktrees enabled) > Move-to-Done deletes the worktree dir; unarchive recreates it and resumes the same session",
        goes_and_comes_back,
    ),
    (
        "Done worktree lifecycle (worktrees enabled) > Move-to-Done is a clean no-op when the task never had a worktree",
        never_had_one,
    ),
]);

fn desk() -> Rc<Desk> {
    shared(|| {
        let name = "done-worktree-lifecycle";
        let mut settings = settings(&["claude"], "default");
        // With the cleanup on, the branch can go with the folder.
        settings["git"] = json!({ "worktreesEnabled": true, "autoCleanup": false });
        // The mock writes a transcript, as Claude does. Else a session that was paused early starts afresh.
        let environment = [("MOCK_CLAUDE_TRANSCRIPT_FOLDER", name)];
        Desk::open(Data::new(name), name, &settings, &environment)
    })
}

#[derive(Deserialize)]
struct Task {
    worktree_path: Option<String>,
    branch_name: Option<String>,
    archived_at: Option<String>,
    session_id: Option<String>,
}

/// The task as the program has it now, on the board or put away.
fn task_now(page: &Page, task: &str) -> Task {
    let found: Option<Task> = page.read(
        "async (id) => {
          const { tasks } = window.electronAPI;
          const all = [...await tasks.list(), ...await tasks.listArchived()];
          return all.find((task) => task.id === id) ?? null;
        }",
        task,
    );
    found.expect("the task, on the board or put away")
}

/// Those that are not true yet, so that a wait that runs out says what it waited for.
fn missing(wanted: &[(&'static str, bool)]) -> Vec<&'static str> {
    let missing = wanted.iter().filter(|(_, is_so)| !is_so);
    missing.map(|(what, _)| *what).collect()
}

fn goes_and_comes_back() {
    let desk = desk();
    let page = &desk.page;
    let planning = column_id(page, "Planning");
    let task = desk.task_in("Comes back from Done", "Has a work tree", &planning);
    wait_for_task_session(page, &task, 15_000);
    let marker = "MOCK_CLAUDE_SESSION:";
    let shown = wait_for_task_scrollback(page, &task, marker, 15_000).text;
    let conversation = present(conversations(&shown, marker).pop(), "conversation");
    let before = task_now(page, &task);
    let folder = present(before.worktree_path, "folder of the work tree");
    let branch = present(before.branch_name, "branch of the work tree");
    assert!(Path::new(&folder).exists(), "{folder}");

    move_task(page, &task, &done_column(page));
    poll(|| {
        let now = task_now(page, &task);
        let sessions = sessions_of(page, &task);
        missing(&[
            ("put away", now.archived_at.is_some()),
            ("without a work tree", now.worktree_path.is_none()),
            ("with its branch", now.branch_name.as_ref() == Some(&branch)),
            ("folder gone", !Path::new(&folder).exists()),
            ("without a session", now.session_id.is_none()),
            (
                "no agent",
                !sessions.iter().any(|row| row.status == "running"),
            ),
        ])
    })
    .timeout(15_000)
    .to_be([""; 0]);

    unarchive(page, &task, &column_id(page, "Code Review"));
    poll(|| {
        let now = task_now(page, &task);
        let folder = now.worktree_path.as_deref();
        missing(&[
            ("on the board", now.archived_at.is_none()),
            ("with a work tree", folder.is_some()),
            (
                "folder there",
                folder.is_some_and(|folder| Path::new(folder).exists()),
            ),
            ("with its branch", now.branch_name.as_ref() == Some(&branch)),
        ])
    })
    .timeout(15_000)
    .to_be([""; 0]);

    // The mock says another word when it goes on with a conversation, and names the one it goes on with.
    wait_for_task_session(page, &task, 15_000);
    let resumed = format!("MOCK_CLAUDE_RESUMED:{conversation}");
    poll(|| words_of_task(page, &task))
        .timeout(15_000)
        .until(|text| text.contains(&resumed));
}

fn never_had_one() {
    let desk = desk();
    let page = &desk.page;
    let title = "Goes straight to Done";
    create_task(page, title, "Never has an agent");
    let task = task_id(page, title);
    move_task(page, &task, &done_column(page));
    poll(|| {
        let now = task_now(page, &task);
        missing(&[
            ("put away", now.archived_at.is_some()),
            ("without a work tree", now.worktree_path.is_none()),
        ])
    })
    .to_be([""; 0]);
}
