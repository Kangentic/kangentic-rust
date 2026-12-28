//! `promoted-pull-request.ts`: a backlog item that is a pull request keeps its link when it becomes a task.

use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_diagnostics::artifacts::ArtifactError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Task, TaskUpdateInput};

use crate::linking::{PrLinks, filled};
use crate::registry::PullRequestRegistry;
use crate::shared::connector::DetectedPr;
use crate::task_patch::unchanged;

impl PullRequestRegistry {
    /// `promotedPullRequestFields(externalUrl)`: the pull request an item's address is of.
    #[must_use]
    pub fn promoted_pull_request_fields(&self, external_url: Option<&str>) -> Option<DetectedPr> {
        let link = filled(external_url.map(js::trim))?;
        self.detect_pr(link)
    }
}

impl PrLinks {
    /// `linkPromotedPullRequest(tasks, taskId, externalUrl, projectPath)`: the task with its link, or `None`
    /// when it got none. An address of another repository gives none, and neither does a task that has one.
    ///
    /// # Errors
    /// When the task cannot be read or written.
    pub async fn link_promoted_pull_request(
        &self,
        project_id: &str,
        task_id: &str,
        external_url: Option<&str>,
        project_path: Option<&str>,
    ) -> Result<Option<Task>, ArtifactError> {
        let registry = &self.parts().registry;
        let Some(found) = registry.promoted_pull_request_fields(external_url) else {
            return Ok(None);
        };
        let Some(project_path) = filled(project_path) else {
            return Ok(None);
        };
        if !registry
            .pull_request_belongs_to_repo(project_path, &found.url)
            .await
        {
            return Ok(None);
        }
        let _held = self.parts().locks.lock(task_id).await;
        self.on_board(project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            let is_free = |task: &Task| task.pr_url.is_none() && task.pr_number.is_none();
            if tasks.get_by_id(task_id)?.is_none_or(|task| !is_free(&task)) {
                return Ok(None);
            }
            let patch = TaskUpdateInput {
                pr_url: Some(Some(found.url.clone())),
                pr_number: Some(Some(found.number)),
                ..unchanged(task_id)
            };
            tasks.update(patch).map(Some)
        })
    }
}
