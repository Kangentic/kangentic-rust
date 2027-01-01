//! The order a column shows its tasks in: `column-task-order.ts`.

use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_shared_domain::sessions::{sort_by_run_order, sorts_by_run_order};
use kangentic_shared_types::{Swimlane, Task};

use crate::app::RunGroupOf;
use crate::context::CommandContext;

/// `runGroupsForColumn`. `None` for a column that shows its tasks in their own order.
pub(crate) fn run_groups_for_column(
    context: &CommandContext,
    swimlane: &Swimlane,
) -> Option<RunGroupOf> {
    sorts_by_run_order(swimlane.max_agents).then(|| context.app.agents.run_groups())
}

/// `columnTasksInOrder`
pub(crate) fn column_tasks_in_order(
    context: &CommandContext,
    tasks: &TaskRepository<'_>,
    swimlane: &Swimlane,
) -> Result<Vec<Task>, RepositoryError> {
    let listed = tasks.list(Some(&swimlane.id))?;
    Ok(match run_groups_for_column(context, swimlane) {
        Some(group_of) => sort_by_run_order(listed, group_of),
        None => listed,
    })
}
