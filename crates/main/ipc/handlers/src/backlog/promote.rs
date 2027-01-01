//! `IPC.BACKLOG_PROMOTE`: items of the backlog become tasks of a column, and their agents start.

use kangentic_db_repositories::NewAttachment;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::SpawnRequest;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::TaskBoardChange;
use kangentic_ipc_task_lifecycle::worktrees::task_git::SharedTask;
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BacklogPromoteInput, BacklogTask, Swimlane, Task, TaskCreateInput, TaskIssueLink,
    TaskUpdateInput, ipc,
};
use serde_json::json;

use super::outside::PromotedStart;
use super::{BacklogMessages, Copied, ProjectOf};
use crate::app::{Failure, KeptRepos as _};
use crate::register_all::called_off::is_abort;
use crate::register_all::detached::detach;
use crate::register_all::send_to_renderer::send_to_renderer;

/// What a promote has done so far. It counts also when the rest of it fails.
#[derive(Default)]
struct Promoted {
    task_ids: Vec<String>,
    /// The tasks from an imported item, with its address.
    imported: Vec<(String, String)>,
    tasks: Vec<Task>,
}

/// The item as a new task. It keeps where it came from, so an import still knows it.
fn task_of(
    item: BacklogTask,
    issue_links: Vec<TaskIssueLink>,
    swimlane_id: &str,
) -> TaskCreateInput {
    TaskCreateInput {
        title: item.title,
        description: item.description,
        swimlane_id: swimlane_id.to_owned(),
        labels: Some(item.labels),
        priority: Some(item.priority),
        external_id: item.external_id,
        external_source: item.external_source,
        external_repository: item.external_repository.flatten(),
        external_url: item.external_url,
        issue_links: Some(issue_links),
        base_branch: None,
        use_worktree: None,
        custom_branch_name: None,
        model_override: None,
        effort_override: None,
        agent_override: None,
        permission_mode: None,
        auto_command: None,
        profile_id: None,
        run_mode: None,
        automations_disabled: None,
        pending_attachments: None,
        artifacts: None,
        artifact_source: None,
        dismissed_artifacts: None,
        created_at: None,
        workflow: None,
    }
}

impl BacklogMessages {
    /// `IPC.BACKLOG_PROMOTE`: the new tasks. Their worktrees and agents come after the answer.
    ///
    /// # Errors
    /// A refusal without an open project or such a column. Otherwise when an item cannot become a task. Those before
    /// it are on the board then.
    pub fn promote(&self, input: &BacklogPromoteInput) -> Result<Vec<Task>, Failure> {
        let project = self.open_project()?;
        let repos = self.repos.of(Some(&project.id))?;
        let column = repos.swimlanes().get_by_id(&input.target_swimlane_id)?;
        drop(repos);
        let column = column.ok_or_else(|| {
            RefusalError::new(format!("Swimlane {} not found", input.target_swimlane_id))
        })?;
        let mut promoted = Promoted::default();
        let result =
            self.promote_items(&project, &input.backlog_task_ids, &column.id, &mut promoted);
        if !promoted.task_ids.is_empty() {
            let change = TaskBoardChange {
                change: BoardChange::TaskCreated,
                ids: promoted.task_ids,
            };
            self.announcer.board_change(Some(&project.id), &change);
        }
        for (task_id, external_url) in promoted.imported {
            self.link_pull_request(&project, task_id, external_url);
        }
        result?;
        if column.auto_spawn && !promoted.tasks.is_empty() {
            let (this, tasks) = (self.clone(), promoted.tasks.clone());
            let starting = async move {
                if let Err(error) = this.start_agents(&project, tasks, &column).await {
                    this.report(&error, "promote_spawn");
                    tracing::error!("[BACKLOG_PROMOTE] Background agent spawn failed: {error}");
                }
            };
            detach(&*self.background, starting);
        }
        Ok(promoted.tasks)
    }

