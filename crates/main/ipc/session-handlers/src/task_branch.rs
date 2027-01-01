//! `task-branch.ts`: gives a task another base, or a worktree of its own, and brings the base's new commits in.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_common::shared::path_containment::is_lexically_inside;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::history::base_ref::BaseRef;
use kangentic_git_core::process::fetch_throttle::{
    FetchFailureReason, FetchIfStaleOutcome, FetchedBranch,
};
use kangentic_git_core::process::git_client::GitStatusSummary;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::create::sparse_exclusion::WORKTREE_EXCLUDED_DIRECTORY;
use kangentic_git_worktrees::git::git_queue::GitQueuePriority;
use kangentic_git_worktrees::worktree_manager::write_worktree_base_branch;
use kangentic_ipc_task_lifecycle::worktrees::directory_occupant::find_live_session_in_directory;
use kangentic_ipc_task_lifecycle::worktrees::task_git::SharedTask;
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::{
    Held, LockRequest, TaskWorktrees,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_domain::git::WorktreeRefusalReason;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, OrUnknown, SessionRecordStatus, SessionStatus, StringEnum, Task, TaskSwitchBranchInput,
    TaskUpdateFromBaseInput, TaskUpdateFromBaseResult, TaskUpdateFromBaseResultFixedBaseBaseKind,
    TaskUpdateInput, WorktreeSkipReason,
};

use crate::app::{
    Failure, HANDLER_STEP, KeptRepos, ProjectContext, ProjectRepos, Reports, Repos, SenderPage,
    Sessions, TaskBoardChange, TaskLocks, TaskWriteAnnouncer,
};
use crate::task_parts::{TaskStarts, Work, filled};

/// Git, as these messages ask it.
pub trait BranchGit {
    /// `gitAt(directory)`, which refuses a folder that is not there.
    fn check_folder<'a>(&'a self, directory: &'a str) -> Work<'a, ()>;

    /// `gitAt(directory).status()`
    fn status<'a>(&'a self, directory: &'a str) -> Work<'a, GitStatusSummary>;

    /// `gitAt(directory).diff(args)`
    fn diff<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String>;

    /// `gitAt(directory).raw(args)`
    fn raw<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String>;

    /// `gitAt(directory).revparse(args)`
    fn revparse<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String>;

    /// `writeWorktreeBaseBranch(gitAt(worktreePath), baseBranch)`
    fn write_base_branch<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> Work<'a, ()>;

    /// `WorktreeManager.withGitLock`, for work that begins with its answer and ends when that is dropped.
    fn lock(&self, project_path: &str, label: String) -> Work<'static, Held>;

    /// `classifyBaseRef`
    fn classify<'a>(&'a self, project_path: &'a str, base: &'a str) -> LocalBoxFuture<'a, BaseRef>;

    /// `fetchIfStale`
    fn fetch<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, FetchedBranch>;

    /// `refResolvesLocally`
    fn ref_resolves<'a>(
        &'a self,
        project_path: &'a str,
        reference: &'a str,
    ) -> LocalBoxFuture<'a, bool>;
}

impl BranchGit for Worktrees {
    fn check_folder<'a>(&'a self, directory: &'a str) -> Work<'a, ()> {
        Box::pin(async move { Ok(self.git().git_at(directory).await.map(drop)?) })
    }

    fn status<'a>(&'a self, directory: &'a str) -> Work<'a, GitStatusSummary> {
        Box::pin(async move { Ok(self.git().git_at(directory).await?.status().await?) })
    }

    fn diff<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String> {
        Box::pin(async move { Ok(self.git().git_at(directory).await?.diff(args).await?) })
    }

    fn raw<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String> {
        Box::pin(async move { Ok(self.git().git_at(directory).await?.raw(args).await?) })
    }

    fn revparse<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String> {
        Box::pin(async move { Ok(self.git().git_at(directory).await?.revparse(args).await?) })
    }

