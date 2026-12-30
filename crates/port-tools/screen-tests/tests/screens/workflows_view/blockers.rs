//! Add blocker: which tasks the selected one can wait for, those of the board that are in no workflow too, and what a card says about a
//! blocker that nobody can read.
use serde_json::json;

use super::{RUNNING, View, board_task, more, running_seed};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::workflow_seed::WorkflowSeed;

/// The project of a task that no board here has.
const MISSING_PROJECT: &str = "project-missing";

/// #419 also waits for a task of a project that is not here. That one cannot be read, or it is gone.
fn seed_with_missing_blocker(is_unreadable: bool) -> WorkflowSeed {
    let mut values = json!({
        "links": [{
            "workflow_id": "wf-usage", "blocker_task_id": "t900", "blocked_task_id": "t419",
            "blocker_project_id": MISSING_PROJECT,
        }],
    });
    if is_unreadable {
        values["unreadableProjects"] = json!([MISSING_PROJECT]);
    }
    WorkflowSeed {
        after: more(&values),
        ..running_seed()
    }
}

/// The running workflow beside three tasks of the board that are in none: in Code Review, in Done and in To Do.
fn seed_with_board_tasks() -> WorkflowSeed {
    let mut seed = running_seed();
    seed.tasks.extend([
        board_task(1208, "Fix the release notes link", 3, 100),
        board_task(1209, "Bump the protocol", 6, 101),
        board_task(1212, "Tidy the changelog", 0, 102),
    ]);
    seed
}

/// The menu of Add blocker for #419, which waits in To Do.
struct Blockers {
    view: View,
    button: Locator,
    /// The tasks of the workflow.
    options: Locator,
    /// The tasks of the board that are in no workflow.
    board_tasks: Locator,
    find: Locator,
}

impl Blockers {
    #[track_caller]
    fn of(seed: &WorkflowSeed) -> Self {
        let view = View::open(seed, RUNNING);
        view.card("t419").click();
        Self {
            button: view.by_id("workflow-add-blocker"),
            options: view.by_id("workflow-add-blocker-option"),
            board_tasks: view.by_id("workflow-add-blocker-board-task"),
            find: view.by_id("workflow-add-blocker-find"),
            view,
        }
    }

    fn page(&self) -> &Page {
        &self.view.page
    }

    fn option(&self, key: &str) -> Locator {
        self.page().locator(&format!(
            r#"[data-testid="workflow-add-blocker-option"][data-task-key="{key}"]"#
        ))
    }

    fn board_task(&self, id: &str) -> Locator {
        self.page().locator(&format!(
            r#"[data-testid="workflow-add-blocker-board-task"][data-task-id="{id}"]"#
        ))
    }

    #[track_caller]
    fn expect_both_lists(&self) {
        expect(&self.board_tasks).to_have_count(2);
        expect(&self.options).to_have_count(5);
    }
}

pub fn choices() {
    let blockers = Blockers::of(&running_seed());
    blockers.button.click();
    // Not the two that are done, not the task itself, and not #418, which waits for it.
    expect(&blockers.options).to_have_count(5);
    expect(&blockers.option("t418")).to_have_count(0);
    blockers.option("t414").click();
    expect(&blockers.view.link_row("t414")).to_be_visible();
    expect(&blockers.view.card("t419")).to_contain_text("Blocked by #414...");
}

/// As long as nobody knows whether the other task is done, this one waits.
pub fn unreadable() {
    let view = View::open(&seed_with_missing_blocker(true), RUNNING);
    expect(&view.card("t419")).to_contain_text("Blocked by a task...");
    view.card("t419").click();
    // The inspector has a row only for what it can name.
    expect(&view.by_id("workflow-link-row")).to_have_count(1);
    expect(&view.link_row("t418")).to_be_visible();
}

pub fn gone() {
    let view = View::open(&seed_with_missing_blocker(false), RUNNING);
    expect(&view.card("t419")).to_contain_text("Queued...");
}

pub fn none_left() {
    let blockers = Blockers::of(&running_seed());
    for remaining in (1..=5).rev() {
        blockers.button.click();
        expect(&blockers.options).to_have_count(remaining);
        blockers.options.first().click();
        expect(&blockers.options).to_have_count(0);
    }
    // The board could have tasks still, so the button stays on and the menu says it.
    expect(&blockers.button).to_be_enabled();
    blockers.button.click();
    expect(&blockers.view.by_id("workflow-add-blocker-empty"))
        .to_have_text("No task it can wait for.");
    expect(&blockers.options).to_have_count(0);
}

/// A task that is at work already comes into the workflow where it is.
pub fn from_the_board() {
    let blockers = Blockers::of(&seed_with_board_tasks());
    let Blockers {
        view,
        options,
        board_tasks,
        ..
    } = &blockers;
    let divider = view.by_id("workflow-add-blocker-divider");
    blockers.button.click();
    // Not the one in Done, and the newest first.
    expect(board_tasks).to_have_count(2);
    expect(&board_tasks.nth(0)).to_have_attribute("data-task-id", "t1212");
    expect(&board_tasks.nth(1)).to_have_attribute("data-task-id", "t1208");
    expect(options).to_have_count(5);
    expect(&divider).to_be_visible();

    blockers.find.fill("#1208");
    expect(board_tasks).to_have_count(1);
    expect(options).to_have_count(0);
    expect(&divider).to_have_count(0);

    board_tasks.first().click();
    expect(&view.card("t1208")).to_be_visible();
    expect(&view.link_row("t1208")).to_be_visible();
}

pub fn find() {
    let blockers = Blockers::of(&seed_with_board_tasks());
    let Blockers {
        view,
        button,
        options,
        board_tasks,
        find,
    } = &blockers;
    let menu = view.by_id("workflow-add-blocker-menu");
    button.click();
    blockers.expect_both_lists();
    expect(&blockers.board_task("t1208")).to_contain_text("Code Review");
    expect(&blockers.board_task("t1212")).to_contain_text("To Do");

    // Capital letters make no difference.
    find.fill("RELEASE NOTES");
    expect(board_tasks).to_have_count(1);
    expect(&board_tasks.first()).to_have_attribute("data-task-id", "t1208");
    expect(options).to_have_count(0);

    find.fill("1208");
    expect(board_tasks).to_have_count(1);
    expect(&board_tasks.first()).to_have_attribute("data-task-id", "t1208");

    find.fill("zzz no such task");
    expect(board_tasks).to_have_count(0);
    expect(options).to_have_count(0);
    expect(&view.by_id("workflow-add-blocker-empty")).to_have_text("No task matches.");

    // It starts empty each time, whichever way it was closed.
    button.click();
    expect(&menu).to_have_count(0);
    button.click();
    expect(find).to_have_value("");
    blockers.expect_both_lists();
    find.fill("1212");
    expect(board_tasks).to_have_count(1);
    view.page.press("Escape");
    expect(&menu).to_have_count(0);
    button.click();
    expect(find).to_have_value("");
    blockers.expect_both_lists();
}
