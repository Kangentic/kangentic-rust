//! Which windows of a saved layout the monitor may take back.
//!
//! The layout carries an open task from the monitor in the app to its own window and back. It says what was open then:
//! a task the person has opened on the board since stays there, and one whose agent is gone does not come back.

use std::collections::HashSet;

use kangentic_shared_types::{SerializedWorkspace, SerializedWorkspaceWindowKind};
use kangentic_ui_window_manager::store::monitor_anchor::parse_monitor_anchor;

/// What a restore looks at.
#[derive(Debug, Clone, Copy, Default)]
pub struct MonitorWorkspaceRestoreInput<'a> {
    pub workspace: Option<&'a SerializedWorkspace>,
    /// Tasks another window of the app shows.
    pub owned_elsewhere: &'a [String],
    /// Tasks the board of this window shows. The monitor's own window has no board.
    pub board_task_ids: &'a [String],
    /// Tasks whose agent runs now.
    pub live_task_ids: &'a [String],
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MonitorWorkspaceRestorePlan {
    /// By their anchors.
    pub restorable: HashSet<String>,
    pub skipped: Vec<String>,
}

/// Whether a monitor may save its layout. One that never had a window may not save an empty one: it has not restored
/// yet, and would overwrite what it is about to read.
#[must_use]
pub fn should_persist_monitor_workspace(window_count: usize, has_held_windows: bool) -> bool {
    window_count > 0 || has_held_windows
}

#[must_use]
pub fn plan_monitor_workspace_restore(
    input: MonitorWorkspaceRestoreInput<'_>,
) -> MonitorWorkspaceRestorePlan {
    let mut plan = MonitorWorkspaceRestorePlan::default();
    let has = |ids: &[String], task_id: &str| ids.iter().any(|id| id == task_id);
    for window in input.workspace.into_iter().flat_map(|saved| &saved.windows) {
        // The layout keeps the anchor of any layer under this name.
        let anchor = &window.task_id;
        let is_task = window
            .kind
            .as_ref()
            .is_none_or(|kind| *kind == SerializedWorkspaceWindowKind::TaskDetail);
        let task = parse_monitor_anchor(anchor).filter(|_| is_task);
        let may_come_back = task.is_some_and(|task| {
            !has(input.owned_elsewhere, task.task_id)
                && !has(input.board_task_ids, task.task_id)
                && has(input.live_task_ids, task.task_id)
        });
        if may_come_back {
            plan.restorable.insert(anchor.clone());
        } else {
            plan.skipped.push(anchor.clone());
        }
    }
    plan
}
