//! `git-diff.ts`: what the Changes view, the Done dialog and the phone ask about a checkout.

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Either, LocalBoxFuture, select};
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::process::NodeError;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::GitError;
use kangentic_git_core::diff::diff_service::DiffService;
use kangentic_git_core::diff::diff_subscription_registry::DiffSubscriptionRegistry;
use kangentic_git_core::diff::diff_watcher::{DiffWatcher, OnDiffChange, Teardown};
use kangentic_git_core::process::git_checks::is_auto_generated_branch;
use kangentic_git_core::process::git_command_error::is_not_a_repository_error;
use kangentic_git_core::worktree::worktree_errors::{
    PROJECT_FOLDER_MISSING_MESSAGE, is_folder_gone_code, is_folder_gone_error,
};
use kangentic_git_core::worktree::worktree_head::{WorktreeHead, is_sha_shaped};
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::disk::{DiskError, WorktreeDisk};
use kangentic_git_worktrees::git::local_only_commits::{LocalBranch, PrMergeContext};
use kangentic_git_worktrees::git::remote_worktree::{
    RemoteWorktreeBackend, WorktreeOwner, worktree_owner_of,
};
use kangentic_git_worktrees::state::task_changes::{
    TASK_CHANGES_MAX_COMMITS, TaskChangesResolution, TaskChangesResolveInput,
};
use kangentic_ipc_task_lifecycle::tasks::task_report::{KnowledgeLimits, ReadTaskKnowledge};
use kangentic_pr::registry::PullRequestRegistry;
use kangentic_retrieval_index::worker::calls::{CallTimeout, RetrievalCalls, call};
use kangentic_shared_domain::git::{stored_worktree_choice, task_uses_worktree};
use kangentic_shared_types::{
    GitBlameInput, GitBlameResult, GitBranchSummaryInput, GitBranchSummaryResult,
    GitCommitGraphCommit, GitCommitGraphInput, GitCommitGraphResult, GitDiffFilesInput,
    GitDiffFilesResult, GitFileContentInput, GitFileContentResult, GitFileHistoryInput,
    GitFileHistoryResult, GitFileImageInput, GitImageContentResult, GitPendingChangesResult,
    GitTaskChangesInput, GitTaskChangesResult, GitWorkState, GitWorkStateInput,
    GitWorktreeHeadInput, GitWorktreeHeadResult, Number, OrUnknown, PRState, Task,
};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::oneshot;

use crate::app::{
    Background, Failure, HANDLER_STEP, KeptRepos, ProjectRepos, Reports, Settings, Timers,
};
use crate::projects::directory_move::exact_here;

/// A pull request has one head, and one more after somebody pushed to it.
const PENDING_CHANGES_HEAD_SHAS_MAX: usize = 2;

/// How long the search worker has to say which commits belong to a task.
const LINKED_COMMITS_WAIT: Duration = Duration::from_millis(8_000);

/// The most links whose sign-in is looked up at once.
const SIGN_IN_LINKS_MAX: usize = 500;

pub const WORKTREE_FOLDER_MISSING_MESSAGE: &str = "The task's worktree folder is missing.";
pub const PROJECT_NOT_A_REPOSITORY_MESSAGE: &str = "The project folder is not a git repository.";
pub const WORKTREE_NOT_A_REPOSITORY_MESSAGE: &str =
    "The task's worktree folder is not a git repository.";

/// `DiffService` of one checkout.
pub trait DiffReads: Send + Sync {
    fn files<'a>(
        &'a self,
        input: &'a GitDiffFilesInput,
    ) -> BoxFuture<'a, Result<GitDiffFilesResult, GitError>>;

    fn content<'a>(
        &'a self,
        input: &'a GitFileContentInput,
    ) -> BoxFuture<'a, Result<GitFileContentResult, GitError>>;

    fn image<'a>(
        &'a self,
        input: &'a GitFileImageInput,
    ) -> BoxFuture<'a, Result<GitImageContentResult, GitError>>;
}

impl DiffReads for DiffService {
    fn files<'a>(
        &'a self,
        input: &'a GitDiffFilesInput,
    ) -> BoxFuture<'a, Result<GitDiffFilesResult, GitError>> {
        Box::pin(self.get_diff_files(input))
    }

    fn content<'a>(
        &'a self,
        input: &'a GitFileContentInput,
    ) -> BoxFuture<'a, Result<GitFileContentResult, GitError>> {
        Box::pin(self.get_file_content(input))
    }

    fn image<'a>(
        &'a self,
        input: &'a GitFileImageInput,
    ) -> BoxFuture<'a, Result<GitImageContentResult, GitError>> {
        Box::pin(self.get_image_content(input))
    }
}

/// The link to a commit, by its sha.
pub type LinkOf<'a> = Box<dyn Fn(&str) -> Option<String> + 'a>;

