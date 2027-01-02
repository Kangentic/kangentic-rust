//! A project goes: `PROJECT_DELETE`, `cleanupProject` and `pruneStaleWorktreeProjects`.

use std::collections::HashSet;
use std::fmt;
use std::time::Duration;

use indexmap::IndexSet;
use kangentic_agent_launch::git_exclude::FileTracking;
use kangentic_git_core::process::git_checks::is_kangentic_worktree;
use kangentic_git_worktrees::disk::DiskError;
use kangentic_git_worktrees::git::remote_worktree::worktree_owner_of;
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeRemovalCaller, WorktreeRemovalOptions,
};
use kangentic_ipc_task_lifecycle::projects::project_folder_removal::ProjectFolderRemoval;
use kangentic_ipc_task_lifecycle::projects::project_list_changed::notify_project_list_changed;
use kangentic_ipc_task_lifecycle::projects::project_setup::remove_local_ignores;
use kangentic_shared_domain::js;
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_types::{Project, ProjectDeleteResult, ProjectFolderLeft, Task};
use tokio_util::sync::CancellationToken;

use super::{ProjectMessages, ProjectParts, ProjectWorktreeRemoval, host_of};
use crate::app::{Failure, HANDLER_STEP, all_ended, filled};

const CLAUDE_FOLDER_REMOVAL_BUDGET: Duration = Duration::from_secs(2);

/// `RemoveProjectFolder`: what is left to do once the project's row is gone.
pub struct FolderRemoval {
    messages: ProjectMessages,
    /// `None` when the project keeps no folder of its own there.
    removal: Option<ProjectFolderRemoval>,
}

impl FolderRemoval {
    /// Removes the project's `.kangentic`. The answer is the folder it had to leave.
    pub async fn run(self, signal: Option<&CancellationToken>) -> Option<ProjectFolderLeft> {
        let remover = &self.messages.parts.remover;
        remover.remove(&self.removal?, signal).await
    }
}

impl fmt::Debug for FolderRemoval {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FolderRemoval")
            .field("removal", &self.removal)
            .finish_non_exhaustive()
    }
}

/// The tasks of a project that goes.
#[derive(Default)]
struct ProjectTasks {
    live: Vec<Task>,
    archived: Vec<Task>,
    /// Whether these are all there are.
    are_read: bool,
}

impl ProjectTasks {
    fn all(&self) -> impl Iterator<Item = &Task> {
        self.live.iter().chain(&self.archived)
    }
}

impl ProjectParts {
    fn report_delete(&self, error: &Failure, step: &'static str) {
        let tags = [("area", "projects"), ("step", step)];
        self.reports.report(HANDLER_STEP, &**error, &tags, &[]);
    }

    /// Ends every session of these tasks, and waits for them.
    async fn remove_sessions_of(
        &self,
        task_ids: impl Iterator<Item = &str>,
    ) -> Result<(), Failure> {
        let removals = task_ids.map(|task_id| self.sessions.remove_of_task(task_id));
        all_ended(&*self.background, removals.collect()).await
    }

    /// `closeUnlistedTaskWindows`: ends the tasks that have a session, for want of a list of them.
    async fn close_unlisted(&self, project_id: &str) -> Result<(), Failure> {
        let sessions = self.sessions.list();
        let of_tasks = sessions.iter().filter(|session| {
            session.project_id == project_id
                && session.transient != Some(true)
                && !session.task_id.is_empty()
        });
        let task_ids: IndexSet<&str> = of_tasks.map(|session| session.task_id.as_str()).collect();
        self.remove_sessions_of(task_ids.into_iter()).await?;
        self.windows.close_of_project(project_id);
        Ok(())
    }

    /// Every process of the app lets go of the project's database, because Windows keeps a file that is open.
    async fn close_database(&self, project_id: &str) -> Result<(), Failure> {
        self.deleted.close_index(project_id).await?;
        self.sessions.close_in_host(project_id).await?;
        self.deleted.close_database(project_id);
        Ok(())
    }