    fn write_base_branch<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> Work<'a, ()> {
        Box::pin(async move {
            let git = self.git().git_at(worktree_path).await?;
            Ok(write_worktree_base_branch(&git, base_branch).await?)
        })
    }

    fn lock(&self, project_path: &str, label: String) -> Work<'static, Held> {
        let request = LockRequest {
            priority: GitQueuePriority::default(),
            label,
            on_wait_progress: None,
        };
        let held = TaskWorktrees::lock(self, project_path, request);
        Box::pin(async move { Ok(held.await?) })
    }

    fn classify<'a>(&'a self, project_path: &'a str, base: &'a str) -> LocalBoxFuture<'a, BaseRef> {
        TaskWorktrees::classify_base_ref(self, project_path, base)
    }

    fn fetch<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, FetchedBranch> {
        TaskWorktrees::fetch(self, project_path, branch, None)
    }

    fn ref_resolves<'a>(
        &'a self,
        project_path: &'a str,
        reference: &'a str,
    ) -> LocalBoxFuture<'a, bool> {
        TaskWorktrees::ref_resolves_locally(self, project_path, reference)
    }
}

/// `CarryResult`: what became of the project folder's uncommitted changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CarryResult {
    pub carried_tracked: bool,
    pub carried_untracked: Vec<String>,
    pub failed_untracked: Vec<String>,
    pub apply_failed: bool,
}

/// `registerTaskBranchHandlers`
#[derive(Clone)]
pub struct TaskBranchMessages {
    pub repos: ProjectRepos,
    pub platform: Platform,
    pub files: Arc<dyn Files>,
    /// `os.tmpdir()`
    pub temp_folder: String,
    pub git: Rc<dyn BranchGit>,
    pub sessions: Rc<dyn Sessions>,
    pub starts: Rc<dyn TaskStarts>,
    pub locks: Rc<dyn TaskLocks>,
    pub reports: Rc<dyn Reports>,
    pub announcer: TaskWriteAnnouncer,
}

/// A change of a task's base, and of nothing else.
fn base_change(task_id: &str, base_branch: Option<&str>) -> TaskUpdateInput {
    TaskUpdateInput {
        base_branch: Some(base_branch.map(str::to_owned)),
        ..TaskUpdateInput::no_change(task_id)
    }
}

/// The refusal of a task that is gone.
fn not_found(task_id: &str) -> RefusalError {
    RefusalError::new(format!("Task {task_id} not found"))
}

fn no_open_project() -> RefusalError {
    RefusalError::new("No project is currently open")
}

/// How many commits git counted. What is no number counts as none.
fn commit_count(text: Option<&str>) -> Number {
    Number::new(text.and_then(js::parse_int).unwrap_or_default())
}

impl TaskBranchMessages {
    /// `carryUncommittedChanges`: copies what is not committed in the project's folder to a task's new worktree. The
    /// folder keeps its own copy.
    pub async fn carry_uncommitted_changes(
        &self,
        project_path: &str,
        worktree_path: &str,
        task_id_slug: &str,
    ) -> CarryResult {
        let mut result = CarryResult::default();
        let carried = self.carry(project_path, worktree_path, task_id_slug, &mut result);
        if let Err(error) = carried.await {
            self.report(&error, "carry_changes");
            tracing::error!("[carryUncommittedChanges] Unexpected error: {error}");
        }
        result
    }

    async fn carry(
        &self,
        project_path: &str,
        worktree_path: &str,
        task_id_slug: &str,
        result: &mut CarryResult,
    ) -> Result<(), Failure> {
        let status = self.git.status(project_path).await?;
        if status.files.is_empty() && status.not_added.is_empty() {
            return Ok(());
        }
        let excluded = format!(":(exclude){WORKTREE_EXCLUDED_DIRECTORY}");
        let diff = self
            .git
            .diff(project_path, &["HEAD", "--", ".", &excluded])
            .await?;
        if !diff.is_empty() {
            // A worktree whose folder is gone ends it all, where a patch that does not apply only counts as failed.
            self.git.check_folder(worktree_path).await?;
            let name = format!("kangentic-patch-{task_id_slug}.patch");
            let patch = self.platform.join(&[&self.temp_folder, &name]);
            match self.apply(&patch, &diff, worktree_path).await {
                Ok(()) => result.carried_tracked = true,
                Err(_) => result.apply_failed = true,
            }
            // The system clears its folder for such files.
            let _ = self.files.remove_file(&patch);
        }
        for path in status.not_added {
            if path.starts_with(WORKTREE_EXCLUDED_DIRECTORY) {
                continue;
            }
            let source = self.platform.join(&[project_path, &path]);
            let destination = self.platform.join(&[worktree_path, &path]);
            let is_inside = is_lexically_inside(&destination, worktree_path, self.platform)
                && !self.goes_through_link(worktree_path, &destination);
            if is_inside && self.copy(&source, &destination).is_ok() {
                result.carried_untracked.push(path);
            } else {
                result.failed_untracked.push(path);
            }
        }
        Ok(())
    }

