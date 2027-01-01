//! `task-cleanup.ts`: the end of a task's agent, and of what it leaves: programs, windows, folders, its worktree.

mod background_stops;
mod leftovers;
pub mod outside;
pub mod removed_worktrees;
mod retries;
mod system;

use std::fmt;
use std::rc::Rc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_automations::AbortSignal;
use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_git_core::worktree::worktree_head::WorktreeHead;
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::git::remote_worktree::{
    RemoteWorktreeOwnership, WorktreeOwner, worktree_owner_of,
};
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeRemovalCaller, WorktreeRemovalOptions, WorktreeRemovalProfile,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{Task, TaskUpdateInput};
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_workflows::agent::agent_app::{Background, Settings};

use crate::agents::spawn_failure::thrown;
use crate::app::{Agents, AppState, Failure, HANDLER_STEP, MainWindow, Reports, TaskLocks};
use crate::cleanup::leftover_process_reports::LeftoverProcessReports;
use crate::cleanup::reap_verdict::ReapVerdict;
use crate::cleanup::session_folders::{FolderRemoval, remove_session_folders};
use crate::command_terminals::command_terminal_background_session::BackgroundStops;
use crate::projects::project_repos::ProjectRepos;
use crate::tasks::task_windows::TaskWindows;
use outside::{
    ChurnReads, DesignAgentEnds, DraftRemoval, ReapCaller, RemovableWorktrees, TaskSessions,
    TerminalStops, WorktreePreviews,
};

pub use leftovers::{ProjectLeftoverSweep, ReapOptions};
pub use retries::{DONE_REMOVAL_RETRY_SCHEDULE, DoneRemovalRetries, DoneRetry};
pub use system::AccountStops;

/// The end of tasks. The app has one, and a clone is the same one.
#[derive(Clone)]
pub struct TaskCleanup {
    pub repos: ProjectRepos,
    pub settings: Rc<dyn Settings>,
    pub agents: Rc<dyn Agents>,
    pub accounts: Rc<dyn BackgroundStops>,
    pub disk: SessionDisk,
    pub stop_scripts: Rc<dyn TerminalStops>,
    /// Only in a development build: the original's `__KANGENTIC_DEV__`.
    pub previews: Option<Rc<dyn WorktreePreviews>>,
    pub sessions: Rc<dyn TaskSessions>,
    pub design_agents: Rc<dyn DesignAgentEnds>,
    pub drafts: Rc<dyn DraftRemoval>,
    pub windows: TaskWindows,
    pub main_window: Rc<dyn MainWindow>,
    pub leftovers: Rc<LeftoverProcessReports>,
    pub worktrees: Rc<dyn RemovableWorktrees>,
    pub folders: Rc<dyn FolderRemoval>,
    pub locks: Rc<dyn TaskLocks>,
    pub churn: Rc<dyn ChurnReads>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    pub platform: Platform,
    pub reports: Rc<dyn Reports>,
    pub app: Rc<dyn AppState>,
    pub retries: Rc<DoneRemovalRetries>,
}

/// The project of a task. What is missing is the open one's.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProjectOfTask<'a> {
    pub id: Option<&'a str>,
    pub path: Option<&'a str>,
}

#[derive(Debug, Clone, Default)]
pub struct CleanupOptions {
    /// Calls off the wait for the Stop script.
    pub signal: Option<AbortSignal>,
    /// The task's shell goes on.
    pub keep_shell_panes: bool,
}

/// Who removes the worktree of a finished task, and what is known of it.
#[derive(Debug, Clone, Copy, Default)]
pub struct WorktreeDeletion {
    /// `done_fallback` when it is missing.
    pub caller: Option<WorktreeRemovalCaller>,
    /// A program in it was found and left running.
    pub reap_left_running: bool,
    /// How long the folder has stayed after its task was done.
    pub stayed_for_ms: Option<i64>,
}

fn short(id: &str) -> &str {
    js::first_units(id, 8)
}

