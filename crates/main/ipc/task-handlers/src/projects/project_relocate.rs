//! `project-relocate.ts`: a project's folder gets another place, by moving it or by pointing at where it is now.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::paths::replace_path_prefix;
use kangentic_config::databases::Databases;
use kangentic_db_repositories::{
    AttachmentRepository, BacklogAttachmentRepository, SessionRepository, TaskRepository,
};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::diff::diff_watcher::DiffWatcher;
use kangentic_git_core::process::git_command_error::is_xcode_license_refusal;
use kangentic_git_core::process::git_spawn::GitSpawnOptions;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::disk::WorktreeDisk;
use kangentic_git_worktrees::removal::project_ownership::ProjectDatabase;
use kangentic_ipc_task_lifecycle::projects::hide_project::ProjectWork;
use kangentic_ipc_task_lifecycle::projects::project_folder_removal::ProjectDeletions;
use kangentic_ipc_task_lifecycle::worktrees::spare_worktrees::SpareSweeps;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::{is_design_agent_session, is_live_session_status};
use kangentic_shared_types::{
    Number, Project, ProjectMoveProgress, ProjectMoveProgressPhase, ProjectRelocateMode,
    ProjectRelocateOptions, ProjectRelocateResult, ProjectRelocateWarning, Session, SuspendedBy,
};
use serde_json::json;

use crate::app::{
    Background, Failure, HANDLER_STEP, MainWindow, OpenProject, ProjectRepos, Reports,
    SessionManager, TaskSessions, all_ended,
};
use crate::projects::directory_move::{CopyProgress, DirectoryMover, MovedBy, blocking};
use crate::sessions::session_resume_controllers::ResumesInFlight;

const WORKTREE_REPAIR_TIMEOUT: Duration = Duration::from_secs(30);

/// The project's folder, its git and its worktrees.
#[async_trait(?Send)]
pub trait RelocatedFolders {
    async fn exists(&self, path: &str) -> bool;

    async fn is_folder(&self, path: &str) -> bool;

    /// `settleProjectDeletion`
    async fn settle_deletion(&self, project_path: &str);

    /// `diffWatcher.releaseUnder`
    fn release_diffs_under(&self, folder: &str);

    /// `stopRemovedWorktreeDeletion`
    async fn stop_worktree_deletion(&self, project_path: &str);

    /// `spareWorktrees.stop`
    async fn stop_spares(&self, project_path: &str);

    /// `moveDirectory`
    async fn move_folder(
        &self,
        from: &str,
        to: &str,
        on_copy_progress: &dyn Fn(CopyProgress),
    ) -> Result<MovedBy, Failure>;

    /// `removeDirectoryTree`
    async fn remove_folder(&self, folder: &str) -> Result<(), Failure>;

    /// `isGitRepo`
    async fn is_git_repo(&self, project_path: &str) -> bool;

    /// `git worktree repair`
    async fn repair_worktrees(
        &self,
        project_path: &str,
        worktrees: &[String],
    ) -> Result<(), Failure>;

    /// `discardProjectSpares`
    async fn discard_spares(&self, project_id: &str, project_path: &str) -> Result<(), Failure>;

    /// `WorktreeManager.clearQueue`
    fn clear_git_queue(&self, project_path: &str);
}

/// The real [`RelocatedFolders`].
#[derive(Clone)]
pub struct AppRelocatedFolders {
    pub disk: Arc<dyn WorktreeDisk>,
    pub mover: DirectoryMover,
    pub deletions: ProjectDeletions,
    pub diffs: DiffWatcher,
    pub worktrees: Worktrees,
    pub spares: SpareSweeps,
    pub databases: Arc<Databases>,
}

#[async_trait(?Send)]
impl RelocatedFolders for AppRelocatedFolders {
    async fn exists(&self, path: &str) -> bool {
        let (disk, path) = (Arc::clone(&self.disk), path.to_owned());
        blocking(move || disk.stat(&path).is_ok()).await
    }

    async fn is_folder(&self, path: &str) -> bool {
        let (disk, path) = (Arc::clone(&self.disk), path.to_owned());
        let stat = blocking(move || disk.stat(&path)).await;
        stat.is_ok_and(|stat| stat.kind == EntryKind::Directory)
    }

    async fn settle_deletion(&self, project_path: &str) {
        self.deletions.settle(project_path).await;
    }

    fn release_diffs_under(&self, folder: &str) {
        self.diffs.release_under(folder);
    }

    async fn stop_worktree_deletion(&self, project_path: &str) {
        self.worktrees
            .stop_removed_worktree_deletion(project_path)
            .await;
    }