    async fn apply(&self, patch: &str, diff: &str, worktree_path: &str) -> Result<(), Failure> {
        self.files.write(patch, diff.as_bytes())?;
        self.git
            .raw(worktree_path, &["apply", "--3way", patch])
            .await?;
        Ok(())
    }

    /// Whether the branch has a link where the file goes, or where a folder of it is. A link can lead out of the worktree.
    fn goes_through_link(&self, worktree_path: &str, destination: &str) -> bool {
        let below = self.platform.relative(worktree_path, destination);
        let mut at = worktree_path.to_owned();
        below.split(self.platform.separator()).any(|part| {
            at = self.platform.join(&[&at, part]);
            let there = self.files.link_stat(&at);
            there.is_ok_and(|there| there.kind == EntryKind::Link)
        })
    }

    fn copy(&self, source: &str, destination: &str) -> std::io::Result<()> {
        self.files
            .create_directories(&self.platform.dirname(destination))?;
        self.files.copy(source, destination)
    }

    fn report(&self, error: &Failure, step: &'static str) {
        let tags = [("area", "task_branch"), ("step", step)];
        self.reports.report(HANDLER_STEP, &**error, &tags, &[]);
    }

    /// `assertNoActiveTaskSession`
    fn check_no_session(&self, task: &Task, action: &str) -> Result<(), RefusalError> {
        let Some(session_id) = filled(task.session_id.as_deref()) else {
            return Ok(());
        };
        let runs = |status| matches!(status, SessionStatus::Running | SessionStatus::Queued);
        let sessions = self.sessions.list();
        if !sessions
            .iter()
            .any(|session| session.id == session_id && runs(session.status))
        {
            return Ok(());
        }
        Err(RefusalError::new(format!(
            "Cannot {action} while a session is running. Suspend the session first."
        )))
    }

    fn announce(&self, sender: Option<SenderPage>, project_id: &str, task_id: &str) {
        let change = TaskBoardChange {
            change: BoardChange::TaskUpdated,
            ids: vec![task_id.to_owned()],
        };
        self.announcer
            .task_write(sender, Some(project_id), Some(&change));
    }

    /// `IPC.TASK_SWITCH_BRANCH`. Nothing when the task was deleted meanwhile.
    ///
    /// # Errors
    /// A refusal, or that the worktree cannot be made, or that the task cannot be read or written.
    pub async fn switch_branch(
        &self,
        sender: Option<SenderPage>,
        input: &TaskSwitchBranchInput,
        project_id: Option<&str>,
    ) -> Result<Option<Task>, Failure> {
        let project = self.repos.context(project_id)?;
        let id = project.project_id.clone().ok_or_else(no_open_project)?;
        let task = self
            .repos
            .of(Some(&id))?
            .tasks()
            .get_by_id(&input.task_id)?;
        let task = task.ok_or_else(|| not_found(&input.task_id))?;
        self.check_no_session(&task, "switch branch")?;
        let switched = self.switch(&project, &id, task, input).await;
        self.announce(sender, &id, &input.task_id);
        switched
    }

