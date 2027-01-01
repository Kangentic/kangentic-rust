//! What the messages about tasks ask of the rest of the app: one trait for each part that owns the answers.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_launch::issue_links::{
    IssueLinkHost, ready_issue_link_servers, resolve_issue_link,
};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::OnboardingMilestone;
use kangentic_artifacts::artifacts::domain_report::ArtifactDomainReports;
use kangentic_automations::held_messages::HeldMessages;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::git::git_queue::GitLockOptions;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{AgentSpawns, SpawnRequest};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::{CleanupOptions, ProjectOfTask};
use kangentic_ipc_task_lifecycle::cleanup::task_delete::{TaskDeletion, WorkflowNews};
use kangentic_ipc_task_lifecycle::projects::project_create::AppUsageCounts;
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::OnProgress;
use kangentic_ipc_task_lifecycle::worktrees::task_git::{
    CheckoutOptions, EnsureOptions, SharedTask, TaskGit,
};
use kangentic_pr::linking::{LinkPrOptions, PrLinks};
use kangentic_pr::shared::connector::PrLookupCaller;
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    ActivityState, ResolveIssueLinkResult, Task, TaskArtifact, TaskArtifactSource,
    TaskBulkDeleteProgress,
};
use kangentic_workflows::service::service_app::TaskRemovals;
use kangentic_workflows::{ReopenRecord, WorkflowMove, Workflows};
use rusqlite::Connection;

use crate::app::{Failure, ProjectContext};

/// Work that is waited for.
pub type Work<'a, Answer> = LocalBoxFuture<'a, Result<Answer, Failure>>;

/// `agent-spawn.ts` and `task-git.ts`: gives a task its worktree and starts its agent.
pub trait TaskStarts {
    /// `ensureTaskWorktree`. What it learns about the task is written there too.
    fn ensure_worktree(
        &self,
        project: &ProjectContext,
        task: &SharedTask,
        on_progress: Option<OnProgress>,
    ) -> Work<'static, ()>;

    /// `ensureTaskBranchCheckout`
    fn ensure_branch(
        &self,
        project: &ProjectContext,
        task: &Task,
        on_progress: Option<OnProgress>,
    ) -> Work<'static, ()>;

    /// `spawnAgent`
    fn spawn(&self, request: SpawnRequest) -> Work<'static, ()>;

    /// `resolveEffectiveBaseBranch`
    fn effective_base_branch(&self, task: &Task, project_path: &str) -> String;
}

/// The starts of the app.
pub struct AppTaskStarts {
    pub git: TaskGit,
    /// `None` in an app that starts no agent. A task gets its worktree there, and nothing else.
    pub spawns: Option<AgentSpawns>,
}

impl TaskStarts for AppTaskStarts {
    fn ensure_worktree(
        &self,
        project: &ProjectContext,
        task: &SharedTask,
        on_progress: Option<OnProgress>,
    ) -> Work<'static, ()> {
        let (git, project, task) = (self.git.clone(), project.clone(), task.clone());
        Box::pin(async move {
            let rows = git
                .repos
                .rows(project.project_id.as_deref().unwrap_or_default());
            let options = EnsureOptions {
                on_progress,
                project_id: project.project_id,
                ..EnsureOptions::default()
            };
            git.ensure_worktree(&task, &rows, project.project_path.as_deref(), options)
                .await?;
            Ok(())
        })
    }

    fn ensure_branch(
        &self,
        project: &ProjectContext,
        task: &Task,
        on_progress: Option<OnProgress>,
    ) -> Work<'static, ()> {
        let (git, project, task) = (self.git.clone(), project.clone(), task.clone());
        Box::pin(async move {
            let options = CheckoutOptions {
                on_progress,
                project_id: project.project_id,
                ..CheckoutOptions::default()
            };
            git.ensure_branch_checkout(&task, project.project_path.as_deref(), &options)
                .await?;
            Ok(())
        })
    }

    fn spawn(&self, request: SpawnRequest) -> Work<'static, ()> {
        let spawns = self.spawns.clone();
        Box::pin(async move {
            match spawns {
                Some(spawns) => spawns.spawn(request).await,
                None => Ok(()),
            }
        })
    }

    fn effective_base_branch(&self, task: &Task, project_path: &str) -> String {
        self.git.effective_base_branch(task, project_path)
    }
}

impl fmt::Debug for AppTaskStarts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppTaskStarts")
            .finish_non_exhaustive()
    }
}

/// `sessionManager`, for the agents of tasks, beside [`Sessions`](crate::app::Sessions).
pub trait TaskAgents {
    /// `getActivityCache()[sessionId]`
    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    /// `drainQueue`: agents that wait may start.
    fn drain_queue(&self);
}

impl TaskAgents for SessionManager {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.activity_cache().get(session_id).copied()
    }

    fn drain_queue(&self) {
        Self::drain_queue(self);
    }
}

