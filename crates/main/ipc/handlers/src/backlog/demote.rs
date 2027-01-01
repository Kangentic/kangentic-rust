//! `IPC.BACKLOG_DEMOTE`: a task goes back to the backlog.

use kangentic_db_repositories::{ExternalOrigin, NewAttachment};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::projects::project_repos::Repos;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{SenderPage, TaskBoardChange};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_types::{BacklogDemoteInput, BacklogTask, Task};

use super::{BacklogMessages, Copied, ProjectOf, no_project};
use crate::app::{Failure, KeptRepos as _};
use crate::register_all::detached::detach;

impl BacklogMessages {
    /// `IPC.BACKLOG_DEMOTE`. `project_id` is the task's own project, which need not be the open one.
    ///
    /// # Errors
    /// A refusal without a project, without such a task, and for a task of a workflow. Otherwise when its sessions or
    /// its worktree cannot be ended, or the item cannot be written.
    pub async fn demote(
        &self,
        sender: Option<SenderPage>,
        input: &BacklogDemoteInput,
        project_id: Option<&str>,
    ) -> Result<BacklogTask, Failure> {
        let context = self.repos.context(project_id)?;
        let path = context.project_path.filter(|path| !path.is_empty());
        let (id, path) = context.project_id.zip(path).ok_or_else(no_project)?;
        let project = ProjectOf { id, path };
        // Refused before anyone is told that the task is gone. One that joins a workflow while this waits is refused
        // below, and that is still told.
        self.demotable(&self.repos.of(Some(&project.id))?, &project, &input.task_id)?;
        self.promotions.abort(&input.task_id);
        let demoted = {
            let _lock = self.locks.lock(&input.task_id).await;
            self.demote_locked(&project, input).await
        };
        let change = TaskBoardChange {
            change: BoardChange::TaskDeleted,
            ids: vec![input.task_id.clone()],
        };
        self.announcer
            .task_write(sender, Some(&project.id), Some(&change));
        demoted
    }

    /// The task, unless it is in a workflow, which it would drop out of.
    fn demotable(
        &self,
        repos: &Repos<'_>,
        project: &ProjectOf,
        task_id: &str,
    ) -> Result<Task, Failure> {
        let task = repos.tasks().get_by_id(task_id)?;
        let task = task.ok_or_else(|| RefusalError::new(format!("Task {task_id} not found")))?;
        if let Some(title) = self.workflows.title(&task, &project.id) {
            let refusal = refusals::remove_first(&format!("#{}", task.display_id), &title);
            return Err(RefusalError::new(refusal.english()).into());
        }
        Ok(task)
    }

    async fn demote_locked(
        &self,
        project: &ProjectOf,
        input: &BacklogDemoteInput,
    ) -> Result<BacklogTask, Failure> {
        let task = self.demotable(&self.repos.kept(&project.id)?, project, &input.task_id)?;
        self.typed_messages.cancel(&input.task_id);
        self.deliveries.supersede(&input.task_id);
        self.ends
            .clean_up(&task, &project.id, &project.path)
            .await?;

        let backlog = self.kept_backlog(&project.id)?;
        let repos = self.repos.kept(&project.id)?;
        let task_id = &*task.id;
        let origin = ExternalOrigin {
            external_id: task.external_id,
            external_source: task.external_source,
            external_url: task.external_url,
            external_repository: task.external_repository.flatten(),
        };
        let item = backlog.items().create_from_task(
            task.title,
            task.description,
            Some(input.priority.unwrap_or(task.priority)),
            Some(input.labels.clone().unwrap_or(task.labels)),
            origin,
            Some(task.issue_links),
        )?;
        for file in repos.attachments().list(task_id)? {
            let copied = self.copy_file(&file.file_path, |base64_data| {
                let copy = NewAttachment {
                    filename: &file.filename,
                    base64_data,
                    media_type: &file.media_type,
                };
                backlog
                    .attachments()
                    .add(&project.path, &item.id, copy)
                    .map(drop)
            });
            match copied {
                Copied::Done => {}
                Copied::Missing(error) => self.report(&error, "demote_attachment_missing"),
                // The task stays on the board with its files.
                Copied::Failed(error) => {
                    backlog.attachments().delete_by_task_id(&item.id)?;
                    backlog.items().delete(&item.id)?;
                    return Err(error);
                }
            }
        }
        repos.attachments().delete_by_task_id(task_id)?;
        self.ends.delete_row(backlog.connection(), task_id)?;
        let removing = self.ends.remove_artifacts(&project.path, task_id);
        detach(&*self.background, removing);
        backlog.fresh(item)
    }
}
