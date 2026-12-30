//! Each part of the app that counts how often it is used tells the core its name as it opens. The core drops a name it does not know,
//! so a wrong one shows nowhere else.
use serde_json::json;

use crate::app::{create_project, launch_page};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Feature usage telemetry > opening Settings records the settings feature usage",
        settings,
    ),
    (
        "Feature usage telemetry > opening Quick Find records the quick_find feature usage",
        quick_find,
    ),
    (
        "Feature usage telemetry > opening the usage dashboard records the usage_dashboard feature usage",
        usage_dashboard,
    ),
    (
        "Feature usage telemetry > opening the Agent Monitor records the agent_monitor feature usage",
        agent_monitor,
    ),
    (
        "Feature usage telemetry > switching to the Backlog view records the backlog feature usage",
        backlog,
    ),
    (
        "Feature usage telemetry > opening the Changes panel records the changes_panel feature usage",
        changes_panel,
    ),
    (
        "Feature usage telemetry > opening the conversation viewer records the conversation_viewer feature usage",
        conversation_viewer,
    ),
]);

#[track_caller]
fn with_a_project() -> Page {
    let page = launch_page();
    create_project(&page, "Counted");
    page
}

/// Waits until this part of the app is open, and the core has heard its name.
#[track_caller]
fn expect_counted(page: &Page, opened: &str, name: &str) {
    page.wait_for_selector(opened, 15_000);
    let counted =
        || -> Vec<String> { page.read("() => window.__mockTrackFeatureUsedCalls ?? []", ()) };
    poll(counted).until(|names| names.iter().any(|one| one == name));
}

fn settings() {
    let page = with_a_project();
    page.get_by_test_id("settings-button").click();
    expect_counted(&page, r#"h2:has-text("Settings")"#, "settings");
}

fn quick_find() {
    let page = with_a_project();
    page.press("Control+Shift+F");
    expect_counted(&page, r#"[data-testid="search-palette"]"#, "quick_find");
}

fn usage_dashboard() {
    let page = with_a_project();
    page.get_by_test_id("usage-stats-button").click();
    expect_counted(&page, r#"[data-testid="stats-page"]"#, "usage_dashboard");
}

fn agent_monitor() {
    let page = with_a_project();
    page.get_by_test_id("agent-monitor-button").click();
    expect_counted(&page, r#"[data-testid="monitor-page"]"#, "agent_monitor");
}

fn backlog() {
    let page = with_a_project();
    page.get_by_test_id("view-toggle-backlog").click();
    expect_counted(&page, r#"[data-testid="backlog-view"]"#, "backlog");
}

fn changes_panel() {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "worktree_path": "/mock/worktrees/sample",
            "branch_name": "feature/sample",
            "base_branch": "main",
        }),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .get_by_text("The one task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(15_000);
    page.get_by_test_id("changes-toggle").click();
    expect_counted(&page, r#"[data-testid="changes-expand"]"#, "changes_panel");
}

fn conversation_viewer() {
    // No agent runs, but one did.
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({ "agent": null }),
        without_session: true,
        after: "window.__mockPreConfigure(() => {
          const now = new Date().toISOString();
          const session = {
            sessionId: 'session-before', agentName: 'Claude Code', startedAt: now, exitedAt: now, isolatedSwimlaneId: null,
            status: 'exited',
          };
          return { transcriptSessionsByTask: { 'task-one': [session] } };
        });"
        .to_owned(),
        ..OneAgent::default()
    }
    .launch();
    // A click on the card of such a task opens its form.
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.getState().setDetailTaskId(task); }",
        TASK,
    );
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(15_000);
    let pill = page.get_by_test_id("conversation-pill");
    expect(&pill).to_be_enabled();
    pill.click();
    expect_counted(
        &page,
        r#"[data-testid="conversation-window"]"#,
        "conversation_viewer",
    );
}
