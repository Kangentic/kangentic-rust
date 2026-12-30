//! The Agent Monitor beside a board, for tests that write from it or from the menu of a task.
use serde::Serialize;
use serde_json::json;

use crate::app::{WINDOW, fill, open_app};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};

/// The project that is open. A second one is there, on which the board is not open.
pub const PROJECT_ID: &str = "proj-monitor-writes";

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
