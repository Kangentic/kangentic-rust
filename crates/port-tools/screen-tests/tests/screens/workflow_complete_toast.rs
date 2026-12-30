//! The notice that all tasks of a workflow are in Done. Without this the user hears nothing of it, or loses a click to a card that has
//! nothing to open: a finished workflow is in no list any more.
use serde_json::{Value, json};

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Workflow complete toast > names the workflow and counts its tasks in Done",
        names_and_counts,
    ),
    (
        "Workflow complete toast > a one-task workflow reads in the singular",
        one_task,
    ),
    (
        "Workflow complete toast > the card opens nothing: a click on its centre falls through and the board stays",
        opens_nothing,
    ),
]);

/// The board after the core has said that a workflow with so many tasks is complete.
#[track_caller]
fn open_and_complete(task_count: u32) -> Page {
    let page = launch_seeded(include_str!("seeds/workflow_complete_toast.js"));
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(10_000);
    // The notice would go after 4 seconds. This keeps it for the click.
    page.evaluate(
        "() => {
          window.__zustandStores.config.setState(({ config }) => {
            const { notifications } = config;
            const toasts = { ...notifications.toasts, durationSeconds: 60 };
            return { config: { ...config, notifications: { ...notifications, toasts } } };
          });
        }",
    );
    // Nobody would hear it before the app listens.
    poll(|| page.evaluate("() => typeof window.__mockFireWorkflowCompleted === 'function'"))
        .to_be(true);
    page.evaluate_with(
        "(completed) => { window.__mockFireWorkflowCompleted(completed); }",
        json!({
            "workflowId": "wf-finished",
            "title": "Usage budgets",
            "taskCount": task_count,
            "projectId": "proj-workflow-complete",
        }),
    );
    page
}

fn names_and_counts() {
    let page = open_and_complete(3);
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Workflow complete");
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text(r#"All 3 tasks of "Usage budgets" are in Done."#);
    expect(&toast).to_have_attribute("data-variant", "success");
}

fn one_task() {
    let page = open_and_complete(1);
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text(r#"The task of "Usage budgets" is in Done."#);
}

/// What the user looks at: the view, and the workflow that is chosen in it.
#[track_caller]
fn board_state(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const { board, workflow } = window.__zustandStores;
          return [board.getState().activeView, workflow.getState().selectedWorkflowId];
        }",
    )
}

fn opens_nothing() {
    let page = open_and_complete(3);
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_have_count(1);
    assert_eq!(board_state(&page), json!(["board", null]));

    // A box says nothing about who takes a click there. What lies on top does.
    let (x, y) = toast.bounding_box().middle();
    let (x, y) = (x.round(), y.round());
    let falls_through = page.evaluate_with(
        r#"([x, y]) => {
          const card = document.querySelector('[data-testid="toast"]');
          const hit = document.elementFromPoint(x, y);
          return !!card && !!hit && !card.contains(hit);
        }"#,
        [x, y],
    );
    assert_eq!(
        falls_through, true,
        "the card took the click, so something opens from it"
    );

    page.mouse_click(x, y);
    // A card that opens something closes itself on the click.
    expect(&toast).to_have_count(1);
    expect(&page.get_by_test_id("workflows-view")).to_be_hidden();
    assert_eq!(board_state(&page), json!(["board", null]));
}
