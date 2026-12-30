//! Each task remembers whether its Changes panel was open. Without these it opens closed the next time, or the state goes to another project.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Task detail view-state persistence > hydrates an open Changes panel from the persisted blob, with no interaction",
        opens_as_it_was,
    ),
    (
        "Task detail view-state persistence > persists a Changes-panel toggle via setDetailViewState with the stamped projectId",
        saves_for_its_project,
    ),
]);

/// Opens the window of a task with this saved state, which is a text with JSON or null.
#[track_caller]
fn open(saved: &Value) -> Page {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "worktree_path": "/mock/worktrees/view-state",
            "branch_name": "feature/view-state",
            "base_branch": "main",
            "detail_view_state": saved,
        }),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=The one task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    page
}

/// Only an open Changes panel has this button.
#[track_caller]
fn expect_open_panel(page: &Page) {
    expect(&page.get_by_test_id("changes-expand"))
        .timeout(10_000)
        .to_be_visible();
}

fn opens_as_it_was() {
    let page = open(&json!(r#"{"changesOpen":true}"#));
    expect_open_panel(&page);
}

fn saves_for_its_project() {
    let page = open(&Value::Null);
    page.get_by_test_id("changes-toggle").click();
    expect_open_panel(&page);
    // The page saves a moment later.
    let project = || {
        page.evaluate_with(
            "(task) => window.__mockDetailViewStateCalls
              ?.find((call) => call.taskId === task && call.state?.changesOpen === true)?.projectId",
            TASK,
        )
    };
    poll(project).to_be(PROJECT);
}
