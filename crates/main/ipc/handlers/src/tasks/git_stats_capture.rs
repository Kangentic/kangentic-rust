//! `git-stats-capture.ts`: how many lines a task changed, counted when its agent ends.
//!
//! The original sends its reports from here as warnings. [`Reports`] has no level yet, so they go out as any other
//! report does.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, join_all, select};
use indexmap::IndexMap;
use kangentic_agent_common::platform::Platform;
use kangentic_db_repositories::{
    RepositoryError, UsageHistoryGitStatsInput, UsageHistoryRepository,
};
use kangentic_git_core::diff::diff_service::{ChurnSummary, DiffService};
use kangentic_git_core::error::GitDirectoryMissingError;
use kangentic_git_core::process::git_client::GitNotOnPathError;
use kangentic_git_core::process::git_command_error::{GitCommandError, GitFailureCause};
use kangentic_git_core::process::git_read_queue::GitReadPriority;
use kangentic_git_core::process::remote_git::RemoteGitUnavailableError;
use kangentic_git_core::{Git, GitError};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::OpenBoard;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::ChurnReads;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, PRState, SessionRecord, Task};
use kangentic_workflows::agent::agent_app::Settings;
use tokio::sync::oneshot;

use crate::app::{Background, Failure, HANDLER_STEP, Reports, Timers};
use crate::register_all::detached::detach;

/// `CHURN_READ_WAIT_MS`: how long the removal of a worktree waits for a count that still runs in it.
pub const CHURN_READ_WAIT: Duration = Duration::from_millis(15_000);

/// `PERMISSION_RETRY_DELAY_MS`: how long a count that was refused a file waits before its one second try. Whatever
/// held the file may be done with it by then.
const PERMISSION_RETRY_DELAY: Duration = Duration::from_millis(500);

/// `resolveDefaultBaseBranch`: the branch that a project's tasks start from, as its board says it, or its settings.
#[must_use]
pub fn resolve_default_base_branch(
    board: &dyn OpenBoard,
    settings: &dyn Settings,
    project_path: Option<&str>,
) -> String {
    let of_board = board
        .default_base_branch()
        .filter(|branch| !branch.is_empty());
    let config = match project_path.filter(|path| !path.is_empty()) {
        Some(path) => settings.effective(path),
        None => settings.global(),
    };
    let named = of_board.unwrap_or_else(|| config.git.default_base_branch.clone());
    if named.is_empty() {
        "main".to_owned()
    } else {
        named
    }
}

/// Git, and the folders it works in.
pub trait ChurnGit {
    fn platform(&self) -> Platform;

    /// `remoteGitRunnerFor(folder) !== null`: the folder is on another computer, and only a stand-in is here.
    fn is_remote(&self, folder: &str) -> bool;

    /// `fs.existsSync`
    fn exists(&self, path: &str) -> bool;

    /// `new DiffService(folder).getChurnSummary(baseBranch)`, in the queue for reads of the background.
    fn churn(
        &self,
        folder: &str,
        base_branch: &str,
    ) -> LocalBoxFuture<'static, Result<ChurnSummary, GitError>>;
}

impl ChurnGit for Git {
    fn platform(&self) -> Platform {
        self.parts().platform
    }

    fn is_remote(&self, folder: &str) -> bool {
        self.remote_git_runner_for(folder).is_some()
    }

    fn exists(&self, path: &str) -> bool {
        self.parts().files.exists(path)
    }

    fn churn(
        &self,
        folder: &str,
        base_branch: &str,
    ) -> LocalBoxFuture<'static, Result<ChurnSummary, GitError>> {
        let (git, base_branch) = (self.clone(), base_branch.to_owned());
        let diffs = DiffService::new(git.clone(), folder);
        Box::pin(async move {
            let counting = diffs.get_churn_summary(&base_branch);
            git.via_git_read(GitReadPriority::Background, counting)
                .await
        })
    }
}

/// Why a count has no answer.
#[derive(Clone)]
struct ChurnFailure {
    error: GitError,
    is_second_try: bool,
}

/// `None` when the folder was gone before the second try.
type ChurnRead = Shared<LocalBoxFuture<'static, Result<Option<ChurnSummary>, ChurnFailure>>>;

/// What the counts ask of the app.
#[derive(Clone)]
pub struct GitStatsParts {
    pub git: Rc<dyn ChurnGit>,
    pub repos: ProjectRepos,
    pub reports: Rc<dyn Reports>,
    pub background: Rc<dyn Background>,
    pub timers: Rc<Timers>,
}