    async fn switch(
        &self,
        project: &ProjectContext,
        project_id: &str,
        task: Task,
        input: &TaskSwitchBranchInput,
    ) -> Result<Option<Task>, Failure> {
        let task_id = task.id.clone();
        let base_branch = filled(Some(&input.new_base_branch));
        let worktree = filled(task.worktree_path.as_deref()).map(str::to_owned);
        match worktree {
            None if input.enable_worktree == Some(true) => {
                self.give_worktree(project, project_id, task, base_branch)
                    .await?;
            }
            None => self.change(project_id, base_change(&task_id, base_branch))?,
            Some(worktree) => {
                if !self.files.exists(&worktree) {
                    let refusal = format!("Worktree directory not found: {worktree}");
                    return Err(RefusalError::new(refusal).into());
                }
                self.change(project_id, base_change(&task_id, base_branch))?;
                // The original writes an empty base too.
                let written = self
                    .git
                    .write_base_branch(&worktree, &input.new_base_branch);
                if let Err(error) = written.await {
                    self.report(&error, "base_branch_write");
                    tracing::warn!("[TASK_SWITCH_BRANCH] Could not update git config in worktree");
                }
            }
        }
        Ok(self.repos.kept(project_id)?.tasks().get_by_id(&task_id)?)
    }

    fn change(&self, project_id: &str, change: TaskUpdateInput) -> Result<(), Failure> {
        self.repos.kept(project_id)?.tasks().update(change)?;
        Ok(())
    }

    fn set_skip_reason(
        &self,
        repos: &Repos<'_>,
        task_id: &str,
        reason: Option<&OrUnknown<WorktreeSkipReason>>,
    ) -> Result<(), Failure> {
        let reason = reason.and_then(OrUnknown::known);
        repos.tasks().set_worktree_skip_reason(task_id, reason)?;
        Ok(())
    }

    /// Makes a worktree for a task that worked in the project's folder, and takes the uncommitted changes along.
    async fn give_worktree(
        &self,
        project: &ProjectContext,
        project_id: &str,
        task: Task,
        base_branch: Option<&str>,
    ) -> Result<(), Failure> {
        let path = filled(project.project_path.as_deref())
            .ok_or_else(|| RefusalError::new("No project path available"))?;
        let task_id = task.id.clone();
        let worktree = self
            .make_worktree(project, project_id, task, base_branch)
            .await?;
        let short_id = js::first_units(&task_id, 8);
        let carried = self
            .carry_uncommitted_changes(path, &worktree, short_id)
            .await;
        log_carried(&carried);
        {
            let repos = self.repos.kept(project_id)?;
            let sessions = repos.sessions();
            let latest = sessions.get_latest_for_task(&task_id)?;
            if let Some(record) =
                latest.filter(|record| record.status == SessionRecordStatus::Suspended)
            {
                sessions.update_cwd(&record.id, &worktree)?;
                let session = js::first_units(&record.id, 8);
                tracing::info!("[TASK_SWITCH_BRANCH] Updated session {session} CWD to worktree");
            }
        }
        if let Some(base_branch) = base_branch
            && let Err(error) = self.git.write_base_branch(&worktree, base_branch).await
        {
            self.report(&error, "base_branch_write");
        }
        Ok(())
    }

    /// The new worktree's folder. A project that can have none leaves the task as it was.
    async fn make_worktree(
        &self,
        project: &ProjectContext,
        project_id: &str,
        before: Task,
        base_branch: Option<&str>,
    ) -> Result<String, Failure> {
        let task_id = before.id.clone();
        let previous_reason = before.worktree_skip_reason.clone();
        let task: SharedTask = {
            let repos = self.repos.of(Some(project_id))?;
            repos.tasks().update(TaskUpdateInput {
                use_worktree: Some(Some(1.into())),
                ..base_change(&task_id, base_branch)
            })?;
            let mut task = repos
                .tasks()
                .get_by_id(&task_id)?
                .unwrap_or_else(|| before.clone());
            repos.tasks().set_worktree_skip_reason(&task_id, None)?;
            task.worktree_skip_reason = None;
            Rc::new(RefCell::new(task))
        };
        let made = self.starts.ensure_worktree(project, &task, None).await;
        let reason = task.borrow().worktree_skip_reason.clone();
        let restore_reason =
            |repos: &Repos<'_>| self.set_skip_reason(repos, &task_id, previous_reason.as_ref());
        if let Err(error) = made {
            if reason.is_none() {
                restore_reason(&self.repos.kept(project_id)?)?;
            }
            return Err(error);
        }
        let repos = self.repos.kept(project_id)?;
        let stored = repos.tasks().get_by_id(&task_id)?;
        let stored = stored.and_then(|task| task.worktree_path);
        if let Some(worktree) = stored.filter(|worktree| !worktree.is_empty()) {
            return Ok(worktree);
        }
        let refusal = reason.as_ref().map(OrUnknown::as_str);
        if let Some(refusal) = refusal.and_then(WorktreeRefusalReason::from_text) {
            repos.tasks().update(TaskUpdateInput {
                use_worktree: Some(before.use_worktree),
                ..base_change(&task_id, before.base_branch.as_deref())
            })?;
            restore_reason(&repos)?;
            return Err(RefusalError::new(refusal.message().english().to_string()).into());
        }
        if reason.is_none() {
            restore_reason(&repos)?;
        }
        Err("Failed to create worktree".into())
    }