/// `CommitWebLinks`: where a commit is on the web.
pub struct WebLinks<'a> {
    pub provider_name: String,
    pub url: LinkOf<'a>,
}

/// What is asked about a checkout: `src/main/git/`, and the pull requests of its remotes.
#[async_trait(?Send)]
pub trait Checkouts {
    /// `remoteGitRunnerFor(folder) !== null`: the folder stands for one on another computer.
    fn is_remote(&self, folder: &str) -> bool;

    /// `remoteWorktreeBackendForWorktree`
    fn host_worktree(&self, path: &str) -> Option<Arc<dyn RemoteWorktreeBackend>>;

    /// `new DiffService(folder)`
    fn open_diffs(&self, folder: &str) -> Arc<dyn DiffReads>;

    /// `fs.promises.stat`: what is at a path of this computer.
    async fn stat(&self, path: &str) -> Result<EntryKind, NodeError>;

    /// `(await gitAt(folder).status()).files.length`
    async fn uncommitted_files(&self, folder: &str) -> Result<usize, GitError>;

    /// `gitAt(folder).raw(args)`
    async fn raw(&self, folder: &str, args: &[&str]) -> Result<String, GitError>;

    /// `readWorktreeHead`
    async fn head(&self, folder: &str) -> WorktreeHead;

    /// `readWorktreeHeadUnqueued`
    async fn head_unqueued(&self, folder: &str) -> WorktreeHead;

    /// `fetchAllRemotesIfStale`
    async fn fetch_all_remotes(&self, folder: &str, non_interactive: bool);

    /// Begins the fetch of what a task will start from, when that is a branch. Nothing waits for it.
    async fn fetch_ahead(&self, project_path: &str, base: &str);

    /// `countLocalOnlyCommits`
    async fn count_local_only(
        &self,
        folder: &str,
        pull_request: &PrMergeContext,
        branch: Option<&LocalBranch>,
    ) -> Result<usize, GitError>;

    /// `resolveTaskChanges`
    async fn task_changes(
        &self,
        input: &TaskChangesResolveInput,
    ) -> Result<TaskChangesResolution, GitError>;

    /// `commitWebLinks`
    async fn web_links<'a>(&'a self, folder: &str) -> Option<WebLinks<'a>>;

    /// `commitsMissingFromRemotes`
    async fn missing_from_remotes(&self, folder: &str, shas: &[String])
    -> Option<IndexSet<String>>;

    /// `pullRequestSignInsMissing`
    async fn sign_ins_missing(&self, links: &[String]) -> IndexMap<String, String>;

    /// `getBranchSummary`
    async fn branch_summary(
        &self,
        input: &GitBranchSummaryInput,
    ) -> Result<GitBranchSummaryResult, GitError>;

    /// `readGitWorkState`
    async fn work_state(&self, input: &GitWorkStateInput)
    -> Result<Option<GitWorkState>, GitError>;

    /// `getCommitGraph`
    async fn commit_graph(&self, input: &GitCommitGraphInput) -> GitCommitGraphResult;

    /// `getFileHistory`
    async fn file_history(&self, input: &GitFileHistoryInput) -> GitFileHistoryResult;

    /// `getBlame`
    async fn blame(&self, input: &GitBlameInput) -> GitBlameResult;
}

/// The real [`Checkouts`].
#[derive(Clone)]
pub struct AppCheckouts {
    pub worktrees: Worktrees,
    pub pull_requests: Arc<PullRequestRegistry>,
    pub disk: Arc<dyn WorktreeDisk>,
}

#[async_trait(?Send)]
impl Checkouts for AppCheckouts {
    fn is_remote(&self, folder: &str) -> bool {
        self.worktrees.git().remote_git_runner_for(folder).is_some()
    }

    fn host_worktree(&self, path: &str) -> Option<Arc<dyn RemoteWorktreeBackend>> {
        self.worktrees.remote_worktree_backend_for_worktree(path)
    }

    fn open_diffs(&self, folder: &str) -> Arc<dyn DiffReads> {
        Arc::new(DiffService::new(self.worktrees.git().clone(), folder))
    }

    async fn stat(&self, path: &str) -> Result<EntryKind, NodeError> {
        let (disk, asked) = (Arc::clone(&self.disk), exact_here(path));
        let found = tokio::task::spawn_blocking(move || disk.stat(&asked)).await;
        let found = found.unwrap_or_else(|error| Err(std::io::Error::other(error)));
        found
            .map(|stat| stat.kind)
            .map_err(|error| DiskError::new(&error, "stat", path).node)
    }

    async fn uncommitted_files(&self, folder: &str) -> Result<usize, GitError> {
        let client = self.worktrees.git().git_at(folder).await?;
        Ok(client.status().await?.files.len())
    }

    async fn raw(&self, folder: &str, args: &[&str]) -> Result<String, GitError> {
        self.worktrees.git().git_at(folder).await?.raw(args).await
    }