    async fn stop_spares(&self, project_path: &str) {
        self.spares.pool.stop(project_path).await;
    }

    async fn move_folder(
        &self,
        from: &str,
        to: &str,
        on_copy_progress: &dyn Fn(CopyProgress),
    ) -> Result<MovedBy, Failure> {
        Ok(self
            .mover
            .move_directory(from, to, on_copy_progress)
            .await?)
    }

    async fn remove_folder(&self, folder: &str) -> Result<(), Failure> {
        Ok(self.mover.remove_directory_tree(folder).await?)
    }

    async fn is_git_repo(&self, project_path: &str) -> bool {
        self.worktrees.git().is_git_repo(project_path).await
    }

    async fn repair_worktrees(
        &self,
        project_path: &str,
        worktrees: &[String],
    ) -> Result<(), Failure> {
        let args: Vec<&str> = ["worktree", "repair"]
            .into_iter()
            .chain(worktrees.iter().map(String::as_str))
            .collect();
        let options = GitSpawnOptions::within(WORKTREE_REPAIR_TIMEOUT);
        let git = self.worktrees.git();
        git.run_git_with_timeout(project_path, &args, options)
            .await?;
        Ok(())
    }

    async fn discard_spares(&self, project_id: &str, project_path: &str) -> Result<(), Failure> {
        let database = ProjectDatabase::new(Arc::clone(&self.databases), project_id);
        Ok(self.spares.discard(project_path, Some(&database)).await?)
    }

    fn clear_git_queue(&self, project_path: &str) {
        self.worktrees.clear_git_queue(project_path);
    }
}

/// The other parts of the app that know where a project is.
pub trait RelocatingApp {
    /// `projectRepo.updatePath`
    ///
    /// # Errors
    /// When the projects cannot be written.
    fn update_path(&self, project_id: &str, new_path: &str) -> Result<Project, Failure>;

    /// `currentProjectPath = newPath`
    fn set_open_path(&self, new_path: &str);

    /// `recoveredProjects.delete`
    fn forget_recovery(&self, project_id: &str);

    /// Sends `IPC.PROJECT_MOVE_PROGRESS` to the main window.
    fn move_progress(&self, progress: &ProjectMoveProgress);

    /// `trackEvent('project_relocate', { mode })`
    fn count_relocation(&self, mode: ProjectRelocateMode);
}

/// `agentRegistry`, as far as a project that gets another folder asks it.
pub trait RelocatedAgents {
    /// `list`
    fn names(&self) -> Vec<String>;

    /// The agent's `onProjectRelocated`. `None` for an agent without it.
    fn tell(
        &self,
        agent: &str,
        old_path: &str,
        new_path: &str,
    ) -> Option<LocalBoxFuture<'static, Result<(), Failure>>>;
}

#[derive(Clone)]
pub struct ProjectRelocation {
    pub platform: Platform,
    pub open: Rc<dyn OpenProject>,
    pub window: Rc<dyn MainWindow>,
    pub sessions: Rc<dyn SessionManager>,
    pub tasks: Rc<dyn TaskSessions>,
    pub resumes: ResumesInFlight,
    pub repos: ProjectRepos,
    pub work: Rc<dyn ProjectWork>,
    pub folders: Rc<dyn RelocatedFolders>,
    pub app: Rc<dyn RelocatingApp>,
    pub agents: Rc<dyn RelocatedAgents>,
    pub reports: Rc<dyn Reports>,
    pub background: Rc<dyn Background>,
}

fn refused(message: String) -> Failure {
    RefusalError::new(message).into()
}

fn is_of_task(session: &Session) -> bool {
    session.transient != Some(true) && !session.task_id.is_empty()
}

