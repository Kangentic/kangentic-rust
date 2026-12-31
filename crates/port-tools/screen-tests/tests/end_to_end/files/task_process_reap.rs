//! What an agent leaves running, such as the server of a web page, goes on while its task waits on the board, and ends when the task is
//! done. Else a person loses the server in the middle of the work, or finds dozens of old ones that hold ports and folders.
//!
//! The mock leaves a process with no living parent. Only a variable that it got from the task's terminal still says whose it is. The
//! agent works in a work tree, as it usually does, so the process also stands in a folder that Done wants to delete.
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::{Desk, settings};
use crate::board::{column_id, done_column, is_archived, move_task};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::folders::Data;
use crate::locator::{Find, pattern};
use crate::page::Page;
use crate::processes::{Left, is_running};
use crate::runner::File;
use crate::sessions::{wait_for_task_session, wait_for_task_to_stop};
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::free(&[(
    "Task process reap > a detached process survives a mid-board suspend and is reaped when the task reaches Done",
    lives_until_done,
)]);

/// How long the process is watched after a move that must not end it. A wrong end takes about a second: the program looks for the
/// processes, asks them to end, and looks again.
const WATCHED: Duration = Duration::from_secs(3);
const BETWEEN_LOOKS: u64 = 250;

/// Watches a process for a while. `failure` says what must not have ended it.
#[track_caller]
fn has_to_stay(process: u32, failure: &str) {
    let end = Instant::now() + WATCHED;
    while Instant::now() < end {
        if !is_running(process) {
            panic!("{failure}");
        }
        pause(BETWEEN_LOOKS);
    }
}

/// Where the task's work tree is. The outer one is empty when there is no such task.
#[track_caller]
fn work_tree(page: &Page, task: &str) -> Option<Option<String>> {
    let rows: Vec<Option<String>> = page.read(
        "async (id) => [...await window.electronAPI.tasks.list(), ...await window.electronAPI.tasks.listArchived()]
          .filter((task) => task.id === id)
          .map((task) => task.worktree_path ?? null)",
        task,
    );
    rows.into_iter().next()
}

/// Makes a column where no agent starts, so a task that comes there is paused. No column between To Do and Done is one by itself.
#[track_caller]
fn make_parking(page: &Page) -> String {
    let column: Option<String> = page.read(
        "async () => {
          const made = await window.electronAPI.swimlanes.create({ name: 'Parking', auto_spawn: false });
          const lane = (await window.electronAPI.swimlanes.list()).find((lane) => lane.id === made.id);
          return lane?.auto_spawn === false ? lane.id : null;
        }",
        Value::Null,
    );
    column.expect("a column where no agent starts")
}

fn lives_until_done() {
    set_timeout(135_000);
    let data = Data::new("task-process-reap");
    // Outside of the project, so its repository stays clean.
    let file = data.path().join("fast-detach-result.json");
    let mut settings = settings(&["claude"], "default");
    settings["git"]["worktreesEnabled"] = json!(true);
    let place = file.display().to_string();
    let environment = [("MOCK_CLAUDE_FAST_DETACH_RESULT_FILE", place.as_str())];
    let desk = Desk::open(data, "task-process-reap", &settings, &environment);
    let page = &desk.page;
    let parking = make_parking(page);
    let (executing, done) = (column_id(page, "Executing"), done_column(page));

    let title = "Leaves a process";
    let task = desk.task_in(title, "The agent leaves a process behind", &executing);
    wait_for_task_session(page, &task, 15_000);
    let left = Left::wait(&file, 15_000);
    let survivor = left.survivor_pid;

    // Without the name of its task nobody could find it later.
    assert_eq!(left.tag.as_deref(), Some(task.as_str()));
    let folder = present(work_tree(page, &task).flatten(), "work tree of the task");
    assert!(Path::new(&folder).exists(), "{folder}");
    poll(|| is_running(left.launcher_pid))
        .timeout(10_000)
        .to_be(false);
    assert!(is_running(survivor), "it ended by itself");

    // A task that is paused is not over.
    move_task(page, &task, &parking);
    wait_for_task_to_stop(page, &task, 15_000);
    poll(|| is_running(left.agent_pid))
        .timeout(15_000)
        .to_be(false);
    has_to_stay(survivor, "the pause of the task ended the process");
    move_task(page, &task, &executing);
    wait_for_task_session(page, &task, 15_000);
    has_to_stay(survivor, "the next start of the agent ended the process");

    move_task(page, &task, &done);
    poll(|| is_archived(page, &task))
        .timeout(10_000)
        .to_be(true);
    poll(|| is_running(survivor)).timeout(20_000).to_be(false);

    // The user is told how many were ended, and a click shows which. The toast goes by itself, so this comes before the work tree.
    let words = format!("leftover process(es)? from \"{title}\"");
    let toast = page
        .locator("[data-testid=\"toast\"]")
        .having_text(pattern(&words, ""));
    expect(&toast).timeout(10_000).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Leftover processes stopped");
    expect(&toast).to_contain_text(pattern(r"Stopped \d+ leftover process(es)? from", ""));
    toast.click();
    let number = format!("PID {survivor}");
    let row = page
        .locator(
            "[data-testid=\"leftover-processes-stopped\"] [data-testid=\"leftover-process-row\"]",
        )
        .having_text(number.as_str());
    expect(&row).to_be_visible();
    expect(&row).to_have_attribute("data-state", "stopped");
    page.locator("[data-testid=\"leftover-processes-close\"]")
        .click();

    let is_forgotten = || work_tree(page, &task) == Some(None);
    poll(|| (is_forgotten(), Path::new(&folder).exists()))
        .timeout(15_000)
        .to_be((true, false));
}
