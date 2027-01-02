//! The mark of running Command Terminals on each project of the sidebar, and the notice of one.
//!
//! Such a terminal runs on when its panel is hidden and when another project is open, and only this mark says so. It stands beside the
//! counts of the agents and is no part of them. A click on it, or on a notice, opens the panel only when its project did open.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded, settle_frames};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Sidebar Command Terminal indicator > no indicator for a project with no Command Terminals",
        no_terminals,
    ),
    (
        "Sidebar Command Terminal indicator > a terminal renders the glyph with its count, at one and at two",
        glyph_and_count,
    ),
    (
        "Sidebar Command Terminal indicator > working wins over needs-you across a project's terminals",
        working_wins,
    ),
    (
        "Sidebar Command Terminal indicator > a live terminal with no activity yet still shows, at rest",
        at_rest,
    ),
    (
        "Sidebar Command Terminal indicator > a background project's terminals are visible without switching to it",
        in_the_background,
    ),
    (
        "Sidebar Command Terminal indicator > terminal indicator and agent counts read side by side",
        beside_the_agents,
    ),
    (
        "Sidebar Command Terminal indicator > the row-size agent activity mark renders at 16px, not the group branch's 12px",
        size_in_a_row,
    ),
    (
        "Sidebar Command Terminal indicator > clicking a background project's indicator switches project and opens the layer",
        click_in_the_background,
    ),
    (
        "Sidebar Command Terminal indicator > clicking the ACTIVE project's indicator opens the layer without a project switch",
        click_on_the_open_one,
    ),
    (
        "Sidebar Command Terminal indicator > a moved/renamed background project does not open the layer (openProject resolves without switching)",
        click_on_a_moved_one,
    ),
    (
        "Sidebar Command Terminal indicator > clicking the count of a folded group opens that project and the layer",
        click_on_a_folded_group,
    ),
    (
        "Sidebar Command Terminal indicator > labelFor pins the plural noun and \"working\" wording for two thinking terminals",
        plural_label,
    ),
    (
        "Notification click reopen (App.tsx sibling of the sidebar indicator) > a moved/renamed project's Command Terminal notification does not open the layer",
        notice_of_a_moved_one,
    ),
    (
        "Notification click reopen (App.tsx sibling of the sidebar indicator) > a notification click for a task on a different project defers the open instead of setting detail directly",
        notice_of_a_task,
    ),
    (
        "Notification click reopen (App.tsx sibling of the sidebar indicator) > a notification click with no task switches the project without opening any detail",
        notice_without_a_task,
    ),
]);

const ALPHA: &str = "ct-proj-a";
const BETA: &str = "ct-proj-b";
/// How the core says that the folder of a project is gone. The path comes after it.
const PROJECT_PATH_MISSING_PREFIX: &str = "PROJECT_PATH_MISSING:";
/// What stands for the task in the notice of a Command Terminal.
const COMMAND_TERMINAL_NOTIFICATION_TASK_ID: &str = "__command_terminal__";

/// Opens Project Alpha, with Project Beta beside it. Each of `terminals` is the id of its project and what it does, or `null`.
#[track_caller]
fn open(terminals: &Value) -> Page {
    open_with(terminals, false)
}

/// The same, where an agent of Project Alpha can wait too.
#[track_caller]
fn open_with(terminals: &Value, has_agent: bool) -> Page {
    let seed = fill(
        include_str!("seeds/sidebar_command_terminals.js"),
        &[
            ("TERMINALS", &terminals.to_string()),
            ("HAS_AGENT", &has_agent.to_string()),
        ],
    );
    let page = launch_seeded(&seed);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

fn indicator(page: &Page, project: &str) -> Locator {
    page.get_by_test_id(&format!("project-terminals-{project}"))
}

fn icon(page: &Page, project: &str) -> Locator {
    page.get_by_test_id(&format!("project-terminal-icon-{project}"))
}

/// It is there only while the panel is open with a terminal in it.
fn add_terminal(page: &Page) -> Locator {
    page.get_by_test_id("command-terminal-new")
}

#[track_caller]
fn open_project(page: &Page) -> Value {
    page.evaluate("async () => (await window.electronAPI.projects.getCurrent())?.id ?? null")
}

/// The projects that the page has asked the core to open.
#[track_caller]
fn asked_to_open(page: &Page) -> Value {
    page.evaluate("() => window.electronAPI.projects.__openCalls")
}

#[track_caller]
fn forget_asked(page: &Page) {
    page.evaluate("() => { window.electronAPI.projects.__openCalls.length = 0; }");
}

/// From now on the folder of each project is gone.
#[track_caller]
fn lose_the_folders(page: &Page) {
    forget_asked(page);
    page.evaluate_with(
        "(prefix) => {
          const { projects } = window.electronAPI;
          projects.open = async (id) => {
            projects.__openCalls.push(id);
            throw new Error(prefix + '/mock/project-beta');
          };
        }",
        PROJECT_PATH_MISSING_PREFIX,
    );
}

