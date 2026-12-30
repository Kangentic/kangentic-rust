//! The Workflow panel in the window of a task, over the board, over the Agent Monitor and in a window of its own.
use serde_json::json;

use super::{
    PAUSE_TO_MOVE, TITLE, WORKFLOW, add_orphan, board_card, idle_agent, inspector_title, launch,
    launch_with, say_changed, usual, view,
};
use crate::app::fill;
use crate::counted::present;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::workflow_seed::{PROJECT, WorkflowSeed};

fn task_window(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn panel(page: &Page) -> Locator {
    page.get_by_test_id("task-workflow-panel")
}

/// The row of the panel with the link to this task.
fn link_row(page: &Page, id: &str) -> Locator {
    panel(page).locator(&format!(
        r#"[data-testid="workflow-link-row"][data-task-key="{id}"]"#
    ))
}

/// Opens a task in To Do, which shows its form.
#[track_caller]
fn open_form(page: &Page, id: &str) {
    board_card(page, id).click();
    page.get_by_test_id("task-detail-edit-scroll")
        .wait_visible(15_000);
}

#[track_caller]
fn open_panel(page: &Page) -> Locator {
    task_window(page).get_by_test_id("workflow-toggle").click();
    panel(page)
}

/// From here on the core cannot read the workflow, for this reason. The step ends once a read has failed and the page has drawn that.
#[track_caller]
fn fail_next_read(page: &Page, reason: &str) {
    page.evaluate_with(
        "async ([projectId, workflowId, reason]) => {
          await new Promise((resolve) => {
            window.electronAPI.workflows.get = () => {
              setTimeout(resolve, 0);
              return Promise.reject(new Error(reason));
            };
            window.__mockFireWorkflowChanged({ projectId, workflowId });
          });
          await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        }",
        [PROJECT, WORKFLOW, reason],
    );
}

pub fn unreadable_then_deleted() {
    let page = launch();
    open_form(&page, "t415");
    let panel = open_panel(&page);
    let blocker = link_row(&page, "t413");
    let route = panel.get_by_test_id("workflow-route-row");
    expect(&blocker).to_be_visible();

    fail_next_read(&page, "database is locked");
    expect(&blocker).to_be_visible();
    expect(&route.first()).to_be_visible();
    expect(&panel.get_by_test_id("workflow-panel-unreadable")).to_have_count(0);

    fail_next_read(&page, "No workflow \"wf-usage\" in this project.");
    expect(&panel.get_by_test_id("workflow-panel-gone")).to_be_visible();
    expect(&route).to_have_count(0);
    expect(&blocker).to_have_count(0);
}

/// An agent of task 414, so that its window shows the terminal and the buttons beside it.
fn add_session(seed: &mut WorkflowSeed) {
    seed.sessions.push(json!({ "taskId": "t414" }));
}