    fn promote_items(
        &self,
        project: &ProjectOf,
        item_ids: &[String],
        swimlane_id: &str,
        promoted: &mut Promoted,
    ) -> Result<(), Failure> {
        let backlog = self.backlog_of(&project.id)?;
        let repos = self.repos.of(Some(&project.id))?;
        for item_id in item_ids {
            let Some(item) = backlog.items().get_by_id(item_id)? else {
                continue;
            };
            let external_url = item.external_url.clone().filter(|url| !url.is_empty());
            let issue_links = backlog.items().list_issue_links(item_id)?;
            let task = repos
                .tasks()
                .create(task_of(item, issue_links, swimlane_id))?;
            promoted.task_ids.push(task.id.clone());
            if let Some(external_url) = external_url {
                promoted.imported.push((task.id.clone(), external_url));
            }
            for file in backlog.attachments().list(item_id)? {
                let copied = self.copy_file(&file.file_path, |base64_data| {
                    let copy = NewAttachment {
                        filename: &file.filename,
                        base64_data,
                        media_type: &file.media_type,
                    };
                    repos
                        .attachments()
                        .add(&project.path, &task.id, copy)
                        .map(drop)
                });
                match copied {
                    Copied::Done => {}
                    Copied::Missing(error) => self.report(&error, "promote_attachment_missing"),
                    // The item keeps its files and its place in the backlog.
                    // The original still looks for the pull request of the task it undid. This keeps that.
                    Copied::Failed(error) => {
                        repos.attachments().delete_by_task_id(&task.id)?;
                        self.ends.delete_row(backlog.connection(), &task.id)?;
                        promoted.task_ids.pop();
                        return Err(error);
                    }
                }
            }
            backlog.attachments().delete_by_task_id(item_id)?;
            backlog.items().delete(item_id)?;
            let fresh = repos.tasks().get_by_id(&task.id)?;
            promoted.tasks.push(fresh.unwrap_or(task));
        }
        Ok(())
    }

    /// An item from a pull request of the project's repository has it as its task's own, with its state.
    fn link_pull_request(&self, project: &ProjectOf, task_id: String, external_url: String) {
        let this = self.clone();
        let (project_id, project_path) = (project.id.clone(), project.path.clone());
        let linking = async move {
            let linked = async {
                let link =
                    this.pull_requests
                        .link(&project_id, &task_id, &external_url, &project_path);
                if !link.await? {
                    return Ok(());
                }
                let channel = ipc::TASK_PR_LINK_CHANGED;
                send_to_renderer(
                    &*this.window,
                    &*this.push_log,
                    channel,
                    vec![json!(project_id)],
                )?;
                this.pull_requests.read(&project_id, &task_id).await
            };
            if let Err(error) = linked.await {
                this.report(&error, "promote_link_pr");
            }
        };
        detach(&*self.background, linking);
    }

    /// One task after the other. An error ends the whole batch, and the tasks after it get no agent.
    async fn start_agents(
        &self,
        project: &ProjectOf,
        tasks: Vec<Task>,
        column: &Swimlane,
    ) -> Result<(), Failure> {
        for task in tasks {
            let task_id = task.id.clone();
            // Made before the wait for the lock, so that a move can stop a start that still waits.
            let controller = self.promotions.begin(&task_id);
            let _lock = self.locks.lock(&task_id).await;
            let start = PromotedStart {
                project_id: project.id.clone(),
                project_path: project.path.clone(),
                task: SharedTask::new(task.into()),
                on_progress: self.starts.progress(&task_id),
                signal: controller.signal().clone(),
            };
            let mut started = self.start_agent(&start, column).await;
            if let Err(error) = &started
                && is_abort(&**error)
            {
                started = self.called_off(project, &task_id);
            }
            self.starts.clear_progress(&task_id);
            self.promotions.end(&task_id, &controller);
            started?;
        }
        Ok(())
    }

    fn called_off(&self, project: &ProjectOf, task_id: &str) -> Result<(), Failure> {
        tracing::info!(
            "[BACKLOG_PROMOTE] Aborted promotion for task {}",
            js::first_units(task_id, 8)
        );
        detach(&*self.background, self.ends.end_sessions(task_id));
        let change = TaskUpdateInput {
            session_id: Some(None),
            ..TaskUpdateInput::no_change(task_id)
        };
        self.repos.kept(&project.id)?.tasks().update(change)?;
        Ok(())
    }

    async fn start_agent(&self, start: &PromotedStart, column: &Swimlane) -> Result<(), Failure> {
        if let Err(error) = self.starts.worktree(start).await {
            return self.blocked(start, SpawnFailureStep::Worktree, error);
        }
        if let Err(error) = self.starts.checkout(start).await {
            return self.blocked(start, SpawnFailureStep::Checkout, error);
        }
        let task = start.task.borrow().clone();
        let request = SpawnRequest {
            signal: start.signal.clone(),
            ..SpawnRequest::new(
                &start.project_id,
                Some(&start.project_path),
                task,
                column.clone(),
            )
        };
        self.starts.spawn(request).await
    }

    /// The user hears of it, and the next task has its turn.
    fn blocked(
        &self,
        start: &PromotedStart,
        step: SpawnFailureStep,
        error: Failure,
    ) -> Result<(), Failure> {
        if is_abort(&*error) {
            return Err(error);
        }
        if step == SpawnFailureStep::Worktree {
            tracing::error!("[BACKLOG_PROMOTE] Worktree creation failed: {error}");
        } else {
            tracing::error!("[BACKLOG_PROMOTE] Branch checkout failed: {error}");
        }
        self.starts
            .blocked(&start.task.borrow(), step, &*error, &start.project_id);
        Ok(())
    }
}
