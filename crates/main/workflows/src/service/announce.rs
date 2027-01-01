//! Tells the user and the board what a workflow did: `workflow-board-announce.ts` and
//! `workflow-complete.ts`.

use kangentic_shared_types::{Number, WorkflowCompletedEvent};

use crate::error::Result;
use crate::workflows::Workflows;

impl Workflows {
    /// `announceBoardChange`
    pub(crate) fn announce_board_change(&self, project_id: &str) {
        if let Err(error) = self.app.notices.board_changed(project_id) {
            self.report(&error, "board_listener");
        }
        self.app.notices.task_moved_by_automation(project_id);
    }

    /// `announceWorkflowComplete`
    pub(crate) fn announce_complete(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task_count: usize,
    ) -> Result<()> {
        let database = self.database(home_project_id)?;
        let Some(workflow) = self.workflows_in(&database).get_by_id(workflow_id)? else {
            return Ok(());
        };
        tracing::info!(
            "[WORKFLOW] \"{}\" is complete ({task_count} tasks in Done)",
            workflow.title
        );
        self.app
            .notices
            .workflow_completed(&WorkflowCompletedEvent {
                workflow_id: workflow_id.to_owned(),
                title: workflow.title,
                task_count: Number::from(task_count),
                project_id: home_project_id.to_owned(),
            });
        Ok(())
    }
}
