//! What follows when an agent deletes a task.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::git::git_queue::GitQueuePriority;
use kangentic_git_worktrees::git::remote_worktree::worktree_owner_of;
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeRemovalCaller, WorktreeRemovalOptions, WorktreeRemovalProfile,
};
use kangentic_ipc_task_lifecycle::cleanup::session_folders::remove_session_folders;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::{ReapCaller, WorktreeRemover};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::{ReapOptions, TaskCleanup};
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::{
    Held, LockRequest, TaskWorktrees,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_domain::js;
use kangentic_shared_types::Task;
use kangentic_shared_types::ipc::TASK_DELETED_BY_AGENT;

use super::landed::app_failed;
use super::{ContextError, ProjectContext, started};

type Step<'a, Answer> = LocalBoxFuture<'a, Result<Answer, ContextError>>;

/// The end of a deleted task, step by step. A step that fails is the last one, unless it says otherwise.
pub trait TaskEnds {
    /// `sessionManager.kill`
    ///
    /// # Errors
    /// When it is dead already. Then nobody waits for it.
    fn kill(&self, session_id: &str) -> Result<(), ContextError>;

    /// `sessionManager.awaitExit`. It looks the session up when it is called, or when it is first polled.
    fn await_exit(&self, session_id: &str) -> Step<'static, ()>;

    /// `sessionManager.remove`
    ///
    /// # Errors
    /// When it is gone already, which nobody minds.
    fn remove(&self, session_id: &str) -> Result<(), ContextError>;

    /// `sessionManager.removeByTaskId`: ends every terminal of the task. It answers once their processes are gone,
    /// those of a start that is still under way too.
    fn remove_by_task(&self, task_id: &str) -> Step<'static, ()>;

    /// `endDesignAgentFor`
    fn end_design_agent(&self, project_id: &str, task_id: &str) -> Step<'static, ()>;

    /// `closeTaskWindows`
    ///
    /// # Errors
    /// When they do not close.
    fn close_windows(&self, project_id: &str, task_id: &str) -> Result<(), ContextError>;

    /// `reapTaskLeftovers` with the caller `mcp_delete`: whether a program still runs in the task's worktree.
    fn reap<'a>(&'a self, project_path: &'a str, task: &'a TerminalStopTask) -> Step<'a, bool>;

    /// `removeSessionFolders`
    fn remove_session_folders<'a>(
        &'a self,
        project_path: &'a str,
        session_ids: &'a [String],
    ) -> Step<'a, ()>;

    /// `waitForChurnRead`
    fn wait_for_churn_read<'a>(&'a self, worktree_path: &'a str) -> Step<'a, ()>;

    /// `prepareWorktreeForRemoval(worktreePath, 'thorough')`
    fn prepare<'a>(&'a self, worktree_path: &'a str) -> Step<'a, ()>;

    /// `new WorktreeManager(projectPath).withLock`, in line with what the user waits for. The turn ends when the
    /// answer is dropped.
    fn lock_git<'a>(
        &'a self,
        project_path: &'a str,
        label: String,
    ) -> Step<'a, Box<dyn WorktreeEnds>>;
}

/// The project's worktrees, while nobody else runs git there.
pub trait WorktreeEnds {
    /// `removeWorktree`: whether it is gone.
    fn remove<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Step<'a, bool>;

    /// `pruneWorktrees`
    fn prune(&self) -> Step<'_, ()>;

    /// `removeBranch`
    fn remove_branch<'a>(&'a self, branch_name: &'a str) -> Step<'a, ()>;
}

/// An empty value of a row is no value.
fn filled(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|value| !value.is_empty())
}

impl ProjectContext {
    /// `onTaskDeleted`. The task's terminals are told to end before it answers, and the rest follows in the
    /// background.
    pub fn task_deleted(&self, task: &Task, session_ids: &[String]) {
        let ends = self.app.task_ends.clone();
        let mut exited = None;
        // The wait begins between the end and the removal. One for a row that is gone would answer at once, and a
        // young agent may still be on its way out.
        if let Some(session_id) = filled(task.session_id.as_ref())
            && ends.kill(session_id).is_ok()
        {
            exited = Some(started(ends.await_exit(session_id)));
            // It may be gone already.
            let _ = ends.remove(session_id);
        }
        let all_exited = started(ends.remove_by_task(&task.id));
        let (context, row, session_ids) = (self.clone(), task.clone(), session_ids.to_vec());
        self.app.background.spawn(Box::pin(async move {
            let cleaned = async {
                if let Some(exited) = exited {
                    exited.await?;
                }
                all_exited.await?;
                context.clean_up_deleted(&*ends, &row, &session_ids).await
            };
            if let Err(error) = cleaned.await {
                let short_id = js::first_units(&row.id, 8);
                tracing::error!("[mcp-http delete] Cleanup failed for task {short_id}: {error}");
            }
        }));
        self.push(TASK_DELETED_BY_AGENT, &[&task.id, &task.title]);
        self.board_changed(BoardChange::TaskDeleted, vec![task.id.clone()]);
    }