    /// A file that stays is only a file too many. The log says why it did, which the original does not.
    fn remove_database_files(&self, project_id: &str) {
        let database = self.deleted.database_path(project_id);
        for file in [
            database.clone(),
            format!("{database}-wal"),
            format!("{database}-shm"),
        ] {
            if let Err(error) = self.files.remove_file(&file)
                && !is_not_found(&error)
            {
                tracing::warn!("[PROJECT_DELETE] Could not remove {file}: {error}");
            }
        }
    }

    fn take_out_of_app(&self, project_id: &str, project_path: &str) {
        self.git.clear_queue(project_path);
        if self.shown.id().as_deref() == Some(project_id) {
            self.shown.close();
            self.work.reconcile_embed_worker();
        }
        self.work.forget_that_it_was_opened(project_id);
        self.work.forget_command_terminal_restore(project_id);
    }

    fn read_tasks(&self, project_id: &str) -> ProjectTasks {
        let mut read = ProjectTasks::default();
        let reading = |read: &mut ProjectTasks| {
            let repos = self.repos.of(Some(project_id))?;
            read.live = repos.tasks().list(None)?;
            read.archived = repos.tasks().list_archived()?;
            Ok::<_, Failure>(())
        };
        match reading(&mut read) {
            Ok(()) => read.are_read = true,
            Err(error) => {
                self.report_delete(&error, "delete_tasks_read");
                tracing::error!("[PROJECT_DELETE] Failed to read tasks: {error}");
            }
        }
        read
    }

    /// Ends the sessions of the tasks, first those their rows name.
    async fn end_sessions(&self, tasks: &[Task]) -> Result<(), Failure> {
        let named = || {
            tasks
                .iter()
                .filter_map(|task| filled(task.session_id.as_deref()))
        };
        let mut exits = Vec::new();
        for session_id in named() {
            // One that failed is ended again below, where a failure counts.
            if self.sessions.kill(session_id).is_ok() {
                exits.push(self.sessions.await_exit(session_id));
            }
        }
        all_ended(&*self.background, exits).await?;
        for session_id in named() {
            // They are removed again right below, where a failure counts.
            let _ = self.sessions.remove(session_id);
        }
        self.remove_sessions_of(tasks.iter().map(|task| task.id.as_str()))
            .await
    }

    /// Takes the worktrees of the tasks out of the repository.
    async fn remove_worktrees(
        &self,
        project_path: &str,
        tasks: &[Task],
        left_running: &HashSet<String>,
    ) -> Result<(), Failure> {
        if !self.git.is_git_repo(project_path).await {
            return Ok(());
        }
        for task in tasks {
            let Some(worktree_path) = filled(task.worktree_path.as_deref()) else {
                continue;
            };
            if !self.files.exists(worktree_path) {
                continue;
            }
            let removal = ProjectWorktreeRemoval {
                project_path: project_path.to_owned(),
                worktree_path: worktree_path.to_owned(),
                options: WorktreeRemovalOptions {
                    caller: Some(WorktreeRemovalCaller::ProjectDelete),
                    reap_left_running: left_running.contains(&task.id),
                    ..WorktreeRemovalOptions::of(worktree_owner_of(task))
                },
            };
            if let Err(error) = self.git.remove_worktree(removal).await {
                self.report_delete(&error, "worktree_detach");
                tracing::error!(
                    "[PROJECT_DELETE] Failed to detach worktree for task {}: {error}",
                    js::first_units(&task.id, 8)
                );
            }
        }
        self.git.discard_spares(project_path).await
    }

    /// The folders in `.kangentic/worktrees`, and whether they are all there are.
    fn worktree_folders(&self, project_path: &str) -> (Vec<String>, bool) {
        let worktrees = self
            .platform
            .join(&[project_path, ".kangentic", "worktrees"]);
        if !self.files.exists(&worktrees) {
            return (Vec::new(), true);
        }
        match self.files.names_in(&worktrees) {
            Ok(names) => {
                let folder = |name: &String| self.platform.join(&[&worktrees, name]);
                (names.iter().map(folder).collect(), true)
            }
            // Unlike `is_not_found`, this tells a file in the folder's place from a folder that is not there.
            Err(error) if DiskError::new(&error, "scandir", &worktrees).code() == "ENOENT" => {
                (Vec::new(), true)
            }
            Err(error) => {
                let error = Failure::from(error);
                self.report_delete(&error, "delete_links_unreadable");
                tracing::error!(
                    "[PROJECT_DELETE] Could not list {worktrees}, so a link in it may not be cleared first: {error}"
                );
                (Vec::new(), false)
            }
        }
    }

