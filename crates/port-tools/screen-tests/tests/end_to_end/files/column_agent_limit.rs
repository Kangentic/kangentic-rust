//! A column runs no more agents than its own limit says, whatever is free elsewhere. The next task in line starts as soon as one leaves.
//!
//! If the limit did nothing, agents that must not work side by side would. If nobody were called when a place gets free, a task would wait
//! for ever while its card says that it is next.
//!
//! The cases follow each other on one board: each begins with the agents that the one before it left.
use std::fs;
use std::rc::Rc;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::{Desk, settings};
use crate::board::{column_id, create_task, move_task, task_id};
use crate::expect::{expect, poll, until_it_passes};
use crate::folders::Data;
use crate::locator::Find;
use crate::page::Page;
use crate::runner::{File, shared};
use crate::sessions::{sessions_of, wait_for_task_scrollback};

pub const FILE: File = File::in_order(&[
    (
        "Column agent limit > runs one agent, queues the rest with global slots free, and starts the next when the first leaves",
        starts_the_next_when_one_leaves,
    ),
    (
        "Column agent limit > a task arriving with a running agent pauses, queues, and resumes on its turn",
        pauses_until_its_turn,
    ),
    (
        "Column agent limit > a waiting task moved up the line starts first",
        follows_the_order_of_the_cards,
    ),
    (
        "Column agent limit > turning the limit off starts what waits",
        starts_all_without_a_limit,
    ),
    (
        "Column agent limit > a limit that leaves the board file starts what waits",
        starts_all_when_the_file_has_no_limit,
    ),
]);

const FIRST: &str = "Limit first";
const SECOND: &str = "Limit second";

/// Eight agents may run, and one of them in Executing.
fn desk() -> Rc<Desk> {
    shared(|| {
        let name = "column-agent-limit";
        let mut settings = settings(&["claude"], "default");
        settings["agent"]["maxConcurrentSessions"] = json!(8);
        // The mock writes a conversation there, as Claude does. An agent that is paused without one starts anew.
        let environment = [("MOCK_CLAUDE_TRANSCRIPT_FOLDER", name)];
        let desk = Desk::open(Data::new(name), name, &settings, &environment);
        set_limit(&desk.page, Some(1));
        desk
    })
}

/// How many agents may run in Executing.
fn set_limit(page: &Page, most: Option<u32>) {
    page.evaluate_with(
        "(column) => window.electronAPI.swimlanes.update(column)",
        json!({ "id": column_id(page, "Executing"), "max_agents": most }),
    );
}

/// What the session of a task does. One that waits to go on stands beside the paused one until it starts. Then the one that waits
/// counts.
fn status(page: &Page, title: &str) -> Option<String> {
    let mut rows = sessions_of(page, &task_id(page, title));
    rows.retain(|row| row.status != "exited");
    let place = rows.iter().position(|row| row.status != "suspended");
    let row = rows.into_iter().nth(place.unwrap_or_default());
    row.map(|row| row.status)
}

#[track_caller]
fn comes_to(page: &Page, title: &str, wanted: &str) {
    poll(|| status(page, title))
        .timeout(15_000)
        .to_be(Some(wanted.to_owned()));
}

/// To the top of the column, as the board does it for a drag to there.
fn move_to_top(page: &Page, title: &str, column: &str) {
    move_task(page, &task_id(page, title), &column_id(page, column));
}

fn move_to_end(page: &Page, title: &str, column: &str) {
    page.evaluate_with(
        "(move) => window.electronAPI.tasks.move(move)",
        json!({ "taskId": task_id(page, title), "targetSwimlaneId": column_id(page, column) }),
    );
}

/// A session that has neither ended nor paused.
#[derive(Deserialize)]
struct Agent {
    id: String,
    /// Whether it goes on with a conversation.
    resuming: Option<bool>,
}

fn agent_of(page: &Page, title: &str) -> Option<Agent> {
    page.read(
        "async (id) => (await window.electronAPI.sessions.list())
          .find((session) => session.taskId === id && session.status !== 'exited' && session.status !== 'suspended') ?? null",
        task_id(page, title),
    )
}

