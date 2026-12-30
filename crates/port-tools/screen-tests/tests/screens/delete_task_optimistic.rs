//! A deleted card leaves the board at once, before the core has answered. When the core refuses, the card comes back to its place and a
//! notice says why.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::board::toast_count_right_now;
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "deleteTask - optimistic removal > task disappears from tasks[] before IPC resolves",
        leaves_at_once,
    ),
    (
        "deleteTask - failure path rollback > IPC rejection restores task to its original swimlane and position",
        comes_back_to_its_place,
    ),
    (
        "deleteTask - failure path rollback > subsequent successful delete works after a failed one",
        works_after_a_failure,
    ),
    (
        "deleteTask - rapid double delete > two rapid deletes for the same task settle without ghosts or error toasts",
        twice,
    ),
    (
        "deleteTask - TaskCard context menu caller survives re-throw > error toast shown, card reappears, confirm dialog closed after context-menu delete failure",
        refused_from_the_menu,
    ),
    (
        "deleteTask - TaskDetailDialog handleDelete skips success toast on failure > error toast appears but no Task deleted info toast when IPC rejects",
        refused_from_the_window,
    ),
    (
        "deleteTask - archivedTasks primary hit > task seeded in archivedTasks is removed; tasks[] is unaffected",
        from_the_completed_ones,
    ),
]);

const FAILURE: &str = "Couldn't delete task";
const NO_WAY_BACK: &str = "This action cannot be undone.";
/// The next delete has no answer until `answer_delete`.
const HOLD: &str = "() => { window.__mockTaskDeleteDeferred = true; }";
/// A completed task beside the one on the board.
const COMPLETED: &str = "window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const done = state.swimlanes.find((lane) => lane.name === 'Done');
  state.archivedTasks.push({
    ...state.tasks[0], id: 'task-completed', display_id: 2, title: 'The completed task', swimlane_id: done.id, archived_at: now,
  });
});";

/// A board with one task in To Do that has no agent.
#[track_caller]
fn open_with(after: &str) -> Page {
    OneAgent {
        without_session: true,
        after: after.to_owned(),
        ..OneAgent::default()
    }
    .launch()
}

fn card(page: &Page) -> Locator {
    page.locator(&format!("[data-task-id=\"{TASK}\"]"))
}

/// The button that says yes. It is the last one with this word on the page.
fn confirm(page: &Page) -> Locator {
    page.locator("button").having_text("Delete").last()
}

/// Deletes the card as a person does: its menu, then the question.
#[track_caller]
fn delete_from_menu(page: &Page) {
    card(page).right_click();
    page.get_by_test_id("context-delete-task").click();
    expect(&page.get_by_text(NO_WAY_BACK)).to_be_visible();
    page.get_by_role(&Role::exactly("button", "Delete")).click();
}

#[track_caller]
fn answer_delete(page: &Page) {
    page.evaluate("() => { window.__mockTaskDeleteResolve?.(); }");
}

/// The core refuses the next delete with these words.
#[track_caller]
fn refuse_next(page: &Page, why: &str) {
    page.evaluate_with("(why) => { window.__mockTaskDeleteThrow = why; }", why);
}

#[track_caller]
fn expect_failure(page: &Page, why: &str) {
    let toast = page.get_by_test_id("toast").having_text(FAILURE);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text(FAILURE);
    expect(&toast.get_by_test_id("toast-body")).to_have_text(why);
}

fn leaves_at_once() {
    let page = open_with("");
    let card = card(&page);
    expect(&card).to_be_visible();
    page.evaluate(HOLD);
    delete_from_menu(&page);

    expect(&card).to_have_count(0);
    // The core has the question and has not answered.
    assert_eq!(
        page.evaluate("() => typeof window.__mockTaskDeleteResolve"),
        "function"
    );
    answer_delete(&page);
    settle_frames(&page, 2);
    expect(&card).to_have_count(0);
    assert_eq!(toast_count_right_now(&page, FAILURE), 0);
}