    /// `IPC.TASK_UPDATE_FROM_BASE`: moves the task's branch to its base's last commit, when nothing has to be merged.
    ///
    /// # Errors
    /// A refusal, or that git or the task cannot be read. What keeps the branch where it is is an answer.
    pub async fn update_from_base(
        &self,
        sender: Option<SenderPage>,
        input: &TaskUpdateFromBaseInput,
        project_id: Option<&str>,
    ) -> Result<TaskUpdateFromBaseResult, Failure> {
        let project = self.repos.context(project_id)?;
        let path = filled(project.project_path.as_deref());
        let (Some(id), Some(path)) = (project.project_id.as_deref(), path) else {
            return Err(no_open_project().into());
        };
        let updated = {
            let _lock = self.locks.lock(&input.task_id).await;
            self.update_locked(id, path, &input.task_id).await
        };
        self.announce(sender, id, &input.task_id);
        updated
    }

    async fn update_locked(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
    ) -> Result<TaskUpdateFromBaseResult, Failure> {
        let task = self
            .repos
            .of(Some(project_id))?
            .tasks()
            .get_by_id(task_id)?;
        let task = task.ok_or_else(|| not_found(task_id))?;
        self.check_no_session(&task, "update from base")?;
        let worktree = filled(task.worktree_path.as_deref());
        let worktree = worktree
            .filter(|worktree| self.files.exists(worktree))
            .ok_or_else(|| RefusalError::new("This task has no worktree to update."))?;
        let base_branch = self.starts.effective_base_branch(&task, project_path);
        let label = format!("update-from-base:{}", js::first_units(task_id, 8));
        let _held = self.git.lock(project_path, label).await?;
        if let Some(stopped) = self.fetch_base(project_path, &base_branch).await {
            return Ok(stopped);
        }
        self.fast_forward(worktree, filled(task.branch_name.as_deref()), base_branch)
            .await
    }

    /// Gets the base's last commit. Answers what stops the update.
    async fn fetch_base(
        &self,
        project_path: &str,
        base_branch: &str,
    ) -> Option<TaskUpdateFromBaseResult> {
        let base_kind = match self.git.classify(project_path, base_branch).await {
            BaseRef::Tag { .. } => Some(TaskUpdateFromBaseResultFixedBaseBaseKind::Tag),
            BaseRef::Commit { .. } => Some(TaskUpdateFromBaseResultFixedBaseBaseKind::Commit),
            BaseRef::Branch { .. } | BaseRef::Unresolved => None,
        };
        let base = base_branch.to_owned();
        if let Some(base_kind) = base_kind {
            return Some(TaskUpdateFromBaseResult::FixedBase {
                base_branch: base,
                base_kind,
            });
        }
        let fetched = self.git.fetch(project_path, base_branch).await;
        let failure = match fetched.outcome {
            FetchIfStaleOutcome::Failed { reason, message } => Some((reason, message)),
            FetchIfStaleOutcome::Fetched | FetchIfStaleOutcome::Throttled => None,
        };
        if matches!(failure, Some((FetchFailureReason::NoRemote, _))) {
            return Some(TaskUpdateFromBaseResult::NoRemote { base_branch: base });
        }
        let base_ref = format!("origin/{base_branch}");
        if fetched.start_point == base_ref && self.git.ref_resolves(project_path, &base_ref).await {
            return None;
        }
        let reason = failure.map_or_else(
            || format!("'{base_ref}' did not resolve after fetch"),
            |(_, message)| message,
        );
        Some(TaskUpdateFromBaseResult::FetchFailed {
            base_branch: base,
            reason,
        })
    }

