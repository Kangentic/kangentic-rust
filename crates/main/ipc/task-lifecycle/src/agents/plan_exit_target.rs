//! `plan-exit-target.ts`: where a task goes when its plan is approved.

use kangentic_db_repositories::{RepositoryError, SwimlaneRepository};
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_domain::workflows::next_on_route;
use kangentic_shared_types::{Swimlane, Task};
use kangentic_transition_engine::spawn::column_strategy::apply_profile_to_lane;

use crate::tasks::task_profile::{BoardProfileList, load_task_profile};

/// The columns of a project, or a copy of them that somebody has read.
pub trait ProjectColumns {
    /// Those of every board.
    ///
    /// # Errors
    /// When the project cannot be read, here and below.
    fn all(&self) -> Result<Vec<Swimlane>, RepositoryError>;

    /// `getById`
    ///
    /// # Errors
    /// See [`ProjectColumns::all`].
    fn column(&self, id: &str) -> Result<Option<Swimlane>, RepositoryError>;
}

impl ProjectColumns for SwimlaneRepository<'_> {
    fn all(&self) -> Result<Vec<Swimlane>, RepositoryError> {
        self.list_all()
    }

    fn column(&self, id: &str) -> Result<Option<Swimlane>, RepositoryError> {
        self.get_by_id(id)
    }
}

impl ProjectColumns for [Swimlane] {
    fn all(&self) -> Result<Vec<Swimlane>, RepositoryError> {
        Ok(self.to_vec())
    }

    fn column(&self, id: &str) -> Result<Option<Swimlane>, RepositoryError> {
        Ok(self.iter().find(|column| column.id == id).cloned())
    }
}

/// `planExitTargetFor`: a task of a workflow follows its route, and any other goes where its column sends it under
/// the task's profile.
///
/// # Errors
/// When the project cannot be read.
pub fn plan_exit_target_for(
    profiles: &dyn BoardProfileList,
    task: &Task,
    from_swimlane_id: &str,
    columns: &(impl ProjectColumns + ?Sized),
    project_path: Option<&str>,
) -> Result<Option<Swimlane>, RepositoryError> {
    if task.workflow_id.as_deref().is_some_and(|id| !id.is_empty()) {
        let every_column = columns.all()?;
        let on_board = board_of_column(&every_column, Some(from_swimlane_id));
        return Ok(next_on_route(&on_board, task.into(), from_swimlane_id).cloned());
    }
    let column = columns.column(from_swimlane_id)?;
    let profile = load_task_profile(profiles, &task.id, task.profile_id.as_deref(), project_path);
    let every_column = columns.all()?;
    let column = apply_profile_to_lane(column.as_ref(), profile.as_ref(), Some(&every_column));
    let target_id = column.and_then(|column| column.plan_exit_target_id.clone());
    match target_id.filter(|id| !id.is_empty()) {
        Some(target_id) => columns.column(&target_id),
        None => Ok(None),
    }
}