/// Project Beta was asked for once and did not open, and no panel came over Project Alpha.
#[track_caller]
fn expect_no_panel(page: &Page) {
    // The answer to the lost folder. A panel would come right after it.
    page.get_by_test_id("project-path-missing-dialog")
        .wait_visible(5_000);
    assert_eq!(asked_to_open(page), json!([BETA]));
    assert_eq!(open_project(page), ALPHA);
    settle_frames(page, 2);
    expect(&add_terminal(page)).to_have_count(0);
}

#[track_caller]
fn click_notice(page: &Page, task: &str) {
    page.evaluate_with(
        "([project, task]) => { window.__mockFireNotificationClicked(project, task); }",
        (BETA, task),
    );
}

fn no_terminals() {
    let page = open(&json!([]));
    expect(&indicator(&page, ALPHA)).to_have_count(0);
    expect(&indicator(&page, BETA)).to_have_count(0);
}

fn glyph_and_count() {
    let page = open(&json!([[ALPHA, "idle"], [BETA, "idle"], [BETA, "idle"]]));
    let alpha = indicator(&page, ALPHA);
    let icon = icon(&page, ALPHA);
    expect(&alpha).to_be_visible();
    expect(&alpha).to_have_attribute("data-count", "1");
    // The number is there for one too, as with the agents beside it.
    expect(&alpha).to_have_text("1");
    expect(&icon).to_be_visible();
    // It has the color of what waits for the person.
    expect(&alpha).to_have_attribute("data-activity", "idle");
    expect(&alpha.locator("svg.text-attention")).to_have_count(1);
    // Elsewhere the icon is 20 pixels.
    expect(&icon).to_have_attribute("width", "16");
    expect(&icon).to_have_attribute("height", "16");
    let label = || pattern(r"1 Command Terminal running \(needs you\)", "");
    expect(&alpha).to_have_attribute("aria-label", label());
    expect(&alpha).to_have_accessible_description(label());

    let beta = indicator(&page, BETA);
    expect(&beta).to_have_attribute("data-count", "2");
    expect(&beta).to_have_text("2");
}

fn working_wins() {
    let page = open(&json!([[ALPHA, "idle"], [ALPHA, "thinking"]]));
    let alpha = indicator(&page, ALPHA);
    expect(&alpha).to_have_attribute("data-activity", "thinking");
    expect(&alpha.locator("svg.text-active")).to_have_count(1);
}

fn at_rest() {
    let page = open(&json!([[ALPHA, null]]));
    let alpha = indicator(&page, ALPHA);
    expect(&alpha).to_be_visible();
    expect(&alpha).to_have_attribute("data-activity", "rest");
    expect(&alpha).to_have_attribute(
        "aria-label",
        pattern(r"1 Command Terminal running \(resting\)", ""),
    );
    // Idle is the app's word for what waits for the person.
    let label = alpha.get_attribute("aria-label").expect("it has a label");
    assert!(!label.contains("idle"), "{label}");
}

fn in_the_background() {
    let page = open(&json!([[BETA, "thinking"], [BETA, "idle"]]));
    let beta = indicator(&page, BETA);
    expect(&beta).to_be_visible();
    expect(&beta).to_have_attribute("data-count", "2");
    expect(&beta).to_have_attribute("data-activity", "thinking");
    expect(&indicator(&page, ALPHA)).to_have_count(0);
}

