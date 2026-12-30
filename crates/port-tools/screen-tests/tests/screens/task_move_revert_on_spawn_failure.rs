//! A move that the core refuses, such as into a column whose agent cannot start. Without these tests the card could stay in a column
//! where the task is not, or go back without a word on why.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "task move revert on spawn failure > move into auto-spawn column reverts when main process throws, and toast shows the error",
        goes_back_with_reason,
    ),
    (
        "task move revert on spawn failure > subsequent successful move still works after a failed move",
        next_move_works,
    ),
]);

const TITLE: &str = "Task To Revert";

#[derive(Deserialize)]
struct Lanes {
    todo: String,
    planning: String,
}

/// The board with one task in To Do that never had an agent.
#[track_caller]
fn launch() -> Page {
    OneAgent {
        without_session: true,
        task: json!({ "title": TITLE, "base_branch": "main" }),
        ..OneAgent::default()
    }
    .launch()
}

#[track_caller]
fn lanes(page: &Page) -> Lanes {
    page.read(
        "async () => {
          const lanes = await window.electronAPI.swimlanes.list();
          return {
            todo: lanes.find((lane) => lane.role === 'todo')?.id ?? '',
            planning: lanes.find((lane) => lane.name === 'Planning')?.id ?? '',
          };
        }",
        Value::Null,
    )
}

fn column(page: &Page, name: &str) -> Locator {
    page.locator(&format!(r#"[data-swimlane-name="{name}"]"#))
}

/// Has the core refuse the next move with these words.
#[track_caller]
fn refuse_next_move(page: &Page, reason: &str) {
    page.evaluate_with(
        "(reason) => { window.__mockTaskMoveThrow = reason; }",
        reason,
    );
}

/// Moves the task as the end of a drag does.
#[track_caller]
fn move_to(page: &Page, lane: &str) {
    page.evaluate_with(
        "async ([taskId, targetSwimlaneId]) => {
          await window.__zustandStores.board.getState()
            .moveTask({ taskId, targetSwimlaneId, targetPosition: 0 }, true);
        }",
        [TASK, lane],
    );
}

fn failure_toast(page: &Page) -> Locator {
    page.get_by_test_id("toast")
        .having_text("Couldn't move task")
}

fn goes_back_with_reason() {
    let page = launch();
    column(&page, "Planning").wait_visible(5_000);
    let lanes = lanes(&page);
    assert_ne!(lanes.todo, "", "there is no To Do");
    assert_ne!(lanes.planning, "", "there is no Planning");
    let words = format!("text={TITLE}");
    let todo_card = column(&page, "To Do").locator(&words);
    expect(&todo_card).to_be_visible();

    let reason = "Cannot switch to branch 'main': you have uncommitted changes. \
                  Commit or stash your changes, or enable worktree mode for this task.";
    refuse_next_move(&page, reason);
    move_to(&page, &lanes.planning);

    // The page reads the board again, and the core never moved the task.
    let lane_of_task = || -> Option<String> {
        page.read(
            "(id) => {
              const { tasks } = window.__zustandStores.board.getState();
              return tasks.find((task) => task.id === id)?.swimlane_id ?? null;
            }",
            TASK,
        )
    };
    poll(lane_of_task)
        .timeout(3_000)
        .pauses(&[50, 100, 200, 300])
        .to_be(Some(lanes.todo));
    expect(&todo_card).timeout(3_000).to_be_visible();
    expect(&column(&page, "Planning").locator(&words)).to_have_count(0);

    let toast = failure_toast(&page);
    expect(&toast).timeout(3_000).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Couldn't move task");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(reason);
}

fn next_move_works() {
    let page = launch();
    let planning = lanes(&page).planning;
    let todo_card = column(&page, "To Do").get_by_text(TITLE);
    let planning_card = column(&page, "Planning").get_by_text(TITLE);

    refuse_next_move(&page, "boom");
    move_to(&page, &planning);
    expect(&failure_toast(&page)).to_be_visible();
    expect(&todo_card).to_be_visible();
    expect(&planning_card).to_have_count(0);

    // Only the first move is refused. The card arrives, and stays.
    move_to(&page, &planning);
    expect(&planning_card).to_be_visible();
    settle_frames(&page, 2);
    expect(&planning_card).to_be_visible();
    expect(&todo_card).to_have_count(0);
}