    async fn fast_forward(
        &self,
        worktree: &str,
        branch_name: Option<&str>,
        base_branch: String,
    ) -> Result<TaskUpdateFromBaseResult, Failure> {
        let base_ref = format!("origin/{base_branch}");
        if let Some(branch_name) = branch_name {
            let head = self
                .git
                .revparse(worktree, &["--abbrev-ref", "HEAD"])
                .await?;
            let head = js::trim(&head);
            if head != branch_name {
                return Err(RefusalError::new(format!(
                    "The worktree is checked out to '{head}', not the task's branch '{branch_name}'. Check the \
                     task's branch out first."
                ))
                .into());
            }
        }
        let status = self.git.status(worktree).await?;
        let mut files = status.files.iter();
        if files.any(|file| file.index != '?' && file.working_dir != '?') {
            return Ok(TaskUpdateFromBaseResult::DirtyTree { base_branch });
        }
        let range = format!("{base_ref}...HEAD");
        let counted = self
            .git
            .raw(worktree, &["rev-list", "--left-right", "--count", &range])
            .await?;
        let mut counted = counted.split_whitespace();
        let (behind, ahead) = (commit_count(counted.next()), commit_count(counted.next()));
        if behind == Number::ZERO {
            return Ok(TaskUpdateFromBaseResult::AlreadyUpToDate { base_branch });
        }
        if find_live_session_in_directory(&*self.sessions, self.platform, worktree, None).is_some()
        {
            let refusal = "Cannot update from base while an agent is running in this worktree. Stop it first.";
            return Err(RefusalError::new(refusal).into());
        }
        let merged = self
            .git
            .raw(worktree, &["merge", "--ff-only", &base_ref])
            .await;
        Ok(match merged {
            Ok(_) => TaskUpdateFromBaseResult::Updated {
                base_branch,
                commit_count: behind,
            },
            Err(error)
                if error
                    .to_string()
                    .to_lowercase()
                    .contains("would be overwritten") =>
            {
                TaskUpdateFromBaseResult::DirtyTree { base_branch }
            }
            Err(_) => TaskUpdateFromBaseResult::CannotFf {
                base_branch,
                ahead,
                behind,
            },
        })
    }
}

fn log_carried(carried: &CarryResult) {
    let untracked = carried.carried_untracked.len();
    if carried.carried_tracked || untracked > 0 {
        let tracked = carried.carried_tracked;
        tracing::info!(
            "[TASK_SWITCH_BRANCH] Carried uncommitted changes to worktree (tracked: {tracked}, untracked: {untracked})"
        );
    }
    if carried.apply_failed {
        tracing::warn!(
            "[TASK_SWITCH_BRANCH] Could not apply tracked changes to worktree. They remain in the main repo."
        );
    }
    let failed = carried.failed_untracked.len();
    if failed > 0 {
        tracing::warn!(
            "[TASK_SWITCH_BRANCH] Could not copy {failed} untracked file(s) to worktree."
        );
    }
}

impl fmt::Debug for TaskBranchMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskBranchMessages")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{CarryResult, log_carried};
    use kangentic_port_fixtures::Log;

    /// The files stay in the project folder, and the log is where a user learns why the worktree has none of them.
    #[test]
    fn what_could_not_be_carried_into_a_worktree_is_warned_of_by_its_number() {
        let log = Log::listen();
        log_carried(&CarryResult {
            failed_untracked: vec!["a.txt".to_owned(), "b.txt".to_owned()],
            apply_failed: true,
            ..CarryResult::default()
        });
        log.assert_says(&["WARN", "Could not copy 2 untracked file(s)"], &["a.txt"]);
        log.assert_says(&["WARN", "They remain in the main repo."], &[]);
    }
}