/// What a task that is restored, changed or deleted asks of workflows.
pub trait TaskWorkflows: WorkflowNews {
    /// `checkWorkflowMove`: why the move is refused.
    ///
    /// # Errors
    /// When the board cannot be read.
    fn check_move(&self, asked: WorkflowMove<'_>) -> Result<Option<String>, Failure>;

    /// `isReopenMove`, for a person's move.
    fn is_reopen_move(&self, project_id: &str, task: &Task, to_swimlane_id: &str) -> bool;

    /// `pauseForReopen`
    fn pause_for_reopen<'a>(
        &'a self,
        project_id: &'a str,
        tasks: &'a [Task],
    ) -> Work<'a, Vec<ReopenRecord>>;

    /// `undoReopen`
    fn undo_reopen<'a>(
        &'a self,
        project_id: &'a str,
        records: &'a [ReopenRecord],
    ) -> LocalBoxFuture<'a, ()>;

    /// `taskHoldRefusal`
    fn hold_refusal(&self, task: &Task, project_id: &str) -> Option<String>;
}

impl TaskWorkflows for Workflows {
    fn check_move(&self, asked: WorkflowMove<'_>) -> Result<Option<String>, Failure> {
        Ok(Self::check_move(self, asked)?)
    }

    fn is_reopen_move(&self, project_id: &str, task: &Task, to_swimlane_id: &str) -> bool {
        let origin = kangentic_shared_domain::workflows::WorkflowMoveOrigin::Renderer;
        Self::is_reopen_move(self, project_id, task, to_swimlane_id, origin)
    }

    fn pause_for_reopen<'a>(
        &'a self,
        project_id: &'a str,
        tasks: &'a [Task],
    ) -> Work<'a, Vec<ReopenRecord>> {
        Box::pin(async move { Ok(Self::pause_for_reopen(self, project_id, tasks).await?) })
    }

    fn undo_reopen<'a>(
        &'a self,
        project_id: &'a str,
        records: &'a [ReopenRecord],
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(Self::undo_reopen(self, project_id, records))
    }

    fn hold_refusal(&self, task: &Task, project_id: &str) -> Option<String> {
        self.task_hold_refusal(task, project_id)
    }
}

/// `task-cleanup.ts` and `task-delete.ts`: what goes with a task, or with its session.
pub trait TaskEnds {
    /// `deleteTaskWithCleanup`
    fn delete(&self, project: &ProjectContext, task_id: &str) -> Work<'static, ()>;

    /// `cleanupTaskResources`
    fn clean_up(&self, project: &ProjectContext, task: &Task) -> Work<'static, ()>;

    /// `cleanupTaskSession`
    fn end_session(&self, project: &ProjectContext, task: &Task) -> Work<'static, ()>;

    /// `TaskRepository.delete`
    ///
    /// # Errors
    /// When the row cannot be deleted.
    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<(), Failure>;

    /// `removeTaskArtifacts`. It never fails.
    fn remove_artifacts(
        &self,
        project_path: Option<&str>,
        task_id: &str,
    ) -> LocalBoxFuture<'static, ()>;
}

fn of_task(project: &ProjectContext) -> ProjectOfTask<'_> {
    ProjectOfTask {
        id: project.project_id.as_deref(),
        path: project.project_path.as_deref(),
    }
}

impl TaskEnds for TaskDeletion {
    fn delete(&self, project: &ProjectContext, task_id: &str) -> Work<'static, ()> {
        let (deletion, project, task_id) = (self.clone(), project.clone(), task_id.to_owned());
        Box::pin(async move {
            let ProjectOfTask { id, path } = of_task(&project);
            deletion
                .delete_task_with_cleanup(id, path, &task_id, None)
                .await?;
            Ok(())
        })
    }

    fn clean_up(&self, project: &ProjectContext, task: &Task) -> Work<'static, ()> {
        let (cleanup, project, task) = (self.cleanup.clone(), project.clone(), task.clone());
        Box::pin(async move {
            let rows = cleanup
                .repos
                .rows(project.project_id.as_deref().unwrap_or_default());
            let options = CleanupOptions::default();
            cleanup
                .cleanup_task_resources(&task, &rows, of_task(&project), &options)
                .await
        })
    }

    fn end_session(&self, project: &ProjectContext, task: &Task) -> Work<'static, ()> {
        let (cleanup, project, task) = (self.cleanup.clone(), project.clone(), task.clone());
        Box::pin(async move {
            let rows = cleanup
                .repos
                .rows(project.project_id.as_deref().unwrap_or_default());
            let options = CleanupOptions::default();
            cleanup
                .cleanup_task_session(&task, &rows, of_task(&project), &options)
                .await?;
            Ok(())
        })
    }

    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<(), Failure> {
        Ok(TaskRemovals::delete_row(self, database, task_id)?)
    }

    fn remove_artifacts(
        &self,
        project_path: Option<&str>,
        task_id: &str,
    ) -> LocalBoxFuture<'static, ()> {
        self.artifacts.remove(project_path, task_id)
    }
}

/// The messages that wait for a task's next agent: `held-messages.ts`.
pub trait HeldForTasks {
    /// `clearHeldMessages`
    fn clear(&self, project_id: &str, task_id: &str);
}