    async fn head(&self, folder: &str) -> WorktreeHead {
        self.worktrees.git().read_worktree_head(folder).await
    }

    async fn head_unqueued(&self, folder: &str) -> WorktreeHead {
        self.worktrees
            .git()
            .read_worktree_head_unqueued(folder)
            .await
    }

    async fn fetch_all_remotes(&self, folder: &str, non_interactive: bool) {
        let git = self.worktrees.git();
        git.fetch_all_remotes_if_stale(folder, non_interactive)
            .await;
    }

    async fn fetch_ahead(&self, project_path: &str, base: &str) {
        let git = self.worktrees.git();
        let known = git.classify_base_ref(project_path, base).await;
        // A start asks origin for no tag and no commit either.
        if known.fixed_start_point().is_none() {
            git.fetch_ahead(project_path, base);
        }
    }

    async fn count_local_only(
        &self,
        folder: &str,
        pull_request: &PrMergeContext,
        branch: Option<&LocalBranch>,
    ) -> Result<usize, GitError> {
        self.worktrees
            .count_local_only_commits(folder, Some(pull_request), branch)
            .await
    }

    async fn task_changes(
        &self,
        input: &TaskChangesResolveInput,
    ) -> Result<TaskChangesResolution, GitError> {
        self.worktrees.resolve_task_changes(input).await
    }

    async fn web_links<'a>(&'a self, folder: &str) -> Option<WebLinks<'a>> {
        let links = self.pull_requests.commit_web_links(folder).await?;
        Some(WebLinks {
            provider_name: links.provider_name.to_owned(),
            url: Box::new(move |sha| links.url(sha)),
        })
    }

    async fn missing_from_remotes(
        &self,
        folder: &str,
        shas: &[String],
    ) -> Option<IndexSet<String>> {
        self.worktrees
            .commits_missing_from_remotes(folder, shas)
            .await
    }

    async fn sign_ins_missing(&self, links: &[String]) -> IndexMap<String, String> {
        self.pull_requests
            .pull_request_sign_ins_missing(links)
            .await
    }

    async fn branch_summary(
        &self,
        input: &GitBranchSummaryInput,
    ) -> Result<GitBranchSummaryResult, GitError> {
        self.worktrees.git().get_branch_summary(input).await
    }

    async fn work_state(
        &self,
        input: &GitWorkStateInput,
    ) -> Result<Option<GitWorkState>, GitError> {
        self.worktrees.read_git_work_state(input).await
    }

    async fn commit_graph(&self, input: &GitCommitGraphInput) -> GitCommitGraphResult {
        self.worktrees.git().get_commit_graph(input).await
    }

    async fn file_history(&self, input: &GitFileHistoryInput) -> GitFileHistoryResult {
        self.worktrees.git().get_file_history(input).await
    }

    async fn blame(&self, input: &GitBlameInput) -> GitBlameResult {
        self.worktrees.git().get_blame(input).await
    }
}

impl fmt::Debug for AppCheckouts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppCheckouts")
            .finish_non_exhaustive()
    }
}

/// The folders a git read was given.
#[derive(Debug, Clone, Copy)]
struct ReadFolders<'a> {
    project_path: &'a str,
    /// An empty one counts as none where it is named, but was read as it is.
    worktree_path: Option<&'a str>,
}

impl<'a> ReadFolders<'a> {
    /// `worktreePath ?? projectPath`
    fn read(self) -> &'a str {
        self.worktree_path.unwrap_or(self.project_path)
    }

    fn has_worktree(self) -> bool {
        self.worktree_path.is_some_and(|path| !path.is_empty())
    }
}

/// `ProbeOptions`
#[derive(Debug, Clone, Default)]
pub struct ProbeOptions {
    /// Without it, commits are counted.
    pub auto_cleanup: Option<bool>,
    pub pr_number: Option<Number>,
    pub pr_state: Option<PRState>,
    pub pr_url: Option<String>,
    pub pr_head_shas: Vec<String>,
    /// The fetch asks nobody to sign in.
    pub non_interactive: bool,
    /// The task whose worktree on a host it has to be.
    pub owner: Option<WorktreeOwner>,
}

impl ProbeOptions {
    fn pull_request(&self) -> PrMergeContext {
        PrMergeContext {
            number: self.pr_number.map(Number::get),
            state: self.pr_state,
            url: self.pr_url.clone(),
            head_shas: self.pr_head_shas.clone(),
        }
    }
}

/// `GitPendingChangesInput` as it arrives. What a page sends for the shas is not trusted.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingChangesQuestion {
    pub check_path: String,
    pub task_id: Option<String>,
    pub auto_cleanup: Option<bool>,
    pub pr_number: Option<Number>,
    pub pr_state: Option<OrUnknown<PRState>>,
    pub pr_url: Option<String>,
    pub pr_head_shas: Option<Value>,
}