    /// Removes `.claude` when the app made all that is in it. One that stays harms nobody.
    async fn remove_claude_folder(&self, project_path: &str) {
        let folder = self.platform.join(&[project_path, ".claude"]);
        let names = self.files.names_in(&folder);
        if names.is_ok_and(|names| names.iter().all(|name| name == "settings.local.json")) {
            let options = RemoveWithRetryOptions::within(CLAUDE_FOLDER_REMOVAL_BUDGET);
            // One that stays harms nobody.
            let _ = self.git.remove_folder(&folder, &options).await;
        }
    }

    /// Removes what the app wrote into the project itself.
    async fn remove_own_files(&self, project_path: &str) {
        // Lines that stay hide only files of the app from git.
        let _ = remove_local_ignores(&*self.files, self.platform, project_path);
        let team_file = self.platform.join(&[project_path, "kangentic.json"]);
        if self.files.exists(&team_file)
            && self.git.tracking(project_path, "kangentic.json").await == FileTracking::Untracked
        {
            // One that is in use stays in the project.
            let _ = self.files.remove_file(&team_file);
        }
        let local_file = self.platform.join(&[project_path, "kangentic.local.json"]);
        // Most projects have none. One that is in use stays.
        let _ = self.files.remove_file(&local_file);
    }
}

impl ProjectMessages {
    /// `PROJECT_DELETE`. Two that overlap are one deletion, and both get its answer.
    ///
    /// # Errors
    /// When the projects cannot be read or written, or something of the project does not end.
    pub async fn delete(&self, project_id: &str) -> Result<ProjectDeleteResult, Failure> {
        self.delete_and_tell(project_id, || ()).await
    }

    /// As [`delete`](Self::delete). `on_row_deleted` runs once the project is out of the list, which the removal of its
    /// folder can outlast by 30 seconds. It does not run when the project is already being deleted.
    ///
    /// # Errors
    /// As `delete`.
    pub async fn delete_and_tell(
        &self,
        project_id: &str,
        on_row_deleted: impl FnOnce() + 'static,
    ) -> Result<ProjectDeleteResult, Failure> {
        let (messages, id) = (self.clone(), project_id.to_owned());
        let deletion = async move { messages.run_delete(&id, on_row_deleted).await };
        self.parts.deletions.once(project_id, deletion).await
    }

    /// `runProjectDelete`
    async fn run_delete(
        &self,
        project_id: &str,
        on_row_deleted: impl FnOnce(),
    ) -> Result<ProjectDeleteResult, Failure> {
        let parts = &self.parts;
        let Some(project) = parts.rows.get(project_id)? else {
            parts.rows.delete(project_id)?;
            return Ok(ProjectDeleteResult { folder_left: None });
        };
        let deleting = async |signal: CancellationToken| {
            let removal = self.clean_up(&project.id, &project.path).await?;
            parts.rows.delete(&project.id)?;
            on_row_deleted();
            let folder_left = match removal.run(Some(&signal)).await {
                Some(left) => Some(left),
                None => self.remove_shell_folder(&project).await,
            };
            Ok(ProjectDeleteResult { folder_left })
        };
        parts.deletions.track(&project.path, deleting).await
    }

    /// Removes the folder that stands here for one on a host.
    async fn remove_shell_folder(&self, project: &Project) -> Option<ProjectFolderLeft> {
        host_of(project)?;
        let removal = self
            .parts
            .hosts
            .as_ref()?
            .remove_shell_folder(&project.path)?;
        match removal.await {
            Ok(left) => left,
            Err(error) => {
                let tags = [("area", "projects"), ("step", "shell_folder_remove")];
                let reports = &self.parts.sent_reports;
                Some(ProjectFolderLeft {
                    reported: reports.report_and_tell(HANDLER_STEP, &error, &tags, &[]),
                    path: project.path.clone(),
                    blocked_path: None,
                })
            }
        }
    }

