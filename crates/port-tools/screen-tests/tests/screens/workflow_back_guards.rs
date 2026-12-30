//! The way back from an open workflow: Escape, the button for Back at the side of a mouse, and the first crumb. Without these tests a step
//! back acts below a window or a panel that lies over the page, opens a second Agent Monitor, or ends on the list and not on the board that
//! the user came from.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::values::{assert_matches, matches};
use crate::workflow_seed::{PROJECT, WorkflowSeed, canvas_card, tap_mouse_back};

pub const FILE: File = File::free(&[
    (
        "the Agent Monitor crumb raises the Monitor window and keeps the page while the Monitor is popped out",
        monitor_crumb,
    ),
    (
        "Escape closes only the Delete confirm over an open workflow, and the page stays on it",
        escape_over_confirm,
    ),
    (
        "the mouse back button is refused over a task window or the Settings panel, and goes back once they close",
        back_over_window,
    ),
    ("a crumb shows no tip while its word is on screen", no_tip),
    (
        "a workflow started from a card on a board goes back to that board on the mouse back button",
        back_to_board,
    ),
]);

const WORKFLOW: &str = "wf-back-guards";

/// A running workflow with one task in Executing, and one more task in To Do.
#[track_caller]
fn launch() -> Page {
    let seed = WorkflowSeed {
        tasks: vec![
            json!({
                "id": "task-in-workflow", "title": "Workflow task", "swimlane_id": "lane-2",
                "workflow_id": WORKFLOW, "base_branch": "main",
            }),
            json!({ "id": "task-in-todo", "title": "Plain todo task", "base_branch": "main" }),
        ],
        workflows: vec![json!({
            "id": WORKFLOW, "title": "Back guards plan", "state": "running", "color_slot": 1,
            "agent_name": null,
        })],
        // Dictation can wait for a long press of the same button.
        before: "window.__mockConfigOverrides = { dictation: { enabled: false } };".to_owned(),
        ..WorkflowSeed::default()
    };
    seed.launch()
}

/// Opens the workflow as if the user came from there.
#[track_caller]
fn open_from(page: &Page, origin: &Value) {
    page.evaluate_with(
        "([project, workflow, origin]) => {
          const { workflowsPage } = window.__zustandStores;
          workflowsPage.getState().close();
          workflowsPage.getState().openWorkflow(project, workflow, null, origin);
        }",
        json!([PROJECT, WORKFLOW, origin]),
    );
    expect(&page.get_by_test_id("workflows-view")).to_be_visible();
}

#[track_caller]
fn open_from_board(page: &Page) {
    open_from(page, &json!({ "kind": "board", "projectId": PROJECT }));
}

fn first_crumb(page: &Page) -> Locator {
    page.get_by_test_id("workflow-crumb-origin")
}

fn to_do(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
}

#[track_caller]
fn state(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const { workflowsPage, monitor } = window.__zustandStores;
          const { pageOpen, view } = workflowsPage.getState();
          return { pageOpen, viewKind: view.kind, monitorOpen: monitor.getState().monitorOpen };
        }",
    )
}

/// Waits until the page is as `wanted` says.
#[track_caller]
fn expect_state(page: &Page, wanted: &Value) {
    poll(|| state(page)).until(|seen| matches(seen, wanted));
}

/// The page still shows the workflow, once all that the last step began is drawn.
#[track_caller]
fn expect_still_on_workflow(page: &Page) {
    settle_frames(page, 2);
    assert_matches(
        &state(page),
        &json!({ "pageOpen": true, "viewKind": "workflow" }),
    );
}

/// Says which parts of the app are in windows of their own.
#[track_caller]
fn set_popped_out(page: &Page, parts: &[&str]) {
    page.evaluate_with(
        "(parts) => { window.__zustandStores.popOut.getState().setOpen(parts); }",
        parts,
    );
}

#[track_caller]
fn set_settings_open(page: &Page, is_open: bool) {
    page.evaluate_with(
        "(open) => { window.__zustandStores.config.getState().setSettingsOpen(open); }",
        is_open,
    );
    let settings = || page.evaluate("() => window.__zustandStores.config.getState().settingsOpen");
    poll(settings).to_be(is_open);
}