impl ProjectRelocation {
    /// `relocateProject`. `mode` is `repoint` without one.
    ///
    /// # Errors
    /// A refusal when the project cannot go there. Otherwise why its agents do not end, or why the folder or the
    /// rows cannot be changed.
    pub async fn relocate(
        &self,
        project_id: &str,
        new_path: &str,
        options: ProjectRelocateOptions,
    ) -> Result<ProjectRelocateResult, Failure> {
        let mode = options.mode.unwrap_or(ProjectRelocateMode::Repoint);
        let project = self.repos.projects.get(project_id)?;
        let project = project.ok_or_else(|| refused(format!("Project {project_id} not found")))?;
        let resolved = self.platform.resolve(&[new_path]);
        let old_path = self.platform.resolve(&[&project.path]);
        if self.is_same(&old_path, &resolved) {
            return Ok(ProjectRelocateResult {
                project,
                warnings: Vec::new(),
            });
        }
        self.folders.settle_deletion(&resolved).await;
        self.check_place(mode, &old_path, &resolved).await?;
        let projects = self.repos.projects.list()?;
        let duplicate = projects.iter().find(|candidate| {
            let place = self.platform.resolve(&[&candidate.path]);
            candidate.id != project_id && self.is_same(&place, &resolved)
        });
        if let Some(duplicate) = duplicate {
            let name = &duplicate.name;
            return Err(refused(format!(
                "Another project (\"{name}\") already points at {resolved}"
            )));
        }

        self.end_sessions(project_id).await?;
        if self.open.id().as_deref() == Some(project_id) {
            self.work.detach_board_config();
        }
        self.folders.release_diffs_under(&old_path);
        self.folders.stop_worktree_deletion(&project.path).await;
        self.folders.stop_spares(&project.path).await;

        let is_copied = mode == ProjectRelocateMode::Move
            && self.move_folder(project_id, &old_path, &resolved).await?;
        // Kept from the original: a folder that was moved is not moved back when a step from here on fails.
        let updated = self.app.update_path(project_id, &resolved)?;
        let worktrees = self.rewrite_rows(project_id, &old_path, &resolved)?;
        if self.folders.is_git_repo(&resolved).await {
            self.repair_worktrees(&resolved, worktrees).await;
            self.folders.discard_spares(project_id, &resolved).await?;
        }
        self.tell_agents(&old_path, &resolved).await;

        let mut warnings = Vec::new();
        if is_copied && let Err(error) = self.folders.remove_folder(&old_path).await {
            warnings.push(ProjectRelocateWarning::SourceDeleteFailed);
            tracing::warn!(
                "[PROJECT_RELOCATE] Failed to remove old folder after cross-volume move (non-fatal): {old_path} {error}"
            );
        }
        self.folders.clear_git_queue(&project.path);
        self.app.forget_recovery(project_id);
        if self.open.id().as_deref() == Some(project_id) {
            self.app.set_open_path(&resolved);
        }
        self.app.count_relocation(mode);
        tracing::info!(
            "[PROJECT_RELOCATE] {} ({mode}): {} -> {resolved}",
            project.name,
            project.path
        );
        Ok(ProjectRelocateResult {
            project: updated,
            warnings,
        })
    }

    /// `isSamePath`
    fn is_same(&self, first: &str, second: &str) -> bool {
        self.platform.relative(first, second).is_empty()
    }

    fn report(&self, error: &Failure, step: &'static str) {
        let tags = [("area", "relocate"), ("step", step)];
        self.reports.report(HANDLER_STEP, &**error, &tags, &[]);
    }

    async fn check_place(
        &self,
        mode: ProjectRelocateMode,
        old_path: &str,
        resolved: &str,
    ) -> Result<(), Failure> {
        if mode != ProjectRelocateMode::Move {
            if self.folders.is_folder(resolved).await {
                return Ok(());
            }
            return Err(refused(format!(
                "New project location is not a directory: {resolved}"
            )));
        }
        if !self.folders.is_folder(old_path).await {
            return Err(refused(format!(
                "Project folder no longer exists: {old_path}. Use Locate Folder to re-point it."
            )));
        }
        if self.folders.exists(resolved).await {
            return Err(refused(format!("Destination already exists: {resolved}")));
        }
        if replace_path_prefix(resolved, old_path, old_path, self.platform).is_some() {
            return Err(refused(format!(
                "Destination is inside the project folder: {resolved}"
            )));
        }
        let parent = self.platform.dirname(resolved);
        if !self.folders.is_folder(&parent).await {
            return Err(refused(format!(
                "Destination folder does not exist: {parent}"
            )));
        }
        Ok(())
    }

    /// Ends the terminals and pauses the tasks, because Windows moves no folder that a program works in.
    async fn end_sessions(&self, project_id: &str) -> Result<(), Failure> {
        let mut sessions = self.sessions.list();
        sessions.retain(|session| {
            session.project_id == project_id && is_live_session_status(session.status)
        });
        let (work, of_project) = (self.work.clone(), project_id.to_owned());
        let mut ending: LocalBoxFuture<'static, _> =
            Box::pin(async move { work.end_design_agents(&of_project).await });
        // It begins with this look, before the terminals below are ended.
        let mut exits = vec![match ending.as_mut().now_or_never() {
            Some(ended) => Box::pin(ready(ended)),
            None => ending,
        }];
        for session in &sessions {
            if is_of_task(session) || is_design_agent_session(session) {
                continue;
            }
            match self.sessions.kill(&session.id) {
                Ok(()) => exits.push(self.sessions.await_exit(&session.id)),
                Err(error) => {
                    self.report(&error, "terminal_kill");
                    tracing::warn!(
                        "[PROJECT_RELOCATE] Failed to kill transient session {}: {error}",
                        js::first_units(&session.id, 8)
                    );
                }
            }
        }
        exits.push(self.sessions.end_ready_shells(project_id));
        all_ended(&*self.background, exits).await?;
        for session in sessions.iter().filter(|session| is_of_task(session)) {
            self.resumes.abort(&session.task_id);
            let _lock = self.tasks.lock(&session.task_id).await;
            self.tasks
                .write_suspend(project_id, &session.task_id, SuspendedBy::System)?;
            self.sessions.suspend(&session.id, None).await?;
        }
        Ok(())
    }