    async fn clean_up_deleted(
        &self,
        ends: &dyn TaskEnds,
        task: &Task,
        session_ids: &[String],
    ) -> Result<(), ContextError> {
        let (project_id, project_path) = (&*self.project_id, &*self.project_path);
        // It runs under an id of its own, so the removal by the task's id did not reach it.
        ends.end_design_agent(project_id, &task.id).await?;
        ends.close_windows(project_id, &task.id)?;
        // A task without a worktree too: its dev server outlives it just the same.
        let ended = TerminalStopTask {
            id: task.id.clone(),
            worktree_path: task.worktree_path.clone(),
            title: Some(task.title.clone()),
        };
        let left_running = ends.reap(project_path, &ended).await?;
        ends.remove_session_folders(project_path, session_ids)
            .await?;
        let Some(worktree_path) = filled(task.worktree_path.as_ref()) else {
            return Ok(());
        };
        ends.wait_for_churn_read(worktree_path).await?;
        // Before its turn at git: it waits for a creation that still sets this folder up.
        ends.prepare(worktree_path).await?;
        let label = format!("mcp-worktree:{}", js::first_units(&task.id, 8));
        let git = ends.lock_git(project_path, label).await?;
        let options = WorktreeRemovalOptions {
            caller: Some(WorktreeRemovalCaller::McpDelete),
            reap_left_running: left_running,
            ..WorktreeRemovalOptions::of(worktree_owner_of(task))
        };
        if git.remove(worktree_path, &options).await?
            && let Some(branch) = filled(task.branch_name.as_ref())
            && self.settings().git.auto_cleanup
        {
            // The branch can go without it.
            let _ = git.prune().await;
            git.remove_branch(branch).await?;
        }
        Ok(())
    }
}

/// The same clean-up the app does after its own deletes, step by step.
#[derive(Clone)]
pub struct AppTaskEnds {
    pub cleanup: Rc<TaskCleanup>,
    pub worktrees: Worktrees,
}

impl TaskEnds for AppTaskEnds {
    fn kill(&self, session_id: &str) -> Result<(), ContextError> {
        self.cleanup.sessions.kill(session_id).map_err(app_failed)
    }

    fn await_exit(&self, session_id: &str) -> Step<'static, ()> {
        let exited = self.cleanup.sessions.await_exit(session_id);
        Box::pin(async move { exited.await.map_err(app_failed) })
    }

    fn remove(&self, session_id: &str) -> Result<(), ContextError> {
        self.cleanup.sessions.remove(session_id).map_err(app_failed)
    }

    fn remove_by_task(&self, task_id: &str) -> Step<'static, ()> {
        let removed = self.cleanup.sessions.remove_by_task_id(task_id, false);
        Box::pin(async move {
            removed.await;
            Ok(())
        })
    }

    fn end_design_agent(&self, project_id: &str, task_id: &str) -> Step<'static, ()> {
        let ended = self
            .cleanup
            .design_agents
            .end_for(Some(project_id), task_id);
        Box::pin(async move { ended.await.map_err(ContextError::App) })
    }

    fn close_windows(&self, project_id: &str, task_id: &str) -> Result<(), ContextError> {
        self.cleanup.windows.close(Some(project_id), task_id);
        Ok(())
    }

    fn reap<'a>(&'a self, project_path: &'a str, task: &'a TerminalStopTask) -> Step<'a, bool> {
        Box::pin(async move {
            let options = ReapOptions::of(ReapCaller::McpDelete);
            let tasks = std::slice::from_ref(task);
            let reaping = self
                .cleanup
                .reap_task_leftovers(Some(project_path), tasks, options);
            Ok(reaping
                .await
                .tasks_left_running_in_worktree
                .contains(&task.id))
        })
    }

    fn remove_session_folders<'a>(
        &'a self,
        project_path: &'a str,
        session_ids: &'a [String],
    ) -> Step<'a, ()> {
        Box::pin(async move {
            let TaskCleanup {
                platform,
                folders,
                sessions,
                ..
            } = &*self.cleanup;
            remove_session_folders(
                *platform,
                &**folders,
                &**sessions,
                project_path,
                session_ids,
            )
            .await;
            Ok(())
        })
    }

    fn wait_for_churn_read<'a>(&'a self, worktree_path: &'a str) -> Step<'a, ()> {
        Box::pin(async move {
            self.cleanup.churn.wait_for_churn_read(worktree_path).await;
            Ok(())
        })
    }

    fn prepare<'a>(&'a self, worktree_path: &'a str) -> Step<'a, ()> {
        Box::pin(async move {
            let profile = WorktreeRemovalProfile::Thorough;
            let worktrees = &self.worktrees;
            worktrees
                .prepare_worktree_for_removal(worktree_path, profile, None)
                .await;
            Ok(())
        })
    }

    fn lock_git<'a>(
        &'a self,
        project_path: &'a str,
        label: String,
    ) -> Step<'a, Box<dyn WorktreeEnds>> {
        Box::pin(async move {
            let remover = self.cleanup.worktrees.remover(project_path).await;
            let remover = remover.map_err(app_failed)?;
            let request = LockRequest {
                priority: GitQueuePriority::User,
                label,
                on_wait_progress: None,
            };
            let turn = TaskWorktrees::lock(&self.worktrees, project_path, request).await;
            let held = turn.map_err(app_failed)?;
            Ok(Box::new(LockedWorktrees {
                remover,
                _held: held,
            }) as Box<dyn WorktreeEnds>)
        })
    }
}

struct LockedWorktrees {
    remover: Rc<dyn WorktreeRemover>,
    _held: Held,
}

impl WorktreeEnds for LockedWorktrees {
    fn remove<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Step<'a, bool> {
        let removing = self.remover.remove(worktree_path, options);
        Box::pin(async move { removing.await.map_err(app_failed) })
    }

    fn prune(&self) -> Step<'_, ()> {
        let pruning = self.remover.prune();
        Box::pin(async move { pruning.await.map_err(app_failed) })
    }

    fn remove_branch<'a>(&'a self, branch_name: &'a str) -> Step<'a, ()> {
        Box::pin(async move {
            self.remover.remove_branch(branch_name).await;
            Ok(())
        })
    }
}
