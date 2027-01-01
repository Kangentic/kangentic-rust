//! What every request about a workflow asks first: `workflow-requests.ts` and `workflow-lanes.ts`.

use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_types::{Swimlane, Workflow, WorkflowState};

use crate::error::{Result, WorkflowError};
use crate::workflows::Workflows;

/// Refuses a change to a workflow that has not started, or is complete.
pub(crate) fn require_started(workflow: &Workflow, action: &str) -> Result<()> {
    match workflow.state.known() {
        Some(WorkflowState::Draft) => Err(WorkflowError::request(format!(
            "\"{}\" has not started. Change its plan with kangentic_save_workflow instead of {action}.",
            workflow.title
        ))),
        Some(WorkflowState::Done) => Err(WorkflowError::request(format!(
            "\"{}\" is complete.",
            workflow.title
        ))),
        _ => Ok(()),
    }
}

impl Workflows {
    /// `requireWorkflow`
    ///
    /// # Errors
    /// When the project has no such workflow, or its database cannot be read.
    pub fn require_workflow(&self, home_project_id: &str, workflow_id: &str) -> Result<Workflow> {
        let workflow = match self.existing_database(home_project_id)? {
            Some(database) => self.workflows_in(&database).get_by_id(workflow_id)?,
            None => None,
        };
        workflow.ok_or_else(|| {
            WorkflowError::request(format!(
                "{} List them with kangentic_list_workflows.",
                refusals::not_found(workflow_id).english()
            ))
        })
    }

    /// `safeLanes`: the columns of a board, or none when it cannot be read.
    pub(crate) fn safe_columns(&self, project_id: &str) -> Vec<Swimlane> {
        let read = || -> Result<Vec<Swimlane>> {
            let Some(database) = self.existing_database(project_id)? else {
                return Ok(Vec::new());
            };
            Ok(self.columns_in(&database).list_home()?)
        };
        read().unwrap_or_else(|error| {
            self.report(&error, "lanes_read");
            Vec::new()
        })
    }
}