fn beside_the_agents() {
    let page = open_with(&json!([[ALPHA, "thinking"]]), true);
    let row = page.locator(r#"[role="button"]:has-text("Project Alpha")"#);
    // The terminal that works is no agent that works.
    let waiting = row.locator("span.text-attention");
    expect(&waiting).to_be_visible();
    expect(&waiting).to_contain_text("1");
    expect(&row.locator("span.text-active")).to_have_count(0);
    expect(&row.get_by_test_id(&format!("project-terminals-{ALPHA}")))
        .to_have_attribute("data-activity", "thinking");

    // Two parts draw them, each with a size of its own, and the row looks ragged when they differ.
    let mark = row.locator(r#"[data-mark="agent-idle"]"#);
    expect(&mark).to_be_visible();
    let size = present(
        mark.get_attribute("width").filter(|text| !text.is_empty()),
        "width of the agent's mark",
    );
    let icon = row.get_by_test_id(&format!("project-terminal-icon-{ALPHA}"));
    assert_eq!(icon.get_attribute("width"), Some(size));
}

fn size_in_a_row() {
    let page = open_with(&json!([]), true);
    let mark = page
        .get_by_test_id(&format!("project-row-{ALPHA}"))
        .get_by_test_id("sidebar-activity-counts")
        .locator(r#"[data-mark="agent-idle"]"#);
    expect(&mark).to_be_visible();
    poll(|| mark.evaluate("(node) => getComputedStyle(node).width")).to_be("16px");
}

fn click_in_the_background() {
    let page = open(&json!([[BETA, "idle"]]));
    forget_asked(&page);
    indicator(&page, BETA).click();
    poll(|| open_project(&page)).to_be(BETA);
    // The row under the mark opens its project too, and must not hear of this click.
    assert_eq!(asked_to_open(&page), json!([BETA]));
    expect(&add_terminal(&page)).to_be_visible();
}

fn click_on_the_open_one() {
    let page = open(&json!([[ALPHA, "idle"]]));
    indicator(&page, ALPHA).click();
    expect(&add_terminal(&page)).to_be_visible();
    assert_eq!(open_project(&page), ALPHA);
    expect(&page.get_by_test_id("project-context-menu")).to_have_count(0);
    expect(&indicator(&page, ALPHA)).to_be_visible();
}

fn click_on_a_moved_one() {
    let page = open(&json!([[BETA, "idle"]]));
    lose_the_folders(&page);
    indicator(&page, BETA).click();
    expect_no_panel(&page);
}

/// A folded group shows no row of the project, so the count on the group is the way to its terminal.
fn click_on_a_folded_group() {
    let page = open(&json!([[BETA, "idle"]]));
    let group = page.evaluate_with(
        "async (project) => {
          const store = window.__zustandStores.project;
          const { id } = await store.getState().createGroup({ name: 'Servers' });
          await store.getState().setProjectGroup(project, id);
          await store.getState().toggleGroupCollapsed(id);
          return id;
        }",
        BETA,
    );
    let group = present(group.as_str(), "id of the group");
    let row = page.get_by_test_id(&format!("project-group-{group}"));
    let count = row.get_by_test_id(&format!("project-terminals-{BETA}"));
    let project_row = page.get_by_test_id(&format!("project-row-{BETA}"));
    expect(&project_row).to_have_count(0);

    forget_asked(&page);
    count.click();
    poll(|| open_project(&page)).to_be(BETA);
    assert_eq!(asked_to_open(&page), json!([BETA]));
    expect(&add_terminal(&page)).to_be_visible();
    // The row under the count opens its group, and must not hear of this click.
    expect(&project_row).to_have_count(0);
}

fn plural_label() {
    let page = open(&json!([[ALPHA, "thinking"], [ALPHA, "thinking"]]));
    expect(&indicator(&page, ALPHA)).to_have_attribute(
        "aria-label",
        pattern(r"2 Command Terminals running \(working\)", ""),
    );
}

fn notice_of_a_moved_one() {
    let page = open(&json!([[BETA, "idle"]]));
    lose_the_folders(&page);
    click_notice(&page, COMMAND_TERMINAL_NOTIFICATION_TASK_ID);
    expect_no_panel(&page);
}

/// The task that waits for its project to open, and the one whose window is open.
const TASKS: &str =
    "const { _pendingOpenTaskId, detailTaskId } = window.__zustandStores.session.getState();
  return { pending: _pendingOpenTaskId, detail: detailTaskId };";

fn notice_of_a_task() {
    let page = open(&json!([]));
    // Read in the same step as the click, because the project opens in the next one. Until then the task has to wait.
    let right_after = page.evaluate_with(
        &format!("([project, task]) => {{ window.__mockFireNotificationClicked(project, task); {TASKS} }}"),
        (BETA, "ct-cross-project-task"),
    );
    assert_eq!(right_after["pending"], "ct-cross-project-task");
    assert_eq!(right_after["detail"], Value::Null);

    poll(|| open_project(&page)).to_be(BETA);
    assert_eq!(asked_to_open(&page), json!([BETA]));
    let detail = || page.evaluate(&format!("() => {{ {TASKS} }}"))["detail"].clone();
    poll(detail).to_be("ct-cross-project-task");
}

fn notice_without_a_task() {
    let page = open(&json!([]));
    // An empty text and not `null`, so that it would show if the page kept it.
    click_notice(&page, "");
    poll(|| open_project(&page)).to_be(BETA);
    assert_eq!(asked_to_open(&page), json!([BETA]));
    let tasks = page.evaluate(&format!("() => {{ {TASKS} }}"));
    assert_eq!(tasks["pending"], Value::Null);
    assert_eq!(tasks["detail"], Value::Null);
}
