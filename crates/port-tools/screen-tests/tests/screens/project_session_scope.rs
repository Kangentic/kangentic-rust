//! Which sessions belong to which project. The terminal panel, the status bar and the costs show those of the open project alone, while
//! each row of the sidebar counts its own. A switch hides the sessions of the project that is left, and must not end or forget them.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Project Session Scope > status bar counts and dashboard live cost scope to the current project",
        counts_and_cost,
    ),
    (
        "Project Session Scope > status bar uses the singular forms for one agent and one task",
        singular_forms,
    ),
    (
        "Project Session Scope > sidebar shows amber mail icon for projects with idle sessions",
        idle_rows,
    ),
    (
        "Project Session Scope > sidebar shows green spinning loader for project with thinking sessions",
        thinking_row,
    ),
    (
        "Project Session Scope > sidebar shows no activity indicator for project with no running sessions",
        row_without_sessions,
    ),
    (
        "Project Session Scope > mixed thinking+idle sessions show both indicators with counts",
        mixed_row,
    ),
    (
        "Project Session Scope > count digits render next to icon for each activity type",
        digits,
    ),
    (
        "Project Session Scope > permission-blocked sessions count as idle, not active, in the sidebar",
        permission_is_idle,
    ),
    (
        "Project Session Scope > transient sessions are excluded from sidebar activity counts",
        transient_is_left_out,
    ),
    (
        "Project Session Scope > non-running sessions are excluded from sidebar activity counts",
        suspended_is_left_out,
    ),
    (
        "Project Session Scope > sessions persist across project switch and reappear when switching back",
        persists,
    ),
]);