impl HeldForTasks for HeldMessages {
    fn clear(&self, project_id: &str, task_id: &str) {
        Self::clear(self, project_id, task_id);
    }
}

/// `trackEvent` and `trackMilestone`
pub trait TaskCounts {
    fn event(&self, name: &str, props: UmamiProps);

    fn milestone(&self, step: OnboardingMilestone);
}

impl TaskCounts for AppUsageCounts {
    fn event(&self, name: &str, props: UmamiProps) {
        self.analytics.track_event(name, Some(props));
    }

    fn milestone(&self, step: OnboardingMilestone) {
        self.usage.track_milestone(step);
    }
}

/// `src/main/issue-links/`
pub trait IssueLinks {
    /// `readyIssueLinkServers`
    fn servers(&self) -> LocalBoxFuture<'_, IssueLinkServers>;

    /// `resolveIssueLink`
    fn resolve<'a>(
        &'a self,
        text: &'a str,
        project_path: Option<&'a str>,
        own_pull_request_url: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ResolveIssueLinkResult>;
}

impl<Host: IssueLinkHost> IssueLinks for Host {
    fn servers(&self) -> LocalBoxFuture<'_, IssueLinkServers> {
        Box::pin(ready_issue_link_servers(self))
    }

    fn resolve<'a>(
        &'a self,
        text: &'a str,
        project_path: Option<&'a str>,
        own_pull_request_url: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ResolveIssueLinkResult> {
        Box::pin(resolve_issue_link(
            self,
            text,
            project_path,
            own_pull_request_url,
        ))
    }
}

/// `linkPR`, for a pull request the user put on a task.
pub trait LinkedPullRequests {
    /// Looks it up again whenever it was looked up last. The link stays when there is no such pull request.
    fn look_up(&self, project_id: Option<&str>, task_id: &str) -> Work<'static, ()>;
}

impl LinkedPullRequests for PrLinks {
    fn look_up(&self, project_id: Option<&str>, task_id: &str) -> Work<'static, ()> {
        let links = self.clone();
        let options = LinkPrOptions {
            force: true,
            preserve_link_on_not_found: true,
            ..LinkPrOptions::for_task(project_id, task_id, PrLookupCaller::LinkPass)
        };
        Box::pin(async move {
            links.link_pr(options).await?;
            Ok(())
        })
    }
}

/// `reportAddedArtifactDomains`
pub trait AddedArtifacts {
    fn report(&self, before: &[TaskArtifact], after: &[TaskArtifact], source: TaskArtifactSource);
}

impl AddedArtifacts for ArtifactDomainReports {
    fn report(&self, before: &[TaskArtifact], after: &[TaskArtifact], source: TaskArtifactSource) {
        self.report_added(before, after, source);
    }
}

/// `WorktreeManager.renameBranch`, in the line of the project's git work.
pub trait BranchRenames {
    /// Answers the new name. `None` when the branch keeps its own.
    fn rename(
        &self,
        project_path: &str,
        task_id: &str,
        branch_name: &str,
        title: &str,
        label: String,
    ) -> Work<'static, Option<String>>;
}

impl BranchRenames for Worktrees {
    fn rename(
        &self,
        project_path: &str,
        task_id: &str,
        branch_name: &str,
        title: &str,
        label: String,
    ) -> Work<'static, Option<String>> {
        let (worktrees, project_path) = (self.clone(), project_path.to_owned());
        let [task_id, branch_name, title] = [task_id, branch_name, title].map(str::to_owned);
        Box::pin(async move {
            let manager = worktrees.manager(&project_path).await?;
            let options = GitLockOptions {
                label: Some(label),
                ..GitLockOptions::default()
            };
            let renaming = manager.clone();
            let renamed = manager.with_lock(options, move || async move {
                let renamed = renaming.rename_branch(&task_id, &branch_name, &title).await;
                Ok::<_, kangentic_git_worktrees::WorktreeError>(renamed)
            });
            Ok(renamed.await?)
        })
    }
}

/// The main window, while tasks are deleted.
pub trait BulkDeletePage {
    /// Sends `IPC.TASK_BULK_DELETE_PROGRESS`. A window that is closed gets nothing.
    fn progress(&self, progress: &TaskBulkDeleteProgress);
}

/// `undefined` and an empty text are the same to the original's `if`.
pub(crate) fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// Goes on with the work even when nobody waits for its answer any more, as every promise does.
pub(crate) fn detach<Answer: 'static>(
    background: &Rc<dyn crate::app::Background>,
    work: LocalBoxFuture<'static, Answer>,
) -> LocalBoxFuture<'static, Answer> {
    let (sender, answer) = tokio::sync::oneshot::channel();
    background.spawn(Box::pin(async move {
        // Nobody has to wait for the answer.
        let _ = sender.send(work.await);
    }));
    Box::pin(async move {
        match answer.await {
            Ok(answer) => answer,
            // The work went with the app, so there is no answer to come.
            Err(_) => std::future::pending().await,
        }
    })
}