    /// Whether the folder is still at its old place too.
    async fn move_folder(
        &self,
        project_id: &str,
        old_path: &str,
        resolved: &str,
    ) -> Result<bool, Failure> {
        let send = |phase: ProjectMoveProgressPhase, copied: u64, total: u64| {
            if !self.window.is_destroyed() {
                self.app.move_progress(&ProjectMoveProgress {
                    project_id: project_id.to_owned(),
                    phase,
                    copied_entries: number(copied),
                    total_entries: number(total),
                });
            }
        };
        send(ProjectMoveProgressPhase::Moving, 0, 0);
        let copying = |progress: CopyProgress| {
            send(
                ProjectMoveProgressPhase::Copying,
                progress.copied_entries,
                progress.total_entries,
            );
        };
        let moved = self
            .folders
            .move_folder(old_path, resolved, &copying)
            .await?;
        Ok(matches!(moved, MovedBy::Copy { .. }))
    }

    /// Moves every path in the project's rows along, and gives the new ones of its worktrees.
    fn rewrite_rows(
        &self,
        project_id: &str,
        old_path: &str,
        resolved: &str,
    ) -> Result<Vec<String>, Failure> {
        let moved = |path: &str| {
            let inside = !path.is_empty();
            inside
                .then(|| replace_path_prefix(path, old_path, resolved, self.platform))
                .flatten()
        };
        let replace =
            |path: &str, from: &str, to: &str| replace_path_prefix(path, from, to, self.platform);
        let (stamps, files) = (&*self.repos.stamps, &*self.repos.attachment_files);
        let database = self.repos.databases.get(project_id)?;
        let tasks = TaskRepository::new(&database, stamps);
        let sessions = SessionRepository::new(&database, stamps);
        let mut worktrees = Vec::new();
        let on_board = tasks.list(None)?;
        for task in on_board.into_iter().chain(tasks.list_archived()?) {
            if let Some(worktree) = task.worktree_path.as_deref().and_then(moved) {
                let change = json!({ "id": task.id, "worktree_path": worktree });
                tasks.update(serde_json::from_value(change)?)?;
                worktrees.push(worktree);
            }
        }
        for record in sessions.list_all()? {
            if let Some(folder) = moved(&record.cwd) {
                sessions.update_cwd(&record.id, &folder)?;
            }
        }
        AttachmentRepository::new(&database, stamps, files)
            .rewrite_path_prefix(old_path, resolved, &replace)?;
        BacklogAttachmentRepository::new(&database, stamps, files)
            .rewrite_path_prefix(old_path, resolved, &replace)?;
        Ok(worktrees)
    }

    async fn repair_worktrees(&self, project_path: &str, worktrees: Vec<String>) {
        let mut there = Vec::new();
        for worktree in worktrees {
            if self.folders.exists(&worktree).await {
                there.push(worktree);
            }
        }
        if let Err(error) = self.folders.repair_worktrees(project_path, &there).await {
            // Git runs nothing where nobody has accepted the Xcode license, and that is the user's to do.
            if !is_xcode_license_refusal(&*error) {
                self.report(&error, "worktree_repair");
            }
            tracing::warn!("[PROJECT_RELOCATE] git worktree repair failed (non-fatal): {error}");
        }
    }

    async fn tell_agents(&self, old_path: &str, resolved: &str) {
        for agent in self.agents.names() {
            let Some(told) = self.agents.tell(&agent, old_path, resolved) else {
                continue;
            };
            if let Err(error) = told.await {
                self.report(&error, "adapter_relocate");
                tracing::warn!(
                    "[PROJECT_RELOCATE] {agent} onProjectRelocated failed (non-fatal): {error}"
                );
            }
        }
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "no folder has that many entries"
)]
const fn number(count: u64) -> Number {
    Number::new(count as f64)
}

impl fmt::Debug for AppRelocatedFolders {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppRelocatedFolders")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProjectRelocation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectRelocation")
            .finish_non_exhaustive()
    }
}
