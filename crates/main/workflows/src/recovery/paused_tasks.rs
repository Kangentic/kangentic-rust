//! The tasks of a workflow whose agent is paused: `workflow-paused-tasks.ts`.

use std::rc::Rc;

use kangentic_shared_domain::sessions::task_session_states_of;
use kangentic_shared_domain::workflows::task_place;
use kangentic_shared_types::{
    SuspendedBy, Swimlane, Task, WorkflowPausedTask, WorkflowPausedTaskSuspendedBy,
    WorkflowTaskPlace,
};

use crate::error::Result;
use crate::tasks::WorkflowTask;
use crate::workflows::Workflows;

impl Workflows {
    /// `pausedWorkflowTasks`. `columns_of` gives a board's columns.
    pub(crate) fn paused_tasks(
        &self,
        members: &[WorkflowTask],
        mut columns_of: impl FnMut(&str) -> Rc<[Swimlane]>,
    ) -> Result<Vec<WorkflowPausedTask>> {
        if members.is_empty() {
            return Ok(Vec::new());
        }
        let sessions = self.app.sessions.list();
        let paused_sessions = task_session_states_of(&sessions).paused_session_id_by_task_id;
        let mut paused = Vec::new();
        for WorkflowTask { project_id, task } in members {
            let Some(session_id) = paused_sessions.get(task.id.as_str()) else {
                continue;
            };
            let session = sessions.iter().rfind(|session| session.id == *session_id);
            let paused_by =
                session.and_then(|session| session.suspended_by.as_ref()?.as_ref()?.known());
            let suspended_by = match paused_by {
                Some(SuspendedBy::User) => WorkflowPausedTaskSuspendedBy::User,
                Some(SuspendedBy::Auto) => WorkflowPausedTaskSuspendedBy::Auto,
                _ => continue,
            };
            let columns = columns_of(project_id);
            if task_place(&columns, task) != WorkflowTaskPlace::Working {
                continue;
            }
            paused.push(WorkflowPausedTask {
                task_id: task.id.clone(),
                display_id: task.display_id,
                column_name: column_name(&columns, task),
                suspended_by,
                paused_at: self.paused_at(project_id, session_id)?,
            });
        }
        Ok(paused)
    }

    fn paused_at(&self, project_id: &str, session_id: &str) -> Result<Option<String>> {
        let Some(database) = self.existing_database(project_id)? else {
            return Ok(None);
        };
        let record = self.sessions_in(&database).find_by_any_id(session_id)?;
        Ok(record.and_then(|record| record.suspended_at))
    }
}

/// The name of the task's column, or nothing when the board has it no more.
fn column_name(columns: &[Swimlane], task: &Task) -> String {
    let column = columns.iter().find(|column| column.id == task.swimlane_id);
    column.map(|column| column.name.clone()).unwrap_or_default()
}