/// A text that is missing when it is empty.
fn given(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn with_tasks<Answer>(
    rows: &Rc<dyn ProjectRows>,
    work: impl FnOnce(&TaskRepository<'_>) -> Result<Answer, RepositoryError>,
) -> Result<Answer, RepositoryError> {
    rows.read(|connection, stamps| work(&TaskRepository::new(connection, stamps)))
}

/// Changes the task's row, if it is still there.
fn update_if_there(
    rows: &Rc<dyn ProjectRows>,
    change: TaskUpdateInput,
) -> Result<(), RepositoryError> {
    with_tasks(rows, |tasks| {
        if tasks.get_by_id(&change.id)?.is_some() {
            tasks.update(change)?;
        }
        Ok(())
    })
}

impl TaskCleanup {
    /// `cleanupTaskSession`: ends the task's agent and all that ran with it, and forgets its sessions.
    ///
    /// # Errors
    /// When the task's rows or its Design agent fail. A terminal that is gone already is no failure.
    pub async fn cleanup_task_session(
        &self,
        task: &Task,
        rows: &Rc<dyn ProjectRows>,
        project: ProjectOfTask<'_>,
        options: &CleanupOptions,
    ) -> Result<ReapVerdict, Failure> {
        let project_id = project
            .id
            .map(str::to_owned)
            .or_else(|| self.repos.open.id());
        let project_path = self.path_of(project.path);
        if let Some(session_id) = given(task.session_id.as_deref()) {
            self.end_terminal(session_id).await;
            update_if_there(
                rows,
                TaskUpdateInput {
                    session_id: Some(None),
                    ..TaskUpdateInput::no_change(&task.id)
                },
            )?;
        }
        self.sessions
            .remove_by_task_id(&task.id, options.keep_shell_panes)
            .await;
        self.design_agents
            .end_for(project_id.as_deref(), &task.id)
            .await?;
        self.windows.close(project_id.as_deref(), &task.id);
        let ended = kangentic_automations::stop_script::TerminalStopTask {
            id: task.id.clone(),
            worktree_path: task.worktree_path.clone(),
            title: Some(task.title.clone()),
        };
        let reap = ReapOptions {
            signal: options.signal.clone(),
            ..ReapOptions::of(ReapCaller::TaskCleanup)
        };
        let verdict = self
            .reap_task_leftovers(project_path.as_deref(), &[ended], reap)
            .await;
        if let Some(project_id) = given(project_id.as_deref()) {
            let session_ids = self
                .repos
                .of(Some(project_id))?
                .sessions()
                .list_ids_for_task(&task.id);
            if let Some(project_path) = given(project_path.as_deref()) {
                let (folders, sessions) = (&*self.folders, &*self.sessions);
                remove_session_folders(
                    self.platform,
                    folders,
                    sessions,
                    project_path,
                    &session_ids?,
                )
                .await;
            }
            self.repos
                .of(Some(project_id))?
                .sessions()
                .delete_by_task_id(&task.id)?;
        }
        Ok(verdict)
    }

    /// The project's folder that is meant: the one given, and the open one's without it.
    fn path_of(&self, project_path: Option<&str>) -> Option<String> {
        project_path
            .map(str::to_owned)
            .or_else(|| self.repos.open.path())
    }

    /// The first step that fails is the last. The terminal is gone then, or its row soon is.
    async fn end_terminal(&self, session_id: &str) {
        if self.sessions.kill(session_id).is_ok()
            && self.sessions.await_exit(session_id).await.is_ok()
        {
            // Gone already, as the original has it.
            let _ = self.sessions.remove(session_id);
        }
    }

    /// `readOwnWorktreeHead`: of a worktree that another computer has, only when it is the task's.
    async fn own_head(
        &self,
        project_path: &str,
        worktree_path: &str,
        owner: &WorktreeOwner,
    ) -> WorktreeHead {
        match self
            .worktrees
            .ownership(project_path, worktree_path, owner)
            .await
        {
            Ok(None | Some(RemoteWorktreeOwnership::Ours)) => {
                self.worktrees.head(worktree_path).await
            }
            Ok(Some(_)) => WorktreeHead::default(),
            Err(error) => {
                tracing::warn!(
                    "[CLEANUP] Could not ask the host whose the worktree of task {} is: {error}",
                    short(&owner.id)
                );
                WorktreeHead::default()
            }
        }
    }

    /// `cleanupTaskResources`: [`cleanup_task_session`](Self::cleanup_task_session), and then its worktree, its
    /// branch and its notes go too.
    ///
    /// # Errors
    /// As for that. A worktree that stays is only reported.
    pub async fn cleanup_task_resources(
        &self,
        task: &Task,
        rows: &Rc<dyn ProjectRows>,
        project: ProjectOfTask<'_>,
        options: &CleanupOptions,
    ) -> Result<(), Failure> {
        let verdict = self
            .cleanup_task_session(task, rows, project, options)
            .await?;
        with_tasks(rows, |tasks| {
            if tasks.get_by_id(&task.id)?.is_some() {
                tasks.set_worktree_skip_reason(&task.id, None)?;
            }
            Ok(())
        })?;
        let project_path = self.path_of(project.path);
        let Some(project_path) = given(project_path.as_deref()) else {
            return Ok(());
        };
        if let Err(error) = self.drafts.discard(project_path, &task.id, true).await {
            self.report("annotation_draft_remove", &*error);
            tracing::warn!(
                "[CLEANUP] Failed to remove annotation draft for task {}: {error}",
                short(&task.id)
            );
        }
        if let Some(worktree_path) = given(task.worktree_path.as_deref()) {
            self.churn.wait_for_churn_read(worktree_path).await;
            let owner = worktree_owner_of(task);
            let head = self.own_head(project_path, worktree_path, &owner).await;
            let left_running = verdict.tasks_left_running_in_worktree.contains(&task.id);
            let removal = WorktreeRemovalOptions {
                profile: WorktreeRemovalProfile::Moderate,
                caller: Some(WorktreeRemovalCaller::Cleanup),
                reap_left_running: left_running,
                ..WorktreeRemovalOptions::of(owner)
            };
            let removed = self
                .remove_with_branch(task, project_path, worktree_path, &removal)
                .await;
            let removed = removed.unwrap_or_else(|error| {
                self.report("worktree_cleanup", thrown(&error));
                tracing::error!(
                    "[WORKTREE] Failed to clean up worktree for task {}: {error}",
                    short(&task.id)
                );
                false
            });
            if removed {
                update_if_there(
                    rows,
                    TaskUpdateInput {
                        worktree_path: Some(None),
                        branch_name: Some(None),
                        resolved_base_branch: Some(None),
                        head_sha: head.sha.filter(|sha| !sha.is_empty()).map(Some),
                        ..TaskUpdateInput::no_change(&task.id)
                    },
                )?;
            }
        }
        if self.worktrees.is_on_host(project_path) {
            with_tasks(rows, |tasks| {
                let row = tasks.get_by_id(&task.id)?;
                if row.is_some_and(|row| row.worktree_path.is_none()) {
                    tasks.clear_worktree_folder(&task.id)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Whether the worktree is gone. Its branch goes with it where the settings say so.
    async fn remove_with_branch(
        &self,
        task: &Task,
        project_path: &str,
        worktree_path: &str,
        removal: &WorktreeRemovalOptions,
    ) -> Result<bool, WorktreeError> {
        let remover = self.worktrees.remover(project_path).await?;
        self.worktrees
            .prepare(worktree_path, WorktreeRemovalProfile::Moderate)
            .await;
        let label = format!("cleanup-worktree:{}", short(&task.id));
        let _held = self
            .worktrees
            .lock_in_background(project_path, label)
            .await?;
        let removed = remover.remove(worktree_path, removal).await?;
        if removed
            && let Some(branch_name) = given(task.branch_name.as_deref())
            && self.settings.effective(project_path).git.auto_cleanup
        {
            // Git forgets the folder later too, so the original swallows this.
            let _ = remover.prune().await;
            remover.remove_branch(branch_name).await;
        }
        Ok(removed)
    }

    /// `deleteTaskWorktree`: whether the worktree of a finished task is gone. Its branch stays.
    ///
    /// # Errors
    /// When the task's row cannot be changed, which it cannot when it is gone. A worktree that stays is only
    /// reported.
    pub async fn delete_task_worktree(
        &self,
        task: &Task,
        rows: &Rc<dyn ProjectRows>,
        project_path: Option<&str>,
        deletion: WorktreeDeletion,
    ) -> Result<bool, Failure> {
        let project_path = self.path_of(project_path);
        let (Some(worktree_path), Some(project_path)) = (
            given(task.worktree_path.as_deref()),
            given(project_path.as_deref()),
        ) else {
            return Ok(false);
        };
        let owner = worktree_owner_of(task);
        let head = self.own_head(project_path, worktree_path, &owner).await;
        let branch = head.branch.filter(|branch| !branch.is_empty());
        if branch.is_some() && branch != task.branch_name {
            update_if_there(
                rows,
                TaskUpdateInput {
                    branch_name: Some(branch),
                    ..TaskUpdateInput::no_change(&task.id)
                },
            )?;
        }
        self.churn.wait_for_churn_read(worktree_path).await;
        let deleting =
            self.move_aside_or_remove(task, project_path, worktree_path, owner, deletion);
        let end = deleting.await.unwrap_or_else(|error| {
            self.report("done_worktree_delete", thrown(&error));
            tracing::error!(
                "[WORKTREE] Failed to delete worktree for task {}: {error}",
                short(&task.id)
            );
            WorktreeEnd::Stayed
        });
        if end != WorktreeEnd::Stayed {
            let change = TaskUpdateInput {
                worktree_path: Some(None),
                head_sha: head.sha.filter(|sha| !sha.is_empty()).map(Some),
                ..TaskUpdateInput::no_change(&task.id)
            };
            with_tasks(rows, |tasks| tasks.update(change).map(drop))?;
        }
        if end == WorktreeEnd::MovedAside {
            self.worktrees.schedule_deletion(project_path);
        }
        Ok(end != WorktreeEnd::Stayed)
    }

    async fn move_aside_or_remove(
        &self,
        task: &Task,
        project_path: &str,
        worktree_path: &str,
        owner: WorktreeOwner,
        deletion: WorktreeDeletion,
    ) -> Result<WorktreeEnd, WorktreeError> {
        let remover = self.worktrees.remover(project_path).await?;
        self.worktrees.wait_for_creation(worktree_path).await;
        let label = format!("remove-worktree:{}", short(&task.id));
        let removal = WorktreeRemovalOptions::of(owner);
        let held = self
            .worktrees
            .lock_in_background(project_path, label.clone())
            .await?;
        if remover.move_aside(worktree_path, &removal).await? {
            return Ok(WorktreeEnd::MovedAside);
        }
        drop(held);
        self.worktrees
            .prepare(worktree_path, WorktreeRemovalProfile::Moderate)
            .await;
        let removal = WorktreeRemovalOptions {
            profile: WorktreeRemovalProfile::Moderate,
            caller: Some(
                deletion
                    .caller
                    .unwrap_or(WorktreeRemovalCaller::DoneFallback),
            ),
            reap_left_running: deletion.reap_left_running,
            stayed_for_ms: deletion.stayed_for_ms,
            ..removal
        };
        let _held = self
            .worktrees
            .lock_in_background(project_path, label)
            .await?;
        Ok(if remover.remove(worktree_path, &removal).await? {
            WorktreeEnd::Removed
        } else {
            WorktreeEnd::Stayed
        })
    }

    /// Reports a step that failed and did not stop the rest.
    fn report(&self, step: &'static str, error: &(dyn std::error::Error + 'static)) {
        let tags = [("area", "task_cleanup"), ("step", step)];
        self.reports.report(HANDLER_STEP, error, &tags, &[]);
    }
}

/// What became of a finished task's worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorktreeEnd {
    /// Off its path. The copy is still to be deleted.
    MovedAside,
    Removed,
    Stayed,
}

impl fmt::Debug for TaskCleanup {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskCleanup")
            .finish_non_exhaustive()
    }
}
