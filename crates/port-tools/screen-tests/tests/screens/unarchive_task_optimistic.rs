//! A finished task that is taken back to the board. Without these its card could come only after the core has answered, stay on the board
//! when the core refused, or say for ever that an agent resumes.
use crate::app::{launch_seeded, settle_frames};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "unarchiveTask - optimistic card presence > task appears in tasks[] with archived_at:null before IPC resolves",
        shows_before_the_answer,
    ),
    (
        "unarchiveTask - failure path rollback > IPC rejection reverts tasks and archivedTasks, shows error toast",
        goes_back_when_refused,
    ),
    (
        "unarchiveTask - spawnProgress lifecycle > spawnProgress is set to \"Resuming agent...\" during IPC window for auto_spawn lane",
        says_that_it_resumes,
    ),
    (
        "unarchiveTask - spawnProgress lifecycle > spawnProgress is NOT set when target lane has auto_spawn=false",
        no_agent_in_todo,
    ),
    (
        "unarchiveTask - spawnProgress lifecycle > spawnProgress is cleared after failure path (finally block covers rejection)",
        no_label_left_over,
    ),
]);

const RESUMING: &str = "Resuming agent...";

/// The dialog with the finished tasks, and in it the only one.
#[track_caller]
fn open() -> Page {
    let page = launch_seeded(include_str!("seeds/unarchive_task_optimistic.js"));
    page.get_by_test_id("expand-completed-btn").click();
    expect(&finished(&page)).to_have_count(1);
    page
}

fn finished(page: &Page) -> Locator {
    page.get_by_test_id("completed-tasks-dialog")
        .get_by_test_id("completed-task-row")
}

fn card_in(page: &Page, lane: &str) -> Locator {
    page.locator(&format!(
        r#"[data-swimlane-name="{lane}"] [data-task-id="task-one"]"#
    ))
}

/// Restores the task as a user does. The core answers only after `answer`, and with a reason it refuses.
#[track_caller]
fn restore_held(page: &Page, lane: &str, refusal: Option<&str>) {
    page.evaluate_with(
        "(refusal) => {
          const tasks = window.electronAPI.tasks;
          const restore = tasks.unarchive;
          tasks.unarchive = async (...given) => {
            tasks.unarchive = restore;
            await new Promise((resolve) => { window.__releaseRestore = resolve; });
            if (refusal !== null) throw new Error(refusal);
            return restore(...given);
          };
        }",
        refusal,
    );
    finished(page).get_by_test_id("restore-task-btn").click();
    page.get_by_role(&Role::exactly("button", lane))
        .last()
        .click();
}

/// Lets the core answer, and the page draw what follows from it.
#[track_caller]
fn answer(page: &Page) {
    page.evaluate("() => { window.__releaseRestore(); }");
    settle_frames(page, 2);
}

#[track_caller]
fn expect_refusal(page: &Page, body: &str) {
    let title = "Couldn't restore task";
    let toast = page.get_by_test_id("toast").having_text(title);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text(title);
    expect(&toast.get_by_test_id("toast-body")).to_have_text(body);
}

fn shows_before_the_answer() {
    let page = open();
    let card = card_in(&page, "Planning");
    expect(&card).to_have_count(0);
    restore_held(&page, "Planning", None);
    expect(&card).to_be_visible();
    expect(&finished(&page)).to_have_count(0);

    answer(&page);
    expect(&card).to_be_visible();
    expect(&finished(&page)).to_have_count(0);
}

fn goes_back_when_refused() {
    let page = open();
    let card = card_in(&page, "Planning");
    restore_held(
        &page,
        "Planning",
        Some("Worktree locked by another process"),
    );
    expect(&card).to_be_visible();

    answer(&page);
    expect(&card).to_have_count(0);
    expect(&finished(&page)).to_have_count(1);
    expect_refusal(&page, "Worktree locked by another process.");
}

fn says_that_it_resumes() {
    let page = open();
    let card = card_in(&page, "Planning");
    restore_held(&page, "Planning", None);
    expect(&card).to_contain_text(RESUMING);

    answer(&page);
    expect(&card).to_be_visible();
    expect(&card).not().to_contain_text(RESUMING);
}

fn no_agent_in_todo() {
    let page = open();
    let card = card_in(&page, "To Do");
    restore_held(&page, "To Do", None);
    expect(&card).to_be_visible();
    settle_frames(&page, 2);
    expect(&card).not().to_contain_text(RESUMING);

    answer(&page);
    expect(&card).not().to_contain_text(RESUMING);
}

fn no_label_left_over() {
    let page = open();
    restore_held(&page, "Planning", Some("Spawn rejected for test"));
    expect(&card_in(&page, "Planning")).to_contain_text(RESUMING);
    answer(&page);
    expect(&finished(&page)).to_have_count(1);
    expect_refusal(&page, "Spawn rejected for test.");

    // In a column without an agent a label that was left over would show. The answer would take it away, so it is held back.
    restore_held(&page, "To Do", None);
    let card = card_in(&page, "To Do");
    expect(&card).to_be_visible();
    expect(&card).not().to_contain_text(RESUMING);
    answer(&page);
}