/// Counts the changed lines of tasks. The app has one.
pub struct GitStatsCapture {
    parts: GitStatsParts,
    /// By folder and base branch.
    reads: RefCell<IndexMap<(String, String), ChurnRead>>,
}

/// What one count is of.
struct Capture {
    task_id: String,
    folder: String,
    worktree: Option<String>,
    was_here: bool,
    project_id: String,
    record_ids: Vec<String>,
    canonical_record_id: String,
}

impl GitStatsCapture {
    #[must_use]
    pub fn new(parts: GitStatsParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            reads: RefCell::default(),
        })
    }

    fn folder_key(&self, folder: &str) -> String {
        if self.parts.git.platform().is_windows() {
            folder.to_lowercase()
        } else {
            folder.to_owned()
        }
    }

    fn sleep(&self, time: Duration) -> impl Future<Output = ()> + 'static {
        let (over, wait) = oneshot::channel::<()>();
        self.parts.timers.after(time, move || drop(over));
        wait.map(drop)
    }

    /// `waitForChurnRead`: waits until the counts that run in a folder have ended, and no longer than `timeout`. The
    /// last count of a task runs in its worktree while that is about to be removed.
    pub async fn wait_for_churn_read(&self, folder: &str, timeout: Duration) {
        let folder = self.folder_key(folder);
        let reads: Vec<ChurnRead> = {
            let reads = self.reads.borrow();
            let here = reads.iter().filter(|((of, _), _)| *of == folder);
            here.map(|(_, read)| read.clone()).collect()
        };
        if reads.is_empty() {
            return;
        }
        let (over, wait) = oneshot::channel::<()>();
        let timer = self.parts.timers.after(timeout, move || drop(over));
        select(join_all(reads), wait).await;
        self.parts.timers.clear(timer);
    }

    /// `worktreeLostItsGitFile`: the worktree is partly removed. Git would look above it there, and count the lines
    /// of the main checkout.
    fn worktree_lost_its_git_file(&self, worktree: &str) -> bool {
        let git = &self.parts.git;
        !git.is_remote(worktree)
            && git.exists(worktree)
            && !git.exists(&git.platform().join(&[worktree, ".git"]))
    }

    /// `folderLostSinceRead`. On another computer only its own git can tell.
    fn folder_lost_since_read(&self, folder: &str, worktree: Option<&str>) -> bool {
        let git = &self.parts.git;
        !git.is_remote(folder)
            && (!git.exists(folder)
                || worktree.is_some_and(|worktree| self.worktree_lost_its_git_file(worktree)))
    }

    /// `isInsideGitCheckout`. The one of `kangentic-git-core` waits for the disk, and the task's sessions have to be
    /// read before anything else happens.
    fn is_inside_git_checkout(&self, folder: &str) -> bool {
        let git = &self.parts.git;
        if git.is_remote(folder) {
            return true;
        }
        let platform = git.platform();
        let mut current = platform.resolve(&[folder]);
        loop {
            if git.exists(&platform.join(&[&current, ".git"])) {
                return true;
            }
            let parent = platform.dirname(&current);
            if parent == current {
                return false;
            }
            current = parent;
        }
    }

    /// `readChurn`: one count, and one more when git was refused a file.
    async fn read_churn(
        &self,
        folder: &str,
        base_branch: &str,
        worktree: Option<&str>,
    ) -> Result<Option<ChurnSummary>, ChurnFailure> {
        let failed = |is_second_try| {
            move |error| ChurnFailure {
                error,
                is_second_try,
            }
        };
        match self.parts.git.churn(folder, base_branch).await {
            Err(GitError::Command(GitCommandError {
                git_cause: GitFailureCause::Permission,
                ..
            })) => {}
            ended => return ended.map(Some).map_err(failed(false)),
        }
        self.sleep(PERMISSION_RETRY_DELAY).await;
        if self.folder_lost_since_read(folder, worktree) {
            return Ok(None);
        }
        let again = self.parts.git.churn(folder, base_branch).await;
        again.map(Some).map_err(failed(true))
    }

    /// `readChurnShared`: two that ask while a count runs have the same one. The end of a session asks twice.
    fn read_churn_shared(
        self: &Rc<Self>,
        folder: &str,
        base_branch: String,
        worktree: Option<String>,
    ) -> ChurnRead {
        let key = (self.folder_key(folder), base_branch);
        if let Some(read) = self.reads.borrow().get(&key) {
            return read.clone();
        }
        let (app, folder, ends) = (self.clone(), folder.to_owned(), key.clone());
        let work = async move {
            let read = app.read_churn(&folder, &ends.1, worktree.as_deref()).await;
            app.reads.borrow_mut().shift_remove(&ends);
            read
        };
        let read = work.boxed_local().shared();
        self.reads.borrow_mut().insert(key, read.clone());
        read
    }

    fn report(&self, error: &(dyn Error + 'static), step: &'static str, is_second_try: bool) {
        let detail_tags: &[_] = if is_second_try {
            &[("attempts", "2")]
        } else {
            &[]
        };
        let tags = [("area", "git_stats"), ("step", step)];
        self.parts
            .reports
            .report(HANDLER_STEP, error, &tags, detail_tags);
    }

    /// `captureGitChurn`: counts the lines a task changed since its base branch, and writes them on the session that
    /// ends, `canonical_record_id`. The task's other sessions get zeros, because each count is of the whole branch.
    ///
    /// Nobody waits for it. The sessions are read now, while the task still has them. A count of nothing is not
    /// written, and neither is one of a task whose work has landed, so an earlier count stays.
    pub fn capture_git_churn(
        self: &Rc<Self>,
        task: &Task,
        project_id: &str,
        canonical_record_id: &str,
        project_path: Option<&str>,
        default_base_branch: Option<&str>,
    ) {
        let started = self.start(
            task,
            project_id,
            canonical_record_id,
            project_path,
            default_base_branch,
        );
        if let Err(error) = started {
            self.report(&*error, "churn_capture", false);
        }
    }

    fn start(
        self: &Rc<Self>,
        task: &Task,
        project_id: &str,
        canonical_record_id: &str,
        project_path: Option<&str>,
        default_base_branch: Option<&str>,
    ) -> Result<(), Failure> {
        let worktree = task.worktree_path.as_deref();
        let Some(folder) = worktree
            .or(project_path)
            .filter(|folder| !folder.is_empty())
        else {
            return Ok(());
        };
        let state = task.pr_state.as_ref().and_then(|state| state.known());
        if state == Some(PRState::Merged) {
            return Ok(());
        }
        let is_countable = match worktree {
            Some(worktree) => !self.worktree_lost_its_git_file(worktree),
            None => self.is_inside_git_checkout(folder),
        };
        if !is_countable {
            return Ok(());
        }
        let was_here = worktree.is_some_and(|worktree| self.parts.git.exists(worktree));
        let records = self
            .parts
            .repos
            .of(Some(project_id))?
            .sessions()
            .list_for_task_newest_first(&task.id)?;
        if task.archived_at.is_some() && records.iter().any(has_churn) {
            return Ok(());
        }
        let capture = Capture {
            task_id: task.id.clone(),
            folder: folder.to_owned(),
            worktree: worktree.map(str::to_owned),
            was_here,
            project_id: project_id.to_owned(),
            record_ids: records.into_iter().map(|record| record.id).collect(),
            canonical_record_id: canonical_record_id.to_owned(),
        };
        let named = [task.base_branch.as_deref(), default_base_branch];
        let mut named = named
            .into_iter()
            .flatten()
            .filter(|branch| !branch.is_empty());
        let base_branch = named.next().unwrap_or("main").to_owned();
        let read = self.read_churn_shared(folder, base_branch, capture.worktree.clone());
        let app = self.clone();
        detach(&*self.parts.background, async move {
            let read = read.await;
            app.finish(&capture, read);
        });
        Ok(())
    }

    fn finish(&self, capture: &Capture, read: Result<Option<ChurnSummary>, ChurnFailure>) {
        let task = js::first_units(&capture.task_id, 8);
        let failed =
            |why: &str| tracing::warn!("[GIT_STATS] Churn read failed for task {task}: {why}");
        match read {
            Ok(None) => tracing::warn!(
                "[GIT_STATS] Churn read skipped for task {task}: its folder was gone before a second try."
            ),
            Ok(Some(stats)) => {
                if let Err(error) = self.write(capture, stats) {
                    failed("the counts could not be written");
                    self.report(&error, "churn_write", false);
                }
            }
            Err(ChurnFailure {
                error,
                is_second_try,
            }) => {
                failed(&churn_failure_line(&error));
                if !self.churn_folder_gone(&error, &capture.folder) {
                    self.report(&error, "churn_write", is_second_try);
                }
            }
        }
    }

    fn write(&self, capture: &Capture, stats: ChurnSummary) -> Result<(), RepositoryError> {
        let is_nothing =
            stats.lines_added == 0.0 && stats.lines_removed == 0.0 && stats.files_changed == 0;
        let is_lost = || {
            capture.was_here
                && self.folder_lost_since_read(&capture.folder, capture.worktree.as_deref())
        };
        if is_nothing || is_lost() {
            return Ok(());
        }
        let repos = &self.parts.repos;
        // Closed with its project, which was deleted while the count ran.
        let Some(database) = repos.databases.open(&capture.project_id) else {
            tracing::warn!("[GIT_STATS] A churn read ended after its project was closed.");
            return Ok(());
        };
        let stats = UsageHistoryGitStatsInput {
            lines_added: stats.lines_added,
            lines_removed: stats.lines_removed,
            files_changed: Number::from(stats.files_changed),
        };
        let (ids, canonical) = (&capture.record_ids, &capture.canonical_record_id);
        let sessions = kangentic_db_repositories::SessionRepository::new(&database, &*repos.stamps);
        sessions.set_task_git_stats(ids, canonical, stats)?;
        let history = UsageHistoryRepository::new(&database, &*repos.stamps);
        history.set_task_git_stats(ids, canonical, stats)
    }

    /// `churnFolderGone`: the worktree was removed under the count, which is no defect. A missing git says `ENOENT`
    /// too, so that one counts only while the folder is gone.
    fn churn_folder_gone(&self, error: &GitError, folder: &str) -> bool {
        match error {
            GitError::DirectoryMissing(_) => true,
            GitError::Command(error) => error.git_cause == GitFailureCause::NotARepository,
            _ => code_of(error) == Some("ENOENT") && !self.parts.git.exists(folder),
        }
    }
}

