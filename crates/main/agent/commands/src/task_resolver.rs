//! Which task a tool means: `task-resolver.ts`.

use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{Number, Task};

use crate::js::to_number;

/// `resolveTask`: by its number, with or without a `#`, or by its id.
///
/// # Errors
/// When the board cannot be read.
pub fn resolve_task(
    tasks: &TaskRepository<'_>,
    task_id: &str,
) -> Result<Option<Task>, RepositoryError> {
    let text = trim(task_id);
    let number = to_number(text.strip_prefix('#').unwrap_or(text));
    if let Some(number) =
        number.filter(|number| number.is_finite() && number.fract() == 0.0 && *number > 0.0)
        && let Some(task) = tasks.get_by_display_id(Number::new(number))?
    {
        return Ok(Some(task));
    }
    tasks.get_by_id(task_id)
}