fn starts_the_next_when_one_leaves() {
    let desk = desk();
    let page = &desk.page;
    create_task(page, FIRST, "One");
    create_task(page, SECOND, "Two");
    move_to_top(page, FIRST, "Executing");
    comes_to(page, FIRST, "running");
    move_to_top(page, SECOND, "Executing");
    comes_to(page, SECOND, "queued");
    let card = page.locator("[data-task-id]").having_text(SECOND);
    expect(&card.get_by_test_id("status-bar"))
        .timeout(10_000)
        .to_have_text("Next in line...");

    // The agent goes on in the other column, so no process ends. Only the move itself can call the next one.
    move_to_top(page, FIRST, "Planning");
    comes_to(page, SECOND, "running");
    assert_eq!(status(page, FIRST).as_deref(), Some("running"));
}

/// The second task has the only place in Executing, and the agent of the first one runs in Planning.
fn pauses_until_its_turn() {
    let desk = desk();
    let page = &desk.page;
    // A session runs as soon as its shell does. An agent that is paused before it has a conversation has nothing to go on with.
    let marker = "MOCK_CLAUDE_CONVERSATION:";
    wait_for_task_scrollback(page, &task_id(page, FIRST), marker, 15_000);
    let id = |agent: Option<Agent>| agent.map(|agent| agent.id);
    let before = id(agent_of(page, FIRST));

    move_to_top(page, FIRST, "Executing");
    comes_to(page, FIRST, "queued");
    assert_ne!(id(agent_of(page, FIRST)), before);

    move_to_top(page, SECOND, "Planning");
    comes_to(page, FIRST, "running");
    let resuming = agent_of(page, FIRST).and_then(|agent| agent.resuming);
    assert_eq!(resuming, Some(true));
}

/// The first task has the only place in Executing.
fn follows_the_order_of_the_cards() {
    let desk = desk();
    let page = &desk.page;
    let (early, late) = ("Limit arrived first", "Limit arrived last");
    for title in [early, late] {
        create_task(page, title, "In line");
        move_to_end(page, title, "Executing");
        comes_to(page, title, "queued");
    }
    move_to_top(page, late, "Executing");
    move_to_top(page, FIRST, "Planning");
    comes_to(page, late, "running");
    assert_eq!(status(page, early).as_deref(), Some("queued"));
}

/// The place in Executing is taken, and one task waits already.
fn starts_all_without_a_limit() {
    let desk = desk();
    let page = &desk.page;
    let title = "Limit waiting";
    create_task(page, title, "Three");
    move_to_top(page, title, "Executing");
    comes_to(page, title, "queued");
    set_limit(page, None);
    comes_to(page, title, "running");
}

/// Agents run in Executing, and none waits. No session ends when a teammate takes the limit away, so the change of the file has to call the
/// next one.
fn starts_all_when_the_file_has_no_limit() {
    let desk = desk();
    let page = &desk.page;
    let file = desk.project.path().join("kangentic.json");
    let board = || -> Option<Value> { serde_json::from_str(&fs::read_to_string(&file).ok()?).ok() };
    let limit = |board: &Value| {
        let mut columns = board["columns"].as_array().into_iter().flatten();
        let column = columns.find(|column| column["name"] == "Executing");
        column.and_then(|column| column["maxAgents"].as_u64())
    };
    set_limit(page, Some(1));
    poll(|| board().as_ref().and_then(limit))
        .timeout(15_000)
        .to_be(Some(1));
    let title = "Limit from the file";
    create_task(page, title, "Four");
    move_to_top(page, title, "Executing");
    comes_to(page, title, "queued");

    // The program takes no notice of a change right after its own write, so another one comes until the task starts.
    let mut attempt = 0;
    until_it_passes(30_000, || {
        attempt += 1;
        let mut pulled = board().expect("a board file to change");
        let columns = pulled["columns"].as_array_mut().into_iter().flatten();
        for column in columns.filter_map(Value::as_object_mut) {
            if column["name"] == "Executing" {
                column.shift_remove("maxAgents");
                column.insert("description".to_owned(), format!("Pull {attempt}").into());
            }
        }
        fs::write(&file, format!("{pulled:#}")).expect("a board file");
        poll(|| status(page, title))
            .timeout(3_000)
            .to_be(Some("running".to_owned()));
    });
}