/// `pendingChangesHeadShas`
fn pending_changes_head_shas(value: Option<&Value>) -> Vec<String> {
    let shas = value.and_then(Value::as_array).into_iter().flatten();
    let shas = shas
        .filter_map(Value::as_str)
        .filter(|sha| is_sha_shaped(sha));
    shas.take(PENDING_CHANGES_HEAD_SHAS_MAX)
        .map(str::to_owned)
        .collect()
}

/// When nothing could be read, something may be lost.
fn may_have_changes() -> GitPendingChangesResult {
    GitPendingChangesResult {
        has_pending_changes: true,
        uncommitted_file_count: Number::ZERO,
        unpushed_commit_count: Number::ZERO,
        current_branch: None,
    }
}

/// The commits of a task that the search index knows.
enum LinkedCommits {
    Known(Vec<String>),
    /// The user turned the index off.
    Off,
    /// The worker did not answer.
    Unavailable,
}

/// The branch that the start of a task asks origin for. `None` is a new task, which follows its project.
fn fetched_by_a_start(
    task: Option<&Task>,
    worktrees_enabled: bool,
    default_base: impl FnOnce() -> String,
) -> Option<String> {
    let filled = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    let Some(task) = task else {
        return worktrees_enabled.then(default_base);
    };
    if filled(&task.worktree_path).is_some() {
        return None;
    }
    // A start takes the blanks around it off too.
    let base = task
        .base_branch
        .as_deref()
        .map(kangentic_shared_domain::js::trim);
    let base = base.filter(|base| !base.is_empty()).map(str::to_owned);
    if task_uses_worktree(worktrees_enabled, stored_worktree_choice(task.use_worktree)) {
        return Some(base.unwrap_or_else(default_base));
    }
    // In the project's folder a start only checks out what the task names itself.
    filled(&task.branch_name)
        .filter(|branch| !is_auto_generated_branch(branch, &task.id, &task.title))
        .or(base)
}

type OpenDiffs = Arc<Mutex<HashMap<String, Arc<dyn DiffReads>>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Watches a checkout, until the answer is called: `DiffWatcher.subscribe`.
pub type WatchCheckout = Box<dyn Fn(&str, OnDiffChange) -> Teardown + Send>;

/// Tells every window that a checkout changed: `IPC.GIT_DIFF_CHANGED`.
pub type TellDiffChanged = Arc<dyn Fn(&str) + Send + Sync>;

/// What [`GitDiffMessages`] works with.
pub struct GitDiffParts {
    pub checkouts: Rc<dyn Checkouts>,
    pub repos: ProjectRepos,
    pub settings: Rc<dyn Settings>,
    /// The search worker.
    pub index: Arc<dyn RetrievalCalls>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
    pub watch: WatchCheckout,
    pub tell_changed: TellDiffChanged,
}

impl GitDiffParts {
    /// [`Self::watch`] of the real watcher.
    #[must_use]
    pub fn watching(watcher: DiffWatcher) -> WatchCheckout {
        Box::new(move |folder, on_change| watcher.subscribe(folder, on_change))
    }
}

/// `registerGitDiffHandlers`: a method for each message.
pub struct GitDiffMessages {
    parts: GitDiffParts,
    diffs: OpenDiffs,
    subscriptions: Mutex<DiffSubscriptionRegistry>,
}

impl GitDiffMessages {
    #[must_use]
    pub fn new(mut parts: GitDiffParts) -> Self {
        let diffs = OpenDiffs::default();
        let opened = Arc::clone(&diffs);
        let tell = Arc::clone(&parts.tell_changed);
        let watch = std::mem::replace(&mut parts.watch, Box::new(|_, _| Box::new(|| ())));
        let subscribe = move |folder: &str| {
            let (tell, changed) = (Arc::clone(&tell), folder.to_owned());
            watch(folder, Arc::new(move || tell(&changed)))
        };
        let released = move |folder: &str| {
            lock(&opened).remove(folder);
        };
        Self {
            parts,
            diffs,
            subscriptions: Mutex::new(DiffSubscriptionRegistry::new(subscribe, released)),
        }
    }

