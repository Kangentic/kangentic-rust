//! The windows of tasks over an open workflow. Without these tests a click on a card throws the user onto the board of another project,
//! the windows of one workflow stay over the next one, or a task is open twice with two terminals.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::workflow_seed::{PROJECT, WorkflowSeed, canvas_card};
use crate::workflows_page::open_workflow_on_page;

pub const FILE: File = File::free(&[
    (
        "a canvas card opens over the canvas on any board, and Back closes its windows",
        opens_over_canvas,
    ),
    (
        "a task open on the board moves to the page, and Open on board moves it back",
        moves_between_hosts,
    ),
]);

const TITLE: &str = "Relay reconnect";

/// A running workflow of two tasks in To Do: `run-home` is on the board that is open, `run-phone` on that of another project.
#[track_caller]
fn launch() -> Page {
    let seed = WorkflowSeed {
        other_projects: vec![json!({ "id": "project-mobile", "name": "kangentic-mobile" })],
        tasks: vec![
            json!({
                "id": "run-home", "display_id": 40, "title": "Reconnect the relay",
                "workflow_id": "wf-relay",
            }),
            json!({
                "id": "run-phone", "display_id": 41, "title": "Reconnect the phone",
                "workflow_id": "wf-relay", "projectId": "project-mobile",
            }),
        ],
        workflows: vec![json!({
            "id": "wf-relay", "title": TITLE, "state": "running", "projectId": PROJECT,
            "agent_name": null,
        })],
        size: Some((1700, 1000)),
        ..WorkflowSeed::default()
    };
    seed.launch()
}

/// The tasks that have a window on the page.
#[track_caller]
fn on_page(page: &Page) -> Vec<String> {
    page.read(
        "() => Object.values(window.__zustandStores.workflowsWindows.getState().windows)
          .map((entry) => entry.anchor.split(':').pop() ?? '')",
        (),
    )
}

/// The tasks that have a window on the board.
#[track_caller]
fn on_board(page: &Page) -> Vec<String> {
    page.read(
        "() => Object.values(window.__zustandStores.window.getState().windows)
          .filter((entry) => entry.kind === 'task-detail').map((entry) => entry.anchor)",
        (),
    )
}

#[track_caller]
fn expect_on_page(page: &Page, tasks: &[&str]) {
    poll(|| on_page(page)).until(|seen| seen == tasks);
}

#[track_caller]
fn expect_on_board(page: &Page, tasks: &[&str]) {
    poll(|| on_board(page)).until(|seen| seen == tasks);
}

/// The core keeps which place shows each task, by the project and the task.
#[track_caller]
fn expect_hosts(page: &Page, wanted: Value) {
    let hosts = || {
        page.evaluate(
            "() => Object.fromEntries(Object.entries(window.electronAPI.taskDetailOwnership.__owners)
              .map(([key, value]) => [key, value.host]))",
        )
    };
    poll(hosts).to_be(wanted);
}

fn opens_over_canvas() {
    let page = launch();
    open_workflow_on_page(&page, Some(TITLE));

    // The task of another board opens here, and the project stays.
    canvas_card(&page, "run-phone").dblclick();
    expect_on_page(&page, &["run-phone"]);
    let layer = page.locator("#workflows-detail-layer-root");
    expect(&layer.locator(r#"[data-testid^="window-frame-"]"#)).to_have_count(1);
    let project =
        page.evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null");
    assert_eq!(project, PROJECT);
    assert_eq!(on_board(&page), Vec::<String>::new());
    expect_hosts(&page, json!({ "project-mobile:run-phone": "workflows" }));

    // The windows go with the workflow, and do not come back with it.
    page.get_by_test_id("workflows-back").click();
    expect_on_page(&page, &[]);
    expect_hosts(&page, json!({}));
    open_workflow_on_page(&page, Some(TITLE));
    expect(&canvas_card(&page, "run-phone")).to_be_visible();
    assert_eq!(on_page(&page), Vec::<String>::new());
}

fn moves_between_hosts() {
    let page = launch();
    page.locator(r#"[data-task-id="run-home"]"#).click();
    expect_on_board(&page, &["run-home"]);
    open_workflow_on_page(&page, Some(TITLE));
    let card = canvas_card(&page, "run-home");
    card.dblclick();
    expect_on_page(&page, &["run-home"]);
    expect_on_board(&page, &[]);
    expect_hosts(&page, json!({ "project-one:run-home": "workflows" }));

    // The window covers the card, so the user pushes the canvas aside first, from the free ground below the window.
    let pane = page
        .locator(".workflow-canvas .react-flow__pane")
        .bounding_box();
    let left = || card.bounding_box().x;
    let left_before = left();
    page.mouse_move(pane.x + 900.0, pane.bottom() - 40.0);
    page.mouse_down();
    page.mouse_move_in(pane.x + 500.0, pane.bottom() - 40.0, 10);
    page.mouse_up();
    poll(left).until(|left| *left < left_before - 300.0);
    card.right_click();
    page.get_by_test_id("workflow-card-menu-open-on-board")
        .click();
    expect(&page.get_by_test_id("workflows-page")).to_have_count(0);
    expect_on_board(&page, &["run-home"]);
    expect_on_page(&page, &[]);
    expect_hosts(&page, json!({ "project-one:run-home": "board" }));
}
