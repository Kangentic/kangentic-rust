//! The notice that a workflow cannot go on. Without this the user is told although they turned it off, or does not get from the notice
//! to the task that it names. Which news raises one, and its text, has tests of its own.
use serde_json::{Value, json};

use crate::app::launch_seeded;
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Workflow stalled toast > no toast while the setting is off, and one again once it is back on",
        off_and_on,
    ),
    (
        "Workflow stalled toast > a click on the toast opens the task it names",
        opens_the_task,
    ),
]);

const TITLE: &str = "Refuse to spawn past the hard cap";

#[track_caller]
fn open() -> Page {
    let page = launch_seeded(include_str!("seeds/workflow_stalled_toast.js"));
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .wait_visible(10_000);
    // A notice goes after 4 seconds, and one that has gone would look like one that never came.
    set_toasts(&page, &json!({ "durationSeconds": 60 }));
    page
}

/// Puts these over the settings of the notices.
#[track_caller]
fn set_toasts(page: &Page, settings: &Value) {
    page.evaluate_with(
        "(settings) => {
          window.__zustandStores.config.setState(({ config }) => {
            const { notifications } = config;
            const toasts = { ...notifications.toasts, ...settings };
            return { config: { ...config, notifications: { ...notifications, toasts } } };
          });
        }",
        settings,
    );
}

/// The core says that the workflow stands still.
#[track_caller]
fn stall(page: &Page, reason: &str) {
    // Nobody would hear it before the app listens.
    poll(|| page.evaluate("() => typeof window.__mockFireWorkflowStalled === 'function'"))
        .to_be(true);
    page.evaluate_with(
        "(stalled) => { window.__mockFireWorkflowStalled(stalled); }",
        json!({
            "workflowId": "wf-stalled",
            "projectId": "proj-workflow-stalled",
            "taskId": "task-workflow-stalled",
            "taskTitle": TITLE,
            "reason": reason,
        }),
    );
}

fn off_and_on() {
    let page = open();
    let toasts = page.get_by_test_id("toast");
    stall(&page, "the first stall.");
    expect(&toasts).to_have_count(1);

    set_toasts(&page, &json!({ "onWorkflowStalled": false }));
    stall(&page, "the stall while off.");

    // The notice of the next one is the later sign: one for the stall before it would be here by now.
    set_toasts(&page, &json!({ "onWorkflowStalled": true }));
    stall(&page, "the stall once on again.");
    expect(&toasts.having_text("the stall once on again.")).to_have_count(1);
    assert_eq!(toast_count_right_now(&page, "the stall while off."), 0);
    assert_eq!(toast_count_right_now(&page, ""), 2);
}

fn opens_the_task() {
    let page = open();
    let window = page.get_by_test_id("task-detail-dialog");
    expect(&window).to_have_count(0);

    stall(&page, "the step check could not run.");
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_have_count(1);
    toast.get_by_test_id("toast-body").click();
    expect(&window).timeout(10_000).to_be_visible();
    expect(&window).to_contain_text(TITLE);
}