/// Opens Project Alpha. It and Project Beta have one task each, with an agent that waits. The seed says what `more` can hold.
#[track_caller]
fn open(more: &Value) -> Page {
    let seed = fill(
        include_str!("seeds/project_session_scope.js"),
        &[("MORE", &more.to_string())],
    );
    let page = launch_seeded(&seed);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

fn row(page: &Page, project: &str) -> Locator {
    page.locator(&format!(r#"[role="button"]:has-text("{project}")"#))
}

/// The tab of a task in the terminal panel.
fn tab(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"button:has-text("{task}")"#))
}

fn idle_icon(row: &Locator) -> Locator {
    row.locator("svg.text-attention")
}

fn working_icon(row: &Locator) -> Locator {
    row.locator("svg.text-active")
}

fn idle_count(row: &Locator) -> Locator {
    row.locator("span.text-attention")
}

fn working_count(row: &Locator) -> Locator {
    row.locator("span.text-active")
}

#[track_caller]
fn expect_shown_count(count: &Locator, digit: &str) {
    expect(count).to_be_visible();
    expect(count).to_contain_text(digit);
}

fn counts_and_cost() {
    let page = open(&json!({ "hasUsage": true }));
    let agents = page.get_by_test_id("session-count");
    let costs = page.get_by_test_id("kpi-cost-value");
    let stats = page.get_by_test_id("stats-page");
    expect(&agents).to_have_text("1 agent");
    // The mock has one board for both projects, so the tasks of both are on it.
    expect(&page.get_by_test_id("task-count")).to_have_text("2 tasks");
    page.get_by_test_id("usage-stats-button").click();
    stats.wait_visible(10_000);
    expect(&costs).timeout(10_000).to_contain_text("$0.05");

    // The page covers the sidebar.
    page.get_by_test_id("app-rail-projects").click();
    stats.wait_hidden(5_000);
    row(&page, "Project Beta").click();
    expect(&agents).timeout(3_000).to_have_text("1 agent");
    page.get_by_test_id("usage-stats-button").click();
    stats.wait_visible(10_000);
    expect(&costs).timeout(10_000).to_contain_text("$0.20");
}

fn singular_forms() {
    let page = open(&json!({ "hasNoBetaTask": true }));
    expect(&page.get_by_test_id("session-count")).to_have_text("1 agent");
    expect(&page.get_by_test_id("task-count")).to_have_text("1 task");
}

fn idle_rows() {
    let page = open(&json!({}));
    let (alpha, beta) = (row(&page, "Project Alpha"), row(&page, "Project Beta"));
    expect(&idle_icon(&alpha).first()).to_be_visible();
    expect(&alpha.get_by_test_id("sidebar-activity-counts"))
        .to_have_attribute("aria-label", pattern("^1 idle(, 1 thinking)?$", ""));
    expect(&idle_icon(&beta).first()).to_be_visible();
    expect(&working_icon(&alpha)).to_have_count(0);
    expect(&working_icon(&beta)).to_have_count(0);
}

fn thinking_row() {
    let page = open(&json!({ "alphaDoes": "thinking" }));
    let (alpha, beta) = (row(&page, "Project Alpha"), row(&page, "Project Beta"));
    expect(&working_icon(&alpha).first()).to_be_visible();
    expect(&idle_icon(&alpha)).to_have_count(0);
    expect(&idle_icon(&beta).first()).to_be_visible();
    expect(&working_icon(&beta)).to_have_count(0);
}

fn row_without_sessions() {
    let page = open(&json!({ "hasGamma": true }));
    let gamma = row(&page, "Project Gamma");
    expect(&gamma).to_be_visible();
    expect(&idle_icon(&gamma)).to_have_count(0);
    expect(&working_icon(&gamma)).to_have_count(0);
}

fn mixed_row() {
    let page = open(&json!({ "sessions": [{ "does": "thinking", "task": "Alpha Task 2" }] }));
    let alpha = row(&page, "Project Alpha");
    expect(&working_icon(&alpha).first()).to_be_visible();
    expect(&idle_icon(&alpha).first()).to_be_visible();
    let counts = alpha.get_by_test_id("sidebar-activity-counts");
    expect(&counts).to_be_visible();
    expect(&counts).to_have_attribute("aria-label", "1 idle, 1 thinking");
}

fn digits() {
    let page = open(&json!({ "sessions": [
        { "does": "idle" }, { "does": "thinking" }, { "does": "thinking" }, { "does": "thinking" },
    ] }));
    let alpha = row(&page, "Project Alpha");
    // The icon and its number are a pair.
    expect(&idle_icon(&alpha).first().locator("..")).to_be_visible();
    expect_shown_count(&idle_count(&alpha), "2");
    expect_shown_count(&working_count(&alpha), "3");
    expect_shown_count(&idle_count(&row(&page, "Project Beta")), "1");
}

/// Project Alpha has this one session more. No agent of it works, and so many wait.
#[track_caller]
fn expect_waiting_with(session: &Value, waiting: &str) {
    let page = open(&json!({ "sessions": [session] }));
    let alpha = row(&page, "Project Alpha");
    expect_shown_count(&idle_count(&alpha), waiting);
    expect(&working_count(&alpha)).to_have_count(0);
}

fn permission_is_idle() {
    // An agent that asks for a permission waits for the person too.
    expect_waiting_with(&json!({ "does": "permission" }), "2");
}

fn transient_is_left_out() {
    // A Command Terminal has a count of its own.
    expect_waiting_with(&json!({ "does": "idle", "transient": true }), "1");
}

fn suspended_is_left_out() {
    expect_waiting_with(&json!({ "does": "idle", "status": "suspended" }), "1");
}

fn persists() {
    let page = open(&json!({}));
    let (alpha, beta) = (tab(&page, "alpha-task"), tab(&page, "beta-task"));
    expect(&alpha).to_be_visible();
    expect(&beta).not().to_be_visible();

    row(&page, "Project Beta").click();
    expect(&beta).timeout(3_000).to_be_visible();
    expect(&alpha).not().to_be_visible();

    row(&page, "Project Alpha").click();
    expect(&alpha).timeout(3_000).to_be_visible();
    expect(&beta).not().to_be_visible();
}
