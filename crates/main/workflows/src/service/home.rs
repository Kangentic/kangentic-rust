//! The workflow a task is in, wherever it lives: `workflow-home.ts` and `workflow-never-started.ts`.

use kangentic_db_repositories::TaskMoveRepository;
use kangentic_shared_types::{OrUnknown, Swimlane, SwimlaneRole, Task, Workflow, WorkflowState};

use crate::error::Result;
use crate::turn::step_condition::{has_role, role_of};
use crate::workflows::Workflows;

/// A text that is there and not empty: what the original's `if (text)` asks.
pub(crate) fn given(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

pub(crate) fn is_archived(task: &Task) -> bool {
    given(task.archived_at.as_ref()).is_some()
}

impl Workflows {
    /// `workflowOfTask`
    ///
    /// # Errors
    /// When the workflow's project cannot be read.
    pub fn workflow_of_task(&self, task: &Task, project_id: &str) -> Result<Option<Workflow>> {
        let Some(workflow_id) = given(task.workflow_id.as_ref()) else {
            return Ok(None);
        };
        let home = task.workflow_project_id.as_deref().unwrap_or(project_id);
        let Some(database) = self.existing_database(home)? else {
            return Ok(None);
        };
        Ok(self.workflows_in(&database).get_by_id(workflow_id)?)
    }

    /// `isInWorkflow`: yes when the workflow cannot be read.
    #[must_use]
    pub fn is_in_workflow(&self, task: &Task, project_id: &str) -> bool {
        match self.workflow_of_task(task, project_id) {
            Ok(workflow) => workflow.is_some(),
            Err(error) => {
                self.report(&error, "membership_read");
                true
            }
        }
    }

    /// `taskWorkflowState`: `None` for a task in no workflow, and when it cannot be read.
    #[must_use]
    pub fn task_workflow_state(
        &self,
        task: &Task,
        project_id: &str,
    ) -> Option<OrUnknown<WorkflowState>> {
        match self.workflow_of_task(task, project_id) {
            Ok(workflow) => workflow.map(|workflow| workflow.state),
            Err(error) => {
                self.report(&error, "workflow_state_read");
                None
            }
        }
    }

    /// `isTaskWorkflowPaused`
    #[must_use]
    pub fn is_task_workflow_paused(&self, task: &Task, project_id: &str) -> bool {
        self.task_workflow_state(task, project_id)
            .is_some_and(|state| state == WorkflowState::Paused)
    }

    /// `isTaskHeldByWorkflowPause`: its workflow is paused, and not because this task was reopened.
    #[must_use]
    pub fn is_task_held_by_pause(&self, task: &Task, project_id: &str) -> bool {
        match self.workflow_of_task(task, project_id) {
            Ok(Some(workflow)) if workflow.state == WorkflowState::Paused => {
                let mut reopened = workflow.reopened_tasks.iter().flatten();
                !reopened.any(|entry| entry.task_id == task.id)
            }
            Ok(_) => false,
            Err(error) => {
                self.report(&error, "workflow_state_read");
                false
            }
        }
    }

    /// `isRunningWorkflowStepTask`
    #[must_use]
    pub fn is_running_step_task(&self, project_id: &str, task_id: &str) -> bool {
        self.read_running_step_task(project_id, task_id)
            .unwrap_or_else(|error| {
                self.report(&error, "step_task_read");
                false
            })
    }

    fn read_running_step_task(&self, project_id: &str, task_id: &str) -> Result<bool> {
        let Some(database) = self.existing_database(project_id)? else {
            return Ok(false);
        };
        let Some(task) = self.tasks_in(&database).get_by_id(task_id)? else {
            return Ok(false);
        };
        if is_archived(&task) || given(task.workflow_id.as_ref()).is_none() {
            return Ok(false);
        }
        let column = self.columns_in(&database).get_by_id(&task.swimlane_id)?;
        if column.as_ref().and_then(role_of).is_some() {
            return Ok(false);
        }
        let workflow = self.workflow_of_task(&task, project_id)?;
        Ok(workflow.is_some_and(|workflow| workflow.state == WorkflowState::Running))
    }

    /// `isNeverStarted`: the task waits in To Do, and no agent ever worked on it.
    pub(crate) fn is_never_started(
        &self,
        project_id: &str,
        task: &Task,
        columns: &[Swimlane],
    ) -> bool {
        let has_worked = [&task.session_id, &task.worktree_path]
            .into_iter()
            .any(|value| given(value.as_ref()).is_some());
        if is_archived(task) || has_worked {
            return false;
        }
        let column = columns.iter().find(|column| column.id == task.swimlane_id);
        let Some(column) = column.filter(|column| has_role(column, SwimlaneRole::Todo)) else {
            return false;
        };
        let read = || -> Result<bool> {
            let Some(database) = self.existing_database(project_id)? else {
                return Ok(false);
            };
            if self
                .sessions_in(&database)
                .get_latest_for_task(&task.id)?
                .is_some()
            {
                return Ok(false);
            }
            Ok(!TaskMoveRepository::new(&database).has_entered_other_lane(&task.id, &column.id)?)
        };
        read().unwrap_or_else(|error| {
            self.report(&error, "never_started_read");
            false
        })
    }
}
