//! `stopped-mark.ts`: whether the board shows a task as stopped, and `shared/show-automation-notification.ts`.

use std::fmt;
use std::rc::Rc;

use kangentic_database::Stamps;
use kangentic_db_repositories::{
    AutomationRunRepository, ColumnStopCause, TaskMoveRepository, TaskRepository,
};
use kangentic_shared_types::NotificationInput;
use kangentic_workflows::app::Databases;

use crate::app::{AutomationNotices, Failure, StoppedTasks, TaskStop};

/// Reads the mark of a task from its runs.
#[derive(Clone)]
pub struct StoppedMarks {
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
    pub tasks: Rc<dyn StoppedTasks>,
}

impl StoppedMarks {
    /// `refreshStoppedMark`. A mark that cannot be read stays as it is.
    pub fn refresh(&self, project_id: &str, task_id: &str) {
        match self.read(project_id, task_id) {
            Ok(stop) => self.tasks.set_stopped(task_id, stop),
            Err(error) => {
                let task = kangentic_shared_domain::js::first_units(task_id, 8);
                tracing::warn!("[turn-end] Could not read whether task {task} is stopped: {error}");
            }
        }
    }

    fn read(&self, project_id: &str, task_id: &str) -> Result<Option<TaskStop>, Failure> {
        let connection = self.databases.get(project_id)?;
        let task = TaskRepository::new(&connection, &*self.stamps).get_by_id(task_id)?;
        let Some(task) = task.filter(|task| task.archived_at.as_deref().is_none_or(str::is_empty))
        else {
            return Ok(None);
        };
        let column = &task.swimlane_id;
        let since = TaskMoveRepository::new(&connection).visit_started_at(&task.id, column)?;
        let runs = AutomationRunRepository::new(&connection, &*self.stamps);
        if let Some(stop) = runs.column_stop(&task.id, column, since.as_deref())? {
            return Ok(Some(match stop.cause {
                ColumnStopCause::SpentRow => TaskStop::Visit,
                ColumnStopCause::Reply => TaskStop::Turn,
            }));
        }
        if task.workflow_id.is_none() {
            return Ok(None);
        }
        let is_stopped = runs.is_waiting_on_user(&task.id, column, since.as_deref())?
            || runs.is_stalled(&task.id)?;
        Ok(is_stopped.then_some(TaskStop::Turn))
    }
}

impl fmt::Debug for StoppedMarks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoppedMarks")
            .finish_non_exhaustive()
    }
}

/// `showAutomationNotification`: on the desktop, then on the paired phones.
///
/// # Errors
/// When one of them fails. The phones are not told when the desktop did.
pub fn show_automation_notification(
    notices: &dyn AutomationNotices,
    input: &NotificationInput,
) -> Result<(), Failure> {
    notices.show_desktop(input)?;
    notices.notify_phones(input)
}