    fn report(&self, error: &(dyn Error + 'static), step: &str) {
        let tags = [("area", "git_diff"), ("step", step)];
        self.parts.reports.report(HANDLER_STEP, error, &tags, &[]);
    }

    fn diffs_of(&self, folder: &str) -> Arc<dyn DiffReads> {
        let mut opened = lock(&self.diffs);
        let diffs = opened
            .entry(folder.to_owned())
            .or_insert_with(|| self.parts.checkouts.open_diffs(folder));
        Arc::clone(diffs)
    }

    /// `refusalForUnusableFolder`: words for the user when the folder itself is what is wrong.
    async fn refusal_for_unusable_folder(
        &self,
        error: GitError,
        folders: ReadFolders<'_>,
    ) -> Failure {
        if is_not_a_repository_error(&error) {
            let message = if folders.has_worktree() {
                WORKTREE_NOT_A_REPOSITORY_MESSAGE
            } else {
                PROJECT_NOT_A_REPOSITORY_MESSAGE
            };
            return RefusalError::with_cause(message, error).into();
        }
        // On another computer the folder here is only a stand-in.
        if !is_folder_gone_error(&error) || self.parts.checkouts.is_remote(folders.project_path) {
            return error.into();
        }
        let is_project_there = match self.parts.checkouts.stat(folders.project_path).await {
            Ok(kind) => kind == EntryKind::Directory,
            Err(gone) if is_folder_gone_code(gone.code.as_deref()) => false,
            Err(_) => return error.into(),
        };
        if !is_project_there {
            RefusalError::with_cause(PROJECT_FOLDER_MISSING_MESSAGE, error).into()
        } else if folders.has_worktree() {
            RefusalError::with_cause(WORKTREE_FOLDER_MISSING_MESSAGE, error).into()
        } else {
            error.into()
        }
    }

    async fn refused<T>(
        &self,
        read: Result<T, GitError>,
        folders: ReadFolders<'_>,
    ) -> Result<T, Failure> {
        match read {
            Ok(answer) => Ok(answer),
            Err(error) => Err(self.refusal_for_unusable_folder(error, folders).await),
        }
    }

    /// `probePendingChanges`: what a removed worktree would lose.
    pub async fn probe_pending_changes(
        &self,
        folder: &str,
        options: &ProbeOptions,
    ) -> GitPendingChangesResult {
        let checkouts = &self.parts.checkouts;
        if let Some(host) = checkouts.host_worktree(folder) {
            return match host.pending_changes(folder, options.owner.as_ref()).await {
                Ok(pending) => GitPendingChangesResult {
                    has_pending_changes: pending.uncommitted_file_count > 0,
                    uncommitted_file_count: pending.uncommitted_file_count.into(),
                    unpushed_commit_count: Number::ZERO,
                    current_branch: pending.current_branch,
                },
                Err(_) => may_have_changes(),
            };
        }
        if checkouts.is_remote(folder) {
            return may_have_changes();
        }
        self.probe_here(folder, options)
            .await
            .unwrap_or_else(|_| may_have_changes())
    }

    async fn probe_here(
        &self,
        folder: &str,
        options: &ProbeOptions,
    ) -> Result<GitPendingChangesResult, GitError> {
        let checkouts = &self.parts.checkouts;
        let uncommitted = checkouts.uncommitted_files(folder).await?;
        let head = checkouts.head(folder).await;
        let has_remote = !checkouts.raw(folder, &["remote"]).await?.trim().is_empty();
        let mut unpushed = 0;
        let mut is_count_unknown = false;
        if has_remote && options.auto_cleanup.unwrap_or(true) {
            checkouts
                .fetch_all_remotes(folder, options.non_interactive)
                .await;
            let pull_request = options.pull_request();
            match checkouts
                .count_local_only(folder, &pull_request, None)
                .await
            {
                Ok(count) => unpushed = count,
                // A branch with no commit has none to lose.
                Err(_) if head.sha.is_none() => {}
                Err(error) => {
                    is_count_unknown = true;
                    self.report(&error, "local_only_count");
                }
            }
        }
        Ok(GitPendingChangesResult {
            has_pending_changes: uncommitted > 0 || unpushed > 0 || is_count_unknown,
            uncommitted_file_count: uncommitted.into(),
            unpushed_commit_count: unpushed.into(),
            current_branch: head.branch,
        })
    }

    /// `probeKeptBranch`: what the branch of a task without a worktree would lose. The options' `auto_cleanup` and
    /// `owner` count for nothing.
    pub async fn probe_kept_branch(
        &self,
        project_path: &str,
        branch: &LocalBranch,
        options: &ProbeOptions,
    ) -> GitPendingChangesResult {
        let nothing_to_lose = |has_pending_changes, unpushed: usize| GitPendingChangesResult {
            has_pending_changes,
            uncommitted_file_count: Number::ZERO,
            unpushed_commit_count: unpushed.into(),
            current_branch: None,
        };
        if self.parts.checkouts.is_remote(project_path) {
            return nothing_to_lose(false, 0);
        }
        match self.count_on_branch(project_path, branch, options).await {
            Ok(unpushed) => nothing_to_lose(unpushed > 0, unpushed),
            Err(_) => nothing_to_lose(true, 0),
        }
    }

    async fn count_on_branch(
        &self,
        project_path: &str,
        branch: &LocalBranch,
        options: &ProbeOptions,
    ) -> Result<usize, GitError> {
        let checkouts = &self.parts.checkouts;
        let branch_ref = format!("refs/heads/{}", branch.name);
        // The name also finds every branch under it.
        let list = ["for-each-ref", "--format=%(refname)", &branch_ref];
        let refs = checkouts.raw(project_path, &list).await?;
        let mut refs = refs
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line));
        if !refs.any(|name| name == branch_ref) {
            return Ok(0);
        }
        if checkouts
            .raw(project_path, &["remote"])
            .await?
            .trim()
            .is_empty()
        {
            return Ok(0);
        }
        checkouts
            .fetch_all_remotes(project_path, options.non_interactive)
            .await;
        checkouts
            .count_local_only(project_path, &options.pull_request(), Some(branch))
            .await
    }

    /// `withCommitWebLinks`: the commits, and the name of the site they have links to.
    async fn with_web_links(
        &self,
        folder: &str,
        mut commits: Vec<GitCommitGraphCommit>,
    ) -> (Vec<GitCommitGraphCommit>, Option<String>) {
        if commits.is_empty() {
            return (commits, None);
        }
        let Some(links) = self.parts.checkouts.web_links(folder).await else {
            return (commits, None);
        };
        let shas: Vec<String> = commits.iter().map(|commit| commit.hash.clone()).collect();
        let missing = self
            .parts
            .checkouts
            .missing_from_remotes(folder, &shas)
            .await;
        for commit in &mut commits {
            // Without an answer no commit is known to be there.
            let is_there = missing
                .as_ref()
                .is_some_and(|missing| !missing.contains(&commit.hash));
            commit.web_url = Some(is_there.then(|| (links.url)(&commit.hash)).flatten());
        }
        (commits, Some(links.provider_name))
    }

    /// `readLinkedCommits`
    async fn linked_commits(&self, project_id: &str, task_id: &str) -> LinkedCommits {
        let settings = self.parts.settings.global();
        let graph = settings.knowledge_graph.as_ref();
        if graph.and_then(|graph| graph.indexing_enabled) == Some(false) {
            return LinkedCommits::Off;
        }
        let question = ReadTaskKnowledge {
            project_id: project_id.to_owned(),
            task_ids: vec![task_id.to_owned()],
            limits: KnowledgeLimits {
                // One more than is shown, so a task that has more can be told.
                commits: Some((TASK_CHANGES_MAX_COMMITS + 1).into()),
                files: Some(Number::ZERO),
            },
        };
        let answer = call(&*self.parts.index, &question, CallTimeout::Interactive);
        let (reports, task) = (Rc::clone(&self.parts.reports), task_id.to_owned());
        let reading: LocalBoxFuture<'static, LinkedCommits> = Box::pin(async move {
            match answer.await {
                Ok(mut knowledge) => {
                    let commits = knowledge.swap_remove(&task).map(|known| known.commits);
                    let commits = commits.unwrap_or_default().into_iter();
                    LinkedCommits::Known(commits.map(|commit| commit.sha).collect())
                }
                Err(error) => {
                    let tags = [("area", "git_diff"), ("step", "linked_commits_read")];
                    reports.report(HANDLER_STEP, &error, &tags, &[]);
                    tracing::warn!("[git:taskChanges] linked commits read failed: {error}");
                    LinkedCommits::Unavailable
                }
            }
        });
        let (over, wait) = oneshot::channel::<()>();
        let timer = self.parts.timers.after(LINKED_COMMITS_WAIT, move || {
            // Nobody waits any more when the worker answered first.
            let _ = over.send(());
        });
        match select(reading, wait.fuse()).await {
            Either::Left((linked, _)) => {
                self.parts.timers.clear(timer);
                linked
            }
            Either::Right((_, reading)) => {
                // Its failure is still reported.
                self.parts.background.spawn(Box::pin(reading.map(drop)));
                LinkedCommits::Unavailable
            }
        }
    }

    /// `readTaskChanges`: what a task changed, read from its commits.
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn read_task_changes(
        &self,
        input: &GitTaskChangesInput,
        commit_web_links: bool,
    ) -> Result<GitTaskChangesResult, Failure> {
        let context = self.parts.repos.context(Some(&input.project_id))?;
        let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
        let (Some(project_id), Some(project_path)) =
            (context.project_id, filled(context.project_path))
        else {
            return Err(RefusalError::new("The task's project is not open").into());
        };
        let task = self
            .parts
            .repos
            .of(Some(&project_id))?
            .tasks()
            .get_by_id(&input.task_id)?
            .ok_or_else(|| RefusalError::new("The task could not be found"))?;
        let settings = self.parts.settings.effective(&project_path);
        let base_branch = filled(task.resolved_base_branch.clone())
            .or_else(|| filled(task.base_branch.clone()))
            .or_else(|| filled(Some(settings.git.default_base_branch.clone())))
            .unwrap_or_else(|| "main".to_owned());
        let linked = self.linked_commits(&project_id, &task.id).await;
        let is_unavailable = matches!(linked, LinkedCommits::Unavailable);
        let question = TaskChangesResolveInput {
            repo_path: project_path.clone(),
            base_branch: base_branch.clone(),
            branch_name: task.branch_name.clone(),
            head_sha: task.head_sha.clone(),
            // The project may have been removed while the index was asked.
            fork_point_sha: self
                .parts
                .repos
                .kept(&project_id)?
                .tasks()
                .get_fork_point_sha(&task.id)?,
            linked_commit_shas: match linked {
                LinkedCommits::Off => None,
                LinkedCommits::Unavailable => Some(Vec::new()),
                LinkedCommits::Known(shas) => Some(shas),
            },
        };
        let folders = ReadFolders {
            project_path: &project_path,
            worktree_path: None,
        };
        let changes = self.parts.checkouts.task_changes(&question).await;
        let changes = self.refused(changes, folders).await?;
        if is_unavailable && changes.empty_reason.is_some() {
            let message =
                "The Knowledge Graph index is restarting, so the task's commits could not be read";
            return Err(RefusalError::new(message).into());
        }
        let (commits, web_provider_name) = if commit_web_links {
            self.with_web_links(&project_path, changes.commits).await
        } else {
            (changes.commits, None)
        };
        Ok(GitTaskChangesResult {
            range: changes.range,
            commits,
            truncated: changes.truncated,
            files: changes.files,
            totals: changes.totals,
            empty_reason: changes.empty_reason,
            branch_name: task.branch_name,
            base_branch,
            project_path,
            web_provider_name,
        })
    }

    /// `hostWorktreeOwner`
    fn host_worktree_owner(
        &self,
        question: &PendingChangesQuestion,
    ) -> Result<Option<WorktreeOwner>, Failure> {
        let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
        let (Some(task_id), Some(project_id)) = (
            filled(question.task_id.clone()),
            filled(self.parts.repos.open.id()),
        ) else {
            return Ok(None);
        };
        if self
            .parts
            .checkouts
            .host_worktree(&question.check_path)
            .is_none()
        {
            return Ok(None);
        }
        let task = self
            .parts
            .repos
            .of(Some(&project_id))?
            .tasks()
            .get_by_id(&task_id)?;
        Ok(task.as_ref().map(worktree_owner_of))
    }

    /// `GIT_DIFF_FILES`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn diff_files(
        &self,
        input: &GitDiffFilesInput,
    ) -> Result<GitDiffFilesResult, Failure> {
        let folders = ReadFolders {
            project_path: &input.project_path,
            worktree_path: input.worktree_path.as_deref(),
        };
        let diffs = self.diffs_of(folders.read());
        self.refused(diffs.files(input).await, folders).await
    }

    /// `GIT_FILE_CONTENT`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn file_content(
        &self,
        input: &GitFileContentInput,
    ) -> Result<GitFileContentResult, Failure> {
        let folders = ReadFolders {
            project_path: &input.project_path,
            worktree_path: input.worktree_path.as_deref(),
        };
        let diffs = self.diffs_of(folders.read());
        self.refused(diffs.content(input).await, folders).await
    }

    /// `GIT_FILE_IMAGE`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn file_image(
        &self,
        input: &GitFileImageInput,
    ) -> Result<GitImageContentResult, Failure> {
        let folders = ReadFolders {
            project_path: &input.project_path,
            worktree_path: input.worktree_path.as_deref(),
        };
        let diffs = self.diffs_of(folders.read());
        self.refused(diffs.image(input).await, folders).await
    }

    /// `GIT_DIFF_SUBSCRIBE`: the page hears of changes in the checkout from now on.
    pub fn subscribe(&self, page: u32, folder: &str) {
        lock(&self.subscriptions).subscribe(page.into(), folder);
    }

    /// `GIT_DIFF_UNSUBSCRIBE`
    pub fn unsubscribe(&self, page: u32, folder: &str) {
        lock(&self.subscriptions).unsubscribe(page.into(), folder);
    }

    /// The page closed, or loads another document, which has none of its subscriptions: `destroyed` and
    /// `did-navigate` of its `webContents`.
    pub fn page_left(&self, page: u32) {
        lock(&self.subscriptions).release_sender(page.into());
    }

    /// `GIT_CHECK_PENDING_CHANGES`
    ///
    /// # Errors
    /// When the task of a worktree on a host cannot be read.
    pub async fn check_pending_changes(
        &self,
        question: &PendingChangesQuestion,
    ) -> Result<GitPendingChangesResult, Failure> {
        let options = ProbeOptions {
            auto_cleanup: question.auto_cleanup,
            pr_number: question.pr_number,
            pr_state: question.pr_state.as_ref().and_then(OrUnknown::known),
            pr_url: question.pr_url.clone(),
            pr_head_shas: pending_changes_head_shas(question.pr_head_shas.as_ref()),
            non_interactive: false,
            owner: self.host_worktree_owner(question)?,
        };
        Ok(self
            .probe_pending_changes(&question.check_path, &options)
            .await)
    }

    /// `GIT_PREFETCH_REMOTES`. What a page sends is not trusted.
    pub async fn prefetch_remotes(&self, folder: &Value) {
        let Some(folder) = folder.as_str().filter(|folder| !folder.is_empty()) else {
            return;
        };
        let settings = match self.parts.repos.open.path() {
            Some(project_path) => self.parts.settings.effective(&project_path),
            None => self.parts.settings.global(),
        };
        if settings.git.auto_fetch {
            self.parts.checkouts.fetch_all_remotes(folder, true).await;
        }
    }

    /// Fetches the branch that a task would start from, before it does. With no task it is the one of a new task.
    /// The start then waits for what is left of it. The setting that turns the fetch for Done off turns this one
    /// off too. A project on a host has none, because its starts fetch over there.
    ///
    /// # Errors
    /// When the task or its project cannot be read.
    pub async fn ready_base_branch(
        &self,
        project_id: &str,
        task_id: Option<&str>,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let Some(project_path) = parts.repos.context(Some(project_id))?.project_path else {
            return Ok(());
        };
        let git = parts.settings.effective(&project_path).git.clone();
        if !git.auto_fetch || parts.checkouts.is_remote(&project_path) {
            return Ok(());
        }
        let task = match task_id {
            Some(task_id) => {
                let repos = parts.repos.of(Some(project_id))?;
                let Some(task) = repos.tasks().get_by_id(task_id)? else {
                    return Ok(());
                };
                Some(task)
            }
            None => None,
        };
        let fetched = fetched_by_a_start(task.as_ref(), git.worktrees_enabled, || {
            parts.settings.default_base_branch(&project_path)
        });
        if let Some(branch) = fetched {
            parts.checkouts.fetch_ahead(&project_path, &branch).await;
        }
        Ok(())
    }

    /// `GIT_BRANCH_SUMMARY`
    ///
    /// # Errors
    /// When git cannot be asked.
    pub async fn branch_summary(
        &self,
        input: &GitBranchSummaryInput,
    ) -> Result<GitBranchSummaryResult, GitError> {
        if input.refresh_remote == Some(true) {
            let folder = input.worktree_path.as_ref().unwrap_or(&input.project_path);
            self.parts.checkouts.fetch_all_remotes(folder, false).await;
        }
        self.parts.checkouts.branch_summary(input).await
    }

    /// `GIT_WORK_STATE`
    ///
    /// # Errors
    /// When git cannot be asked.
    pub async fn work_state(
        &self,
        input: &GitWorkStateInput,
    ) -> Result<Option<GitWorkState>, GitError> {
        self.parts.checkouts.work_state(input).await
    }

    /// `GIT_PR_SIGN_INS_MISSING`. What a page sends is not trusted.
    pub async fn pr_sign_ins_missing(&self, pr_urls: &Value) -> IndexMap<String, String> {
        let Some(links) = pr_urls.as_array() else {
            return IndexMap::new();
        };
        let links = links
            .iter()
            .filter_map(Value::as_str)
            .filter(|link| !link.is_empty());
        let links: Vec<String> = links.take(SIGN_IN_LINKS_MAX).map(str::to_owned).collect();
        self.parts.checkouts.sign_ins_missing(&links).await
    }

    /// `GIT_WORKTREE_HEAD`
    pub async fn worktree_head(&self, input: &GitWorktreeHeadInput) -> GitWorktreeHeadResult {
        let head = self.parts.checkouts.head_unqueued(&input.path).await;
        GitWorktreeHeadResult {
            branch: head.branch,
            sha: head.sha,
        }
    }

    /// `GIT_COMMIT_GRAPH`
    pub async fn commit_graph(&self, input: &GitCommitGraphInput) -> GitCommitGraphResult {
        let mut graph = self.parts.checkouts.commit_graph(input).await;
        let folder = input.worktree_path.as_ref().unwrap_or(&input.project_path);
        let (commits, provider_name) = self
            .with_web_links(folder, std::mem::take(&mut graph.commits))
            .await;
        graph.commits = commits;
        graph.web_provider_name = Some(provider_name);
        graph
    }

    /// `GIT_TASK_CHANGES`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn task_changes(
        &self,
        input: &GitTaskChangesInput,
    ) -> Result<GitTaskChangesResult, Failure> {
        self.read_task_changes(input, true).await
    }

    /// `GIT_FILE_HISTORY`
    pub async fn file_history(&self, input: &GitFileHistoryInput) -> GitFileHistoryResult {
        self.parts.checkouts.file_history(input).await
    }

    /// `GIT_BLAME`
    pub async fn blame(&self, input: &GitBlameInput) -> GitBlameResult {
        self.parts.checkouts.blame(input).await
    }
}

impl fmt::Debug for GitDiffMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GitDiffMessages")
            .finish_non_exhaustive()
    }
}
