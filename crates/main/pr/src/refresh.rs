//! `pr-refresh.ts`: which tasks' pull requests can still change, and which one to look at next.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;

use futures_util::FutureExt as _;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_shared_types::{OrUnknown, PRState, SwimlaneRole, Task};

use crate::linking::{LinkPrOptions, PrLinks};
use crate::shared::connector::PrLookupCaller;

/// `isEligibleForRefresh(task, laneRole)`
fn is_eligible_for_refresh(task: &Task, role: Option<&OrUnknown<SwimlaneRole>>) -> bool {
    let is_in = |wanted: SwimlaneRole| role.is_some_and(|role| *role == wanted);
    let is_over =
        |state: &OrUnknown<PRState>| *state == PRState::Merged || *state == PRState::Closed;
    if is_in(SwimlaneRole::Todo) || task.pr_state.as_ref().is_some_and(is_over) {
        return false;
    }
    task.pr_number.is_some()
        || task.worktree_path.is_some()
        || (task.pushed_branch.is_some() && !is_in(SwimlaneRole::Done))
}

/// `pickNextDuePR`: the task checked longest ago, of those whose last check is `interval_ms` old. One that
/// was never checked goes first.
#[must_use]
pub fn pick_next_due_pr(
    eligible_task_ids: &[String],
    last_checked_at: impl Fn(&str) -> Option<i64>,
    now: i64,
    interval_ms: i64,
) -> Option<&str> {
    eligible_task_ids
        .iter()
        .map(|task_id| (task_id.as_str(), last_checked_at(task_id)))
        .filter(|(_, checked_at)| {
            checked_at.is_none_or(|checked_at| now - checked_at >= interval_ms)
        })
        .min_by_key(|(_, checked_at)| *checked_at)
        .map(|(task_id, _)| task_id)
}

/// `nextPRDueAt`: when the next task is due, or `None` with no task.
#[must_use]
pub fn next_pr_due_at(
    eligible_task_ids: &[String],
    last_checked_at: impl Fn(&str) -> Option<i64>,
    now: i64,
    interval_ms: i64,
) -> Option<i64> {
    eligible_task_ids
        .iter()
        .map(|task_id| last_checked_at(task_id).map_or(now, |checked_at| checked_at + interval_ms))
        .min()
}

impl PrLinks {
    /// `listRefreshEligibleTasks(context, projectId)`: none when the board cannot be read.
    #[must_use]
    pub fn list_refresh_eligible_tasks(&self, project_id: &str) -> Vec<Task> {
        let listed = self.open_board(project_id, |connection| {
            // Without the columns every task counts as in neither To Do nor Done.
            let lanes = SwimlaneRepository::new(connection, &SystemStamps)
                .list_all()
                .unwrap_or_default();
            let roles: HashMap<String, _> = lanes
                .into_iter()
                .filter_map(|lane| Some((lane.id, lane.role?)))
                .collect();
            let mut tasks = TaskRepository::new(connection, &SystemStamps).list(None)?;
            tasks.retain(|task| is_eligible_for_refresh(task, roles.get(&task.swimlane_id)));
            Ok(tasks)
        });
        listed.and_then(|listed| listed).unwrap_or_default()
    }

    /// `refreshProjectPRs(context, projectId)`: looks at each of them, one after the other. One that fails
    /// does not stop the rest.
    pub async fn refresh_project_prs(&self, project_id: &str) {
        for task in self.list_refresh_eligible_tasks(project_id) {
            let options =
                LinkPrOptions::for_task(Some(project_id), &task.id, PrLookupCaller::RefreshPoll);
            // A defect is one that fails too.
            drop(AssertUnwindSafe(self.link_pr(options)).catch_unwind().await);
        }
    }
}