fn comes_back_to_its_place() {
    let page = open_with("");
    let cards = page.locator(r#"[data-swimlane-name="To Do"] [data-task-id]"#);
    page.evaluate_with(
        "async (project) => {
          const lanes = await window.electronAPI.swimlanes.list();
          const lane = lanes.find((one) => one.name === 'To Do').id;
          await window.electronAPI.tasks.create({ title: 'Second Task', description: '', swimlane_id: lane });
          window.__mockFireTaskUpdatedByAgent('second', 'Second Task', project);
        }",
        PROJECT,
    );
    expect(&cards).to_have_count(2);
    expect(&cards.first()).to_have_attribute("data-task-id", TASK);

    // The answer waits, so the card is seen to leave before it comes back.
    page.evaluate(
        "() => {
          const tasks = window.electronAPI.tasks;
          const originalDelete = tasks.delete;
          tasks.delete = async () => {
            tasks.delete = originalDelete;
            await new Promise((resolve) => { window.__refuseDelete = resolve; });
            throw new Error('Worktree cleanup failed');
          };
        }",
    );
    delete_from_menu(&page);
    expect(&cards).to_have_count(1);
    page.evaluate("() => { window.__refuseDelete(); }");

    // It is above the other card again.
    expect(&cards).to_have_count(2);
    expect(&cards.first()).to_have_attribute("data-task-id", TASK);
    expect_failure(&page, "Worktree cleanup failed.");
}

fn works_after_a_failure() {
    let page = open_with("");
    let card = card(&page);
    refuse_next(&page, "first failure");
    delete_from_menu(&page);
    expect_failure(&page, "First failure.");
    expect(&card).to_be_visible();

    delete_from_menu(&page);
    expect(&card).to_have_count(0);
    settle_frames(&page, 2);
    expect(&card).to_have_count(0);
}

fn twice() {
    let page = open_with("");
    let card = card(&page);
    // Only the first one is held, so the second has its answer at once.
    page.evaluate(HOLD);
    delete_from_menu(&page);
    expect(&card).to_have_count(0);

    // The card is gone, so there is nothing to press for the second.
    let failure = page.evaluate_with(
        "async (id) => {
          try {
            await window.__zustandStores.board.getState().deleteTask(id);
            return null;
          } catch (error) {
            return String(error);
          }
        }",
        TASK,
    );
    assert_eq!(failure, Value::Null);
    // The core hears both, and puts them in order.
    let count = page.evaluate_with("(id) => window.__mockTaskDeleteCallCount?.[id]", TASK);
    assert_eq!(count, json!(2));

    answer_delete(&page);
    settle_frames(&page, 2);
    expect(&card).to_have_count(0);
    assert_eq!(toast_count_right_now(&page, FAILURE), 0);
}

fn refused_from_the_menu() {
    let page = open_with("");
    refuse_next(&page, "forced delete failure");
    card(&page).first().right_click();
    let delete = page.get_by_test_id("context-delete-task");
    delete.wait_visible(3_000);
    delete.click();
    expect(&confirm(&page)).timeout(3_000).to_be_visible();
    confirm(&page).click();

    expect_failure(&page, "Forced delete failure.");
    let in_its_column = format!("[data-swimlane-name=\"To Do\"] [data-task-id=\"{TASK}\"]");
    expect(&page.locator(&in_its_column)).to_be_visible();
    // The question goes away, also when the answer is no.
    expect(&page.locator(&format!("text={NO_WAY_BACK}")))
        .timeout(3_000)
        .to_be_hidden();
}

fn refused_from_the_window() {
    let page = open_with("");
    // A task in To Do without an agent opens as a form, which has the button.
    card(&page).first().click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);
    let delete = window.locator("button").having_text("Delete").first();
    delete.wait_visible(3_000);
    refuse_next(&page, "forced delete failure");
    delete.click();
    expect(&page.locator(&format!("text={NO_WAY_BACK}")))
        .timeout(3_000)
        .to_be_visible();
    confirm(&page).click();

    expect_failure(&page, "Forced delete failure.");
    // A notice of success would come in the same step as that of the failure, so it would be there by now.
    assert_eq!(toast_count_right_now(&page, "Task deleted"), 0);
}

fn from_the_completed_ones() {
    let page = open_with(COMPLETED);
    let on_the_board = card(&page);
    expect(&on_the_board).to_be_visible();
    page.get_by_test_id("expand-completed-btn").click();
    let rows = page
        .get_by_test_id("completed-tasks-dialog")
        .get_by_test_id("completed-task-row");
    expect(&rows).to_have_count(1);
    rows.get_by_test_id("delete-task-btn").click();
    expect(&page.get_by_text_exactly("Delete completed task").last()).to_be_visible();
    page.get_by_role(&Role::exactly("button", "Delete")).click();

    expect(&rows).to_have_count(0);
    settle_frames(&page, 2);
    expect(&rows).to_have_count(0);
    // The card on the board is another task.
    expect(&on_the_board).to_have_count(1);
    assert_eq!(toast_count_right_now(&page, FAILURE), 0);
}