    /// `cleanupProject`: ends all that runs in the project, and removes what the app keeps of it. Its row and its
    /// `.kangentic` are still there afterwards.
    ///
    /// # Errors
    /// When something that has to end first does not.
    pub async fn clean_up(
        &self,
        project_id: &str,
        project_path: &str,
    ) -> Result<FolderRemoval, Failure> {
        let parts = &self.parts;
        let removal_of = |removal| FolderRemoval {
            messages: self.clone(),
            removal,
        };
        if parts.shown.id().as_deref() == Some(project_id) {
            parts.work.detach_board_config();
        }
        parts.pull_requests.stop(project_id);
        parts.work.stop_fetches(project_id);
        parts.work.stop_retrieval(project_id);
        parts.expired.clear(project_id);
        if let Err(error) = parts.deleted.detach_from_workflows(project_id) {
            parts.report_delete(&error, "workflow_detach");
            tracing::error!(
                "[PROJECT_DELETE] Failed to detach the project from its workflows: {error}"
            );
        }
        if !parts.files.exists(project_path) {
            tracing::warn!(
                "[PROJECT_DELETE] Project path does not exist: {project_path} -- skipping filesystem cleanup"
            );
            parts.work.end_workflow_agents(project_id).await;
            parts.work.end_design_agents(project_id).await?;
            parts.close_unlisted(project_id).await?;
            parts.close_database(project_id).await?;
            parts.remove_database_files(project_id);
            parts.take_out_of_app(project_id, project_path);
            return Ok(removal_of(None));
        }

        let tasks = parts.read_tasks(project_id);
        parts.end_sessions(&tasks.live).await?;
        parts.work.end_design_agents(project_id).await?;
        for task in tasks.all() {
            parts.windows.close(Some(project_id), &task.id);
        }
        if !tasks.are_read {
            parts.close_unlisted(project_id).await?;
        }
        parts.work.end_workflow_agents(project_id).await;
        let all: Vec<Task> = tasks.all().cloned().collect();
        let left_running = parts.deleted.end_leftovers(project_path, &all).await?;
        parts
            .remove_worktrees(project_path, &tasks.live, &left_running)
            .await?;

        let (worktree_paths, worktree_paths_listed) = parts.worktree_folders(project_path);
        parts.agents.remove_hooks(project_path)?;
        for folder in &worktree_paths {
            parts.agents.remove_hooks(folder)?;
        }
        parts.remove_claude_folder(project_path).await;
        parts.close_database(project_id).await?;
        let is_worktree = parts.git.is_inside_worktree(project_path).await;
        if !is_worktree {
            parts.remove_own_files(project_path).await;
        }
        parts.remove_database_files(project_id);
        parts.take_out_of_app(project_id, project_path);
        tracing::info!("[PROJECT_DELETE] Cleaned up project at {project_path}");
        Ok(removal_of((!is_worktree).then(|| ProjectFolderRemoval {
            project_path: project_path.to_owned(),
            worktree_paths,
            worktree_paths_listed,
            reap_left_running: !left_running.is_empty(),
        })))
    }

    /// `deleteProjectFromIndex`
    ///
    /// # Errors
    /// When the projects cannot be written.
    pub fn delete_from_index(&self, project_id: &str) -> Result<(), Failure> {
        Ok(self.parts.rows.delete(project_id)?)
    }

    /// `pruneStaleWorktreeProjects`: a preview makes a project of a worktree, and nobody deletes it.
    ///
    /// # Errors
    /// When the projects cannot be read or written, or a database stays open.
    pub async fn prune_stale_worktrees(&self) -> Result<(), Failure> {
        let parts = &self.parts;
        let mut has_pruned = false;
        for project in parts.rows.list()? {
            if !is_kangentic_worktree(&project.path) {
                continue;
            }
            tracing::info!(
                "[PRUNE] Removing ephemeral preview project: {} ({})",
                project.name,
                project.path
            );
            parts.close_database(&project.id).await?;
            parts.remove_database_files(&project.id);
            parts.rows.delete(&project.id)?;
            has_pruned = true;
        }
        if has_pruned {
            notify_project_list_changed(&*parts.window);
        }
        Ok(())
    }
}
