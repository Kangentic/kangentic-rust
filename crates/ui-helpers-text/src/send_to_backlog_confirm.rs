//! Whether sending a task to the backlog asks first.

use kangentic_shared_types::Task;

/// It asks when the task has a session or a worktree to lose, unless the user turned the question off.
#[must_use]
pub fn send_to_backlog_asks_first(task: &Task, skip_delete_confirm: bool) -> bool {
    let is_set = |value: &Option<String>| value.as_ref().is_some_and(|value| !value.is_empty());
    !skip_delete_confirm && (is_set(&task.session_id) || is_set(&task.worktree_path))
}
