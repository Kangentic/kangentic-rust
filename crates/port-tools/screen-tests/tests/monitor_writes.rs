//! The Agent Monitor beside a board, for tests that write from it or from the menu of a task.
use serde::Serialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};

/// The project that is open. A second one is there, on which the board is not open.
pub const PROJECT_ID: &str = "proj-monitor-writes";
pub const OTHER_PROJECT_ID: &str = "proj-monitor-writes-other";

/// A task, and what it has beside its title.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: &'static str,
    pub display_id: u32,
    pub title: &'static str,
    /// The name of a column of the mock.
    pub lane: &'static str,
    pub worktree: bool,
    pub session: bool,
    /// `running`, which `None` means too, or `suspended`.
    pub session_status: Option<&'static str>,
    pub archived: bool,
    /// It belongs to the second project.
    pub other_project: bool,
}

/// Opens the board with these tasks. `more` runs after the seed, for what a test adds to it.
#[track_caller]
pub fn launch(tasks: &[Task], skip_delete_confirm: bool, more: &str) -> Page {
    let seed = json!({ "tasks": tasks, "skipDeleteConfirm": skip_delete_confirm });
    let seed = fill(
        include_str!("monitor_writes.js"),
        &[("SEED", &seed.to_string())],
    );
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[&seed, more]);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

pub fn session_id_of(task: &str) -> String {
    format!("session-{task}")
}

pub fn board_card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-board-lanes] [data-task-id="{task}"]"#))
}

#[track_caller]
pub fn open_monitor(page: &Page) {
    page.get_by_test_id("agent-monitor-button").click();
    page.get_by_test_id("monitor-page").wait_visible(10_000);
    page.get_by_test_id("monitor-grid").wait_visible(10_000);
}

pub fn card_in_lane(page: &Page, lane: &str, task: &str) -> Locator {
    page.locator(&format!(
        r#"[data-swimlane-name="{lane}"] [data-task-id="{task}"]"#
    ))
}

/// The menu of a row. It comes once the task of the row is read. The session is on a tab below the board too, so the row is looked for in
/// the page of the monitor.
#[track_caller]
pub fn open_row_menu(page: &Page, task: &str) -> Locator {
    let row = format!(r#"[data-session-id="{}"]"#, session_id_of(task));
    page.get_by_test_id("monitor-page")
        .locator(&row)
        .right_click();
    let menu = page.get_by_test_id("monitor-row-menu");
    menu.wait_visible(10_000);
    menu
}

/// What the mock keeps a list of calls for.
#[derive(Clone, Copy)]
pub enum Asked {
    Suspend,
    Resume,
    Reset,
    Reconcile,
    Demote,
}

/// The task and the project of each such call, in their order.
#[track_caller]
pub fn calls(page: &Page, asked: Asked) -> Vec<(String, Option<String>)> {
    let list = match asked {
        Asked::Suspend => "__mockSuspendCalls",
        Asked::Resume => "__mockResumeCalls",
        Asked::Reset => "__mockResetCalls",
        Asked::Reconcile => "__mockReconcileCalls",
        Asked::Demote => "__mockDemoteCalls",
    };
    page.read(
        "(list) => (window[list] ?? []).map((call) => [call.taskId, call.projectId ?? null])",
        json!(list),
    )
}

/// How often the mock was asked to delete the task.
#[track_caller]
pub fn delete_calls(page: &Page, task: &str) -> u32 {
    page.read(
        "(id) => window.__mockTaskDeleteCallCount?.[id] ?? 0",
        json!(task),
    )
}

/// The project of each move, in their order.
#[track_caller]
pub fn move_projects(page: &Page) -> Vec<Option<String>> {
    page.read("() => window.__mockMoveProjectIds ?? []", Value::Null)
}

/// The next pause is made and then fails, as when the agent does not stop after its task was changed.
#[track_caller]
pub fn fail_suspend_after_commit(page: &Page, reason: &str) {
    page.evaluate_with(
        "(message) => {
          const { sessions } = window.electronAPI;
          const suspend = sessions.suspend;
          sessions.suspend = async (...given) => {
            await suspend(...given);
            throw new Error(message);
          };
        }",
        json!(reason),
    );
}

/// The next pause waits for `release_suspend`. The mock notes the call only then.
#[track_caller]
pub fn hold_next_suspend(page: &Page) {
    page.evaluate(
        "() => {
          const { sessions } = window.electronAPI;
          const suspend = sessions.suspend;
          sessions.suspend = async (...given) => {
            sessions.suspend = suspend;
            window.__suspendHeld = true;
            await new Promise((resolve) => { window.__releaseSuspend = resolve; });
            return suspend(...given);
          };
        }",
    );
}

#[track_caller]
pub fn is_suspend_held(page: &Page) -> bool {
    page.read("() => window.__suspendHeld === true", Value::Null)
}

#[track_caller]
pub fn release_suspend(page: &Page) {
    page.evaluate("() => { window.__releaseSuspend?.(); }");
}

#[track_caller]
pub fn forget_call_counts(page: &Page) {
    page.evaluate("() => { window.__resetIpcCallCounts(); }");
}

/// How often the board was read since `forget_call_counts`. A reload reads it, and so does a switch to a project of which nothing is kept.
#[track_caller]
pub fn board_reads(page: &Page) -> u32 {
    page.read(
        "() => window.__getIpcCallCounts()['tasks.list'] ?? 0",
        Value::Null,
    )
}

#[track_caller]
pub fn switch_to_project(page: &Page, project: &str) {
    page.get_by_test_id(&format!("project-row-{project}"))
        .click();
}

/// Opens the other board and comes back, so that this one is kept when it is left again. The name says which one is open, because the mock
/// shows a task without a project on every board.
#[track_caller]
pub fn visit_other_board_and_back(page: &Page) {
    let name = page.get_by_test_id("titlebar-project-name");
    switch_to_project(page, OTHER_PROJECT_ID);
    expect(&name).to_have_text("Monitor Writes Other");
    switch_to_project(page, PROJECT_ID);
    expect(&name).to_have_text("Monitor Writes Test");
}