fn monitor_crumb() {
    let page = launch();
    let crumb = first_crumb(&page);
    set_popped_out(&page, &["monitor"]);
    page.evaluate("() => { window.__mockPopOut.reset(); }");
    open_from(&page, &json!({ "kind": "monitor" }));
    expect(&crumb).to_have_attribute("data-crumb-kind", "monitor");

    // Each step back brings the window of the monitor to the front, and the page stays.
    let times_raised = || {
        page.evaluate(
            "() => window.__mockPopOut.getCalls()
              .filter((call) => call.type === 'focus' && call.kind === 'monitor').length",
        )
    };
    crumb.click();
    poll(times_raised).to_be(1);
    tap_mouse_back(&page);
    poll(times_raised).to_be(2);
    let wanted = json!({ "pageOpen": true, "viewKind": "workflow", "monitorOpen": false });
    assert_eq!(state(&page), wanted);

    // Without that window the crumb leaves the page for the monitor in the app.
    set_popped_out(&page, &[]);
    crumb.click();
    let wanted = json!({ "pageOpen": false, "viewKind": "workflow", "monitorOpen": true });
    poll(|| state(&page)).to_be(wanted);
}

fn escape_over_confirm() {
    let page = launch();
    open_from_board(&page);
    page.get_by_test_id("workflow-name").click();
    page.get_by_test_id("workflow-delete").click();
    let confirm = page.get_by_test_id("workflow-delete-confirm");
    expect(&confirm).to_be_visible();

    page.press("Escape");
    expect(&confirm).to_be_hidden();
    expect_still_on_workflow(&page);

    // The next one goes to the list. Had the first one done that, this one would close the page.
    page.press("Escape");
    expect_state(&page, &json!({ "pageOpen": true, "viewKind": "list" }));
}

/// The last step shows that the same press does go back when nothing is in its way.
fn back_over_window() {
    let page = launch();
    open_from_board(&page);

    let window = page.locator(r#"#workflows-detail-layer-root [data-testid^="window-frame-"]"#);
    canvas_card(&page, "task-in-workflow").dblclick();
    expect(&window).to_have_count(1);
    tap_mouse_back(&page);
    expect_still_on_workflow(&page);
    expect(&window).to_have_count(1);
    page.evaluate(
        "() => {
          const { windows, closeWindow } = window.__zustandStores.workflowsWindows.getState();
          Object.keys(windows).forEach((id) => closeWindow(id));
        }",
    );
    expect(&window).to_have_count(0);

    set_settings_open(&page, true);
    tap_mouse_back(&page);
    expect_still_on_workflow(&page);
    set_settings_open(&page, false);

    tap_mouse_back(&page);
    expect_state(&page, &json!({ "pageOpen": false }));
    expect(&to_do(&page)).to_be_visible();
}

fn no_tip() {
    let page = launch();
    open_from_board(&page);
    // Step 0 is the widest form, in which each crumb has its word.
    expect(&page.get_by_test_id("workflow-breadcrumb")).to_have_attribute("data-crumb-step", "0");
    for crumb in ["workflow-crumb-origin", "workflows-back"] {
        page.mouse_move(1.0, 1.0);
        page.get_by_test_id(crumb).hover();
        // A tip comes after 400 ms. This looks for more than twice as long, and ends early when there is one.
        let end = page.evaluate("() => performance.now() + 900");
        page.wait_for_function(
            r#"(end) => performance.now() >= end || document.querySelector('[role="tooltip"]') !== null"#,
            end,
            10_000,
        );
        expect(&page.get_by_role(&Role::of("tooltip"))).to_have_count(0);
    }
}

fn back_to_board() {
    let page = launch();
    page.locator(r#"[data-board-lanes] [data-task-id="task-in-todo"]"#)
        .right_click();
    page.get_by_test_id("context-new-workflow").click();
    expect(&page.get_by_test_id("workflows-view")).to_be_visible();
    let crumb = first_crumb(&page);
    expect(&crumb).to_have_attribute("data-crumb-kind", "project");
    expect(&crumb).to_have_accessible_name("kangentic");

    // Had the page not kept where the user came from, this would go to the list.
    tap_mouse_back(&page);
    expect_state(&page, &json!({ "pageOpen": false }));
    expect(&to_do(&page)).to_be_visible();
}
