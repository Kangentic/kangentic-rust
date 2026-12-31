//! No more agents run than the setting allows. One too many waits, and starts when the process of another has ended.
use std::collections::BTreeSet;

use serde_json::json;

use crate::agents::{Desk, settings};
use crate::board::{column_id, create_task, move_task, task_id};
use crate::expect::poll;
use crate::folders::Data;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::{Row, kill, running, scrollback, sessions};

pub const FILE: File = File::free(&[
    (
        "Claude Agent -- Multiple Simultaneous Spawns > 3 tasks moved to Planning each get a distinct running session",
        each_gets_its_own,
    ),
    (
        "Claude Agent -- Session Queue > 3rd task queues when maxConcurrentSessions is 2, promotes when one exits",
        waits_for_a_place,
    ),
]);

fn desk(name: &str, most: u32) -> Desk {
    let mut settings = settings(&["claude"], "default");
    settings["agent"]["maxConcurrentSessions"] = json!(most);
    Desk::open(Data::new(name), name, &settings, &[])
}

/// Makes three tasks and moves them to Planning, one right after the other.
fn start_three(page: &Page, titles: [&str; 3]) -> BTreeSet<String> {
    for title in titles {
        create_task(page, title, "Test simultaneous spawn");
    }
    let planning = column_id(page, "Planning");
    let start = |title| {
        let task = task_id(page, title);
        move_task(page, &task, &planning);
        task
    };
    titles.into_iter().map(start).collect()
}

fn tasks_of(rows: &[Row]) -> BTreeSet<String> {
    rows.iter().filter_map(|row| row.task_id.clone()).collect()
}

/// How many run and how many wait.
fn counts(rows: &[Row]) -> (usize, usize) {
    let of = |status: &str| rows.iter().filter(|row| row.status == status).count();
    (of("running"), of("queued"))
}

fn status(page: &Page, session: &str) -> Option<String> {
    let mut rows = sessions(page).into_iter();
    rows.find(|row| row.id == session).map(|row| row.status)
}

fn each_gets_its_own() {
    let desk = desk("session-queue-multi", 5);
    let page = &desk.page;
    let tasks = start_three(page, ["Multi A", "Multi B", "Multi C"]);
    poll(|| running(page).len()).timeout(15_000).to_be(3);
    let mut rows = sessions(page);
    rows.retain(|row| row.status == "running");
    assert_eq!(tasks_of(&rows), tasks);
    let ids: BTreeSet<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids.len(), 3);
}

fn waits_for_a_place() {
    let desk = desk("session-queue-queue", 2);
    let page = &desk.page;
    let tasks = start_three(page, ["Queue A", "Queue B", "Queue C"]);
    poll(|| counts(&sessions(page)))
        .timeout(10_000)
        .to_be((2, 1));

    let rows = sessions(page);
    // The one that waits is of the third task, and no second session of a task that runs.
    assert_eq!(tasks_of(&rows), tasks);
    let ids = |status: &str| {
        let rows = rows.iter().filter(|row| row.status == status);
        rows.map(|row| row.id.clone()).collect::<Vec<_>>()
    };
    let runs = ids("running");
    let [ended, stays] = runs.as_slice() else {
        panic!("two sessions run no more: {rows:?}");
    };
    let waits = &ids("queued")[0];

    // A session runs as soon as its shell does. This is not about an end while the agent starts, so its agent has to be there.
    poll(|| scrollback(page, ended))
        .timeout(15_000)
        .until(|text| text.contains("MOCK_CLAUDE_SESSION:"));
    kill(page, ended);
    // It keeps its place until its process has ended.
    poll(|| status(page, ended))
        .timeout(10_000)
        .to_be(Some("exited".to_owned()));
    // The one that waited keeps its id.
    poll(|| status(page, waits))
        .timeout(15_000)
        .to_be(Some("running".to_owned()));
    assert_eq!(status(page, stays).as_deref(), Some("running"));
    assert_eq!(counts(&sessions(page)), (2, 0));
}