impl ChurnReads for GitStatsCapture {
    fn wait_for_churn_read<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(self.wait_for_churn_read(folder, CHURN_READ_WAIT))
    }
}

fn has_churn(record: &SessionRecord) -> bool {
    let counts = [
        record.lines_added,
        record.lines_removed,
        record.files_changed,
    ];
    counts.into_iter().flatten().any(|count| count > 0.0)
}

fn code_of(error: &GitError) -> Option<&str> {
    match error {
        GitError::Run(error) => error.code(),
        GitError::Spawn(error) => error.code.as_deref(),
        GitError::NotOnPath(_) => Some(GitNotOnPathError::CODE),
        _ => None,
    }
}

/// `churnFailureLine`: what the log says of a failed count. The message of git's error can hold text of files, so it
/// is never that.
fn churn_failure_line(error: &GitError) -> String {
    let name = match error {
        GitError::Command(error) => {
            let mut lines = error.stderr.lines();
            let of_git =
                lines.find(|line| line.starts_with("fatal: ") || line.starts_with("error: "));
            return of_git.unwrap_or(GitCommandError::NAME).to_owned();
        }
        GitError::DirectoryMissing(_) => GitDirectoryMissingError::NAME,
        GitError::NotOnPath(_) => GitNotOnPathError::NAME,
        GitError::RemoteUnavailable(_) => RemoteGitUnavailableError::NAME,
        GitError::Aborted(_) => "AbortError",
        GitError::Run(_) | GitError::Spawn(_) | GitError::Plain(_) => "Error",
    };
    code_of(error).map_or_else(|| name.to_owned(), |code| format!("{name} {code}"))
}

#[cfg(test)]
mod tests {
    use kangentic_git_core::error::PlainError;

    use super::*;

    /// churnFailureLine of the original: git's own message can hold text of files, so only its
    /// fatal line is kept, else the name of the error.
    #[test]
    fn the_line_of_a_failed_count_holds_no_text_of_a_file() {
        let refused: GitError =
            GitCommandError::new("", "secret text\nfatal: bad revision", 128, &["diff"], None)
                .into();
        assert_eq!(churn_failure_line(&refused), "fatal: bad revision");

        let quiet: GitError = GitCommandError::new("", "secret text", 128, &["diff"], None).into();
        assert_eq!(churn_failure_line(&quiet), "GitCommandError");

        let gone: GitError = GitDirectoryMissingError::default().into();
        assert_eq!(churn_failure_line(&gone), "GitDirectoryMissingError");

        let away: GitError = RemoteGitUnavailableError::new("secret text", None).into();
        assert_eq!(churn_failure_line(&away), "RemoteGitUnavailableError");

        let other: GitError = PlainError::new("secret text").into();
        assert_eq!(churn_failure_line(&other), "Error");
    }
}