pub fn from_the_monitor_and_back() {
    let page = launch_with(|seed| {
        add_session(seed);
        seed.after = fill(
            include_str!("../seeds/workflows_board_monitor.js"),
            &[("PROJECT", PROJECT), ("TITLE", TITLE)],
        );
    });
    page.get_by_test_id("agent-monitor-button").click();
    let monitor = page.get_by_test_id("monitor-page");
    monitor.wait_visible(10_000);
    monitor
        .locator(r#"[data-session-id="session-t414"] [data-testid="monitor-card-title"]"#)
        .click();
    let window = page.locator(r#"#monitor-detail-layer-root [data-testid^="window-frame-"]"#);
    expect(&window).to_have_count(1);
    window.get_by_test_id("workflow-toggle").click();
    window
        .get_by_test_id("task-workflow-panel")
        .get_by_test_id("workflow-open-task")
        .click();

    expect(&view(&page)).to_be_visible();
    expect(&monitor).to_have_count(0);
    let crumb = page.get_by_test_id("workflow-crumb-origin");
    expect(&crumb).to_have_attribute("data-crumb-kind", "monitor");
    expect(&crumb).to_have_accessible_name("Agent Monitor");

    crumb.click();
    expect(&monitor).to_be_visible();
    expect(&view(&page)).to_have_count(0);
    expect(&window).to_have_count(1);
}

pub fn edits_the_route() {
    let page = launch();
    board_card(&page, "t414").click();
    task_window(&page).wait_visible(15_000);
    let panel = open_panel(&page);
    let part = |id: &str| panel.get_by_test_id(id);
    expect(&part("task-workflow-panel-header")).to_have_css("font-weight", "600");
    expect(&part("workflow-panel-workflow")).to_contain_text("Usage budgets");
    expect(&part("workflow-state-chip")).to_have_attribute("data-state", "running");
    // The task has passed Planning, and #412 is done.
    expect(&part("workflow-route-switch-lane-1")).to_have_accessible_description(
        "#414 has reached Executing. Only the columns after it can change.",
    );
    expect(&link_row(&page, "t412").get_by_test_id("workflow-unlink")).to_be_disabled();

    // Code Review is still ahead.
    part("workflow-route-switch-lane-3").click();
    expect(&part("workflow-route-row").nth(2)).to_have_attribute("data-step-state", "skipped");

    part("workflow-open-task").click();
    expect(&view(&page)).to_be_visible();
    expect(&inspector_title(&page)).to_contain_text(TITLE);
}

pub fn order_in_the_header() {
    let page = launch_with(add_session);
    board_card(&page, "t414").click();
    let header = task_window(&page).get_by_test_id("task-detail-titlebar");
    header
        .locator(r#"[data-pill-id="workflow"]"#)
        .wait_visible(15_000);
    // A narrow header has Prompts in the menu of the window.
    header.get_by_test_id("task-detail-maximize").click();
    header
        .locator(r#"[data-pill-id="prompts"]"#)
        .wait_visible(15_000);
    let pills = header
        .locator("[data-pill-id]")
        .evaluate_all("(pills) => pills.map((pill) => pill.getAttribute('data-pill-id'))");
    let pills: Vec<String> = serde_json::from_value(pills).expect("each has an id");
    let first = pills.iter().position(|pill| pill == "conversation");
    let first = present(first, "button for the conversation");
    assert_eq!(pills[first..], ["conversation", "prompts", "workflow"]);
    // That line belongs to the form. This header has one of its own.
    expect(&header.get_by_test_id("edit-titlebar-divider")).to_have_count(0);
}

pub fn beside_the_form() {
    let page = launch();
    open_form(&page, "t415");
    // It stands between the button of the panel and those of the window.
    let divider = task_window(&page)
        .get_by_test_id("task-detail-titlebar")
        .get_by_test_id("edit-titlebar-divider");
    expect(&divider).to_be_visible();
    expect(&divider).to_have_class("w-px h-5 bg-surface-hover flex-shrink-0");
    let panel = open_panel(&page);
    // 413 is not done, so this link can still go.
    expect(&link_row(&page, "t413").get_by_test_id("workflow-unlink")).to_be_enabled();
    expect(&panel.get_by_test_id("workflow-add-blocker")).to_be_enabled();
    page.get_by_test_id("task-workflow-panel-close").click();
    expect(&panel).to_have_count(0);
}

pub fn deleted_before() {
    let page = launch_with(add_orphan);
    open_form(&page, "t421");
    let panel = open_panel(&page);
    expect(&panel.get_by_test_id("workflow-panel-gone"))
        .to_have_text("The workflow this task was in no longer exists.");
    expect(&panel.get_by_test_id("workflow-panel-loading")).to_have_count(0);
}

pub fn unreadable_at_first() {
    let page = launch();
    // Each read fails, because the panel may ask more than once as it opens.
    page.evaluate(
        "() => {
          const { workflows } = window.electronAPI;
          window.__realWorkflowGet = workflows.get;
          workflows.get = () => Promise.reject(new Error('database is locked'));
        }",
    );
    open_form(&page, "t415");
    let panel = open_panel(&page);
    let unreadable = panel.get_by_test_id("workflow-panel-unreadable");
    expect(&unreadable).to_have_text("The workflow this task is in could not be loaded.");
    expect(&panel.get_by_test_id("workflow-panel-loading")).to_have_count(0);
    expect(&panel.get_by_test_id("workflow-panel-gone")).to_have_count(0);

    // It can be read again, and the next change has the panel try.
    page.evaluate("() => { window.electronAPI.workflows.get = window.__realWorkflowGet; }");
    say_changed(&page);
    expect(&link_row(&page, "t413")).to_be_visible();
    expect(&unreadable).to_have_count(0);
}

/// Task 414 in a window of its own. The board is not in it, so it hears the news of the core by itself.
#[track_caller]
fn launch_window(paused: &[&str]) -> Page {
    let params = json!({
        "taskId": "t414", "projectId": PROJECT, "taskDisplayId": 414, "taskTitle": "Budget task",
    });
    let seed = WorkflowSeed {
        sessions: paused.iter().map(|id| idle_agent(id)).collect(),
        pop_out: json!({ "kind": "task-detail", "params": params }),
        after: include_str!("../seeds/workflows_board_list_reads.js").to_owned(),
        size: Some((1200, 820)),
        ..usual()
    };
    let page = seed.launch();
    task_window(&page).wait_visible(15_000);
    page
}

pub fn own_window_follows() {
    let page = launch_window(&[]);
    page.get_by_test_id("workflow-toggle").click();
    let current =
        panel(&page).locator(r#"[data-testid="workflow-route-row"][data-step-state="current"]"#);
    expect(&current).to_have_count(1);
    expect(&current).to_contain_text("Executing");

    // The core moves the task for its agent and says so. Nothing was done in this window.
    page.evaluate_with(
        "(project) => window.electronAPI.tasks.move({ taskId: 't414', targetSwimlaneId: 'lane-3', targetPosition: 0 }, project)",
        PROJECT,
    );
    say_changed(&page);
    expect(&current).to_contain_text("Code Review");
    expect(&current).to_have_count(1);
}

pub fn own_window_refusal() {
    let page = launch_window(&[]);
    // What a page gets when the core refuses has these words around the reason.
    page.evaluate_with(
        "(reason) => {
          const message = `Error invoking remote method 'task:move': RefusalError: ${reason}`;
          window.electronAPI.tasks.move = () => Promise.reject(new Error(message));
        }",
        PAUSE_TO_MOVE,
    );
    page.press("Alt+Shift+ArrowRight");
    let toasts = page.get_by_test_id("toast");
    expect(&toasts).to_contain_text("Couldn't move task");
    expect(&toasts).to_contain_text(PAUSE_TO_MOVE);
    expect(&toasts).to_have_count(1);
    expect(&task_window(&page)).to_be_visible();
}

/// Both tasks that have started are paused. So the list has the workflow as paused, while the workflow itself still says that it runs.
pub fn own_window_reads_late() {
    let page = launch_window(&["t413", "t414"]);
    let reads = || -> u32 { page.read("() => window.__workflowListReads", ()) };
    let toggle = page.get_by_test_id("workflow-toggle");
    // All that the window reads as it opens is asked for before it draws the task.
    expect(&toggle).to_be_visible();
    assert_eq!(reads(), 0);

    toggle.click();
    expect(&panel(&page).get_by_test_id("workflow-state-chip"))
        .to_have_attribute("data-state", "paused");
    let reads = reads();
    assert!(reads > 0, "{reads}");
}
