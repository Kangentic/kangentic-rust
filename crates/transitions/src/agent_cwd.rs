//! Where a task's agent and its automations run.

use std::borrow::Cow;

use kangentic_agent_common::node_path::WorkingDirectory;
use kangentic_shared_types::{AutomationTrigger, OrUnknown, SwimlaneRole, Task};

/// The folder a task's agent runs in: its worktree, else the project, else the app's own folder. An empty path
/// counts as none.
#[must_use]
pub fn agent_cwd_for(
    worktree_path: Option<&str>,
    project_path: Option<&str>,
    app: &(impl WorkingDirectory + ?Sized),
) -> String {
    [worktree_path, project_path]
        .into_iter()
        .flatten()
        .find(|path| !path.is_empty())
        .map_or_else(|| app.working_directory(None), str::to_owned)
}

/// The task as an automation sees it. A move to Done removes the worktree, so the Done column's enter rows run
/// in the project.
#[must_use]
pub fn automation_task_view<'task>(
    task: &'task Task,
    column_role: Option<&OrUnknown<SwimlaneRole>>,
    trigger: AutomationTrigger,
) -> Cow<'task, Task> {
    let is_done = column_role.is_some_and(|role| *role == SwimlaneRole::Done);
    if is_done && trigger == AutomationTrigger::Enter && task.worktree_path.is_some() {
        return Cow::Owned(Task {
            worktree_path: None,
            ..task.clone()
        });
    }
    Cow::Borrowed(task)
}
