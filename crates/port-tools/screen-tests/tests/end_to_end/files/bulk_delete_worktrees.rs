//! The work trees of tasks that a user deletes together go from the disk. Each is a copy of the whole repository, so without this the disk
//! fills up with folders that no card belongs to any more.
use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::{Desk, settings};
use crate::board::{column_id, create_task, move_task, session_on_card, task_id, wait_for_board};
use crate::expect::poll;
use crate::folders::Data;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::kill;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "TASK_BULK_DELETE removes every worktree directory from disk",
    takes_every_work_tree,
)]);

const TITLES: [&str; 3] = ["Goes first", "Goes second", "Goes third"];

/// What the program says about tasks that it deleted together.
#[derive(Deserialize)]
struct Deleted {
    deleted: usize,
    failures: Vec<Value>,
}

/// The folder of each task's work tree, for those that have one.
fn work_trees(page: &Page, tasks: &[String]) -> Vec<Option<String>> {
    page.read(
        "async (ids) => {
          const tasks = await window.electronAPI.tasks.list();
          return ids.map((id) => tasks.find((task) => task.id === id)?.worktree_path ?? null);
        }",
        tasks,
    )
}

/// How many of these tasks are still there, on the board or put away.
fn count_left(page: &Page, tasks: &[String]) -> usize {
    page.read(
        "async (ids) => {
          const { tasks } = window.electronAPI;
          const all = [...await tasks.list(), ...await tasks.listArchived()];
          return all.filter((task) => ids.includes(task.id)).length;
        }",
        tasks,
    )
}

fn takes_every_work_tree() {
    set_timeout(135_000);
    let name = "bulk-delete-worktrees";
    let mut settings = settings(&["claude"], "default");
    settings["git"]["worktreesEnabled"] = json!(true);
    let desk = Desk::open(Data::new(name), name, &settings, &[]);
    let page = &desk.page;
    for title in TITLES {
        create_task(page, title, "Has a work tree of its own");
    }
    let tasks = TITLES.map(|title| task_id(page, title));
    let planning = column_id(page, "Planning");
    for task in &tasks {
        move_task(page, task, &planning);
    }
    let folders = poll(|| work_trees(page, &tasks))
        .timeout(45_000)
        .until(|folders| folders.iter().all(Option::is_some));

    // Each task has a folder of its own.
    let folders: BTreeSet<String> = folders.into_iter().flatten().collect();
    assert_eq!(folders.len(), TITLES.len());
    for folder in &folders {
        assert!(Path::new(folder).exists(), "{folder}");
    }

    // An agent that works in a folder holds it, so they end first.
    for task in &tasks {
        if let Some(session) = session_on_card(page, task) {
            kill(page, &session);
        }
    }
    let answer: Deleted = page.read("(ids) => window.electronAPI.tasks.bulkDelete(ids)", &tasks);

    assert_eq!(answer.deleted, TITLES.len());
    assert!(answer.failures.is_empty(), "{:?}", answer.failures);
    for folder in &folders {
        assert!(!Path::new(folder).exists(), "{folder}");
    }
    assert_eq!(count_left(page, &tasks), 0);
    // The program still answers.
    wait_for_board(page);
}
