//! What a task's worktree and branch are asked of. `system.rs` has the real ones.
//!
//! The work itself runs on tokio's threads, and what it tells on the way is heard here, on the app's one thread.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_git_core::history::base_ref::BaseRef;
use kangentic_git_core::process::fetch_throttle::{FetchIfStaleOutcome, FetchedBranch};
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::create::spare_worktree::{SpareInputs, SpareProjectHooks};
use kangentic_git_worktrees::git::git_queue::{GitQueuePriority, GitWaitProgress};
use kangentic_git_worktrees::worktree_manager::{
    EnsureWorktreeResult, WorktreeCreateResult, WorktreeGitConfig, WorktreeSetup, WorktreeSkip,
};
use kangentic_shared_types::Task;
use kangentic_transition_engine::spawn::early_agent::EarlyAgentHandle;
use kangentic_transition_engine_session_startup::StartupWorktrees;
use tokio_util::sync::CancellationToken;

/// Told what a start does now: `fetching`, `creating-worktree`, `init-script`, `switching-branch`.
pub type OnProgress = Rc<dyn Fn(&str)>;

/// Told what a start waits for.
pub type OnWaitProgress = Rc<dyn Fn(GitWaitProgress)>;

/// Told how the fetch of a base went.
pub type OnFetchOutcome = Rc<dyn Fn(&FetchIfStaleOutcome)>;

/// The agent that a start began during the setup script, if it did.
pub type EarlyStart = Option<Rc<EarlyAgentHandle>>;

/// What is done to a worktree once nothing else is. Told whether it had to wait for that.
pub type Creation =
    Box<dyn FnOnce(bool) -> LocalBoxFuture<'static, Result<EarlyStart, WorktreeError>>>;

/// Kept until it is dropped.
pub type Held = Box<dyn Any>;

pub type Work<'a, Answer> = LocalBoxFuture<'a, Result<Answer, WorktreeError>>;

/// What one piece of the work tells, and what calls it off.
#[derive(Clone, Default)]
pub struct Told {
    pub signal: Option<CancellationToken>,
    pub on_progress: Option<OnProgress>,
    pub on_fetch_outcome: Option<OnFetchOutcome>,
    /// Told once what is left touches only the new worktree, so that the project's next job of git may begin.
    pub on_own_folder: Option<Rc<dyn Fn()>>,
}

/// A place in the line of a project's git work.
pub struct LockRequest {
    pub priority: GitQueuePriority,
    pub label: String,
    pub on_wait_progress: Option<OnWaitProgress>,
}

/// Where git knows a branch, after a fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchPlace {
    Here,
    OnOrigin,
    Nowhere,
}

/// Asks for one place after the other, as the original does.
pub(crate) async fn place_one_by_one(
    worktrees: &(impl TaskWorktrees + ?Sized),
    project_path: &str,
    branch: &str,
) -> BranchPlace {
    let on_origin = format!("origin/{branch}");
    for (name, place) in [
        (branch, BranchPlace::Here),
        (&on_origin, BranchPlace::OnOrigin),
    ] {
        let args = ["rev-parse", "--verify", name];
        if worktrees.git(project_path, &args).await.is_ok() {
            return place;
        }
    }
    BranchPlace::Nowhere
}

/// The worktrees and git, as far as a task's start asks them.
pub trait TaskWorktrees: StartupWorktrees {
    /// `remoteWorktreeBackendFor(projectPath) !== null`: the project is on another computer.
    fn is_on_host(&self, project_path: &str) -> bool;

    /// `isWorktreeCreationInFlight`
    fn is_creation_in_flight(&self, worktree_path: &str) -> bool;

    /// `runWorktreeCreation`
    fn run_creation(
        &self,
        worktree_path: &str,
        signal: Option<CancellationToken>,
        creation: Creation,
    ) -> Work<'static, EarlyStart>;

    /// `registerBackgroundSetup`
    fn register_background_setup(&self, worktree_path: &str, controller: CancellationToken)
    -> Held;

    /// `avoidFolderOfAnotherTask`. It changes only the task's `worktree_folder`.
    fn avoid_folder_of_another_task<'a>(
        &'a self,
        task: &'a mut Task,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, ()>;

    /// `prepareStaleWorktreeForCreation`
    fn prepare_stale_worktree<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
        worktrees_enabled: bool,
        on_progress: Option<OnProgress>,
    ) -> LocalBoxFuture<'a, ()>;

    /// `new WorktreeManager(projectPath)`
    fn manager<'a>(&'a self, project_path: &'a str) -> Work<'a, Rc<dyn ProjectWorktrees>>;

    /// `WorktreeManager.withGitLock`, for work that begins with its answer and ends when that is dropped.
    fn lock(&self, project_path: &str, request: LockRequest) -> Work<'static, Held>;

    /// `isGitRepo`
    fn is_git_repo<'a>(&'a self, project_path: &'a str) -> LocalBoxFuture<'a, bool>;

    /// `hasCommits`. Fails only when git runs nothing until the Xcode license is accepted.
    fn has_commits<'a>(&'a self, project_path: &'a str) -> Work<'a, bool>;

    /// `classifyBaseRef`
    fn classify_base_ref<'a>(
        &'a self,
        project_path: &'a str,
        base: &'a str,
    ) -> LocalBoxFuture<'a, BaseRef>;

    /// `fetchIfStale`
    fn fetch<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
        signal: Option<CancellationToken>,
    ) -> LocalBoxFuture<'a, FetchedBranch>;

    /// Where a branch is.
    fn place_of_branch<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, BranchPlace> {
        Box::pin(place_one_by_one(self, project_path, branch))
    }

    /// `refResolvesLocally`
    fn ref_resolves_locally<'a>(
        &'a self,
        project_path: &'a str,
        reference: &'a str,
    ) -> LocalBoxFuture<'a, bool>;

    /// `preferredBranchStartPoint(projectPath, name, { localSha })`
    fn preferred_start_point<'a>(
        &'a self,
        project_path: &'a str,
        name: &'a str,
        local_sha: Option<String>,
    ) -> LocalBoxFuture<'a, Option<String>>;

    /// `gitAt(projectPath).raw(args)`
    fn git<'a>(&'a self, project_path: &'a str, args: &'a [&'a str]) -> Work<'a, String>;

    /// `runGitWithTimeout(worktreePath, args, { timeoutMs: 5_000, signal })`
    fn git_briefly<'a>(
        &'a self,
        worktree_path: &'a str,
        args: &'a [&'a str],
        signal: Option<CancellationToken>,
    ) -> Work<'a, String>;
}

/// `WorktreeManager`: the worktrees of one project.
pub trait ProjectWorktrees {
    /// Why the task gets no worktree, when that is certain without a turn in the project's git queue.
    fn skip_out_of_turn<'a>(
        &'a self,
        task: &'a Task,
        worktrees_enabled: bool,
    ) -> LocalBoxFuture<'a, Option<WorktreeSkip>>;

    /// `ensureWorktree`
    fn ensure<'a>(
        &'a self,
        task: &'a Task,
        config: &'a WorktreeGitConfig,
        told: Told,
    ) -> Work<'a, EnsureWorktreeResult>;

    /// `setUpWorktree`
    fn set_up<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        told: Told,
    ) -> Work<'a, ()>;

    /// `prepareWorktreeFiles`
    fn prepare_files<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        signal: Option<CancellationToken>,
    ) -> Work<'a, ()>;

    /// `copyWorktreeFiles`
    fn copy_files<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        signal: Option<CancellationToken>,
    ) -> Work<'a, ()>;

    /// `linkFolders`
    fn link_folders<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
    ) -> LocalBoxFuture<'a, ()>;

    /// `runWorktreeInitScript`
    fn run_init_script<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        told: Told,
    ) -> Work<'a, ()>;

    /// `checkoutBranch`
    fn checkout_branch<'a>(&'a self, branch_name: &'a str) -> Work<'a, ()>;
}

/// The task that wants a spare worktree.
pub struct SpareRequest {
    pub project_path: String,
    pub task_id: String,
    pub task_title: String,
    /// Where its own worktree would be.
    pub worktree_path: String,
    pub inputs: SpareInputs,
    /// Says which folders the tasks name.
    pub hooks: Arc<dyn SpareProjectHooks>,
    pub told: Told,
}

/// A spare worktree that is a task's from now on.
pub struct TakenSpare {
    pub result: WorktreeCreateResult,
    /// Keeps everything else away from its folder.
    pub hold: Held,
    /// How long its setup script took when it was made ahead of time.
    pub build_install_ms: Option<f64>,
}

/// `SpareWorktreePool`, as far as a task's start asks it.
pub trait SpareClaims {
    /// `claim`
    fn claim(&self, request: SpareRequest) -> Work<'static, Option<TakenSpare>>;

    /// `discard`
    fn discard<'a>(&'a self, project_path: &'a str, worktree_path: &'a str) -> Work<'a, ()>;

    /// `yieldBuilds`: the worktrees made ahead of time wait for this one.
    fn yield_builds(&self);

    /// `noteCatchUp`
    fn note_catch_up<'a>(
        &'a self,
        project_path: &'a str,
        init_script: &'a str,
        catch_up_ms: f64,
        build_install_ms: Option<f64>,
    ) -> LocalBoxFuture<'a, ()>;

    /// `request`: makes the next one ahead of time.
    fn request(&self, project_path: &str, hooks: Arc<dyn SpareProjectHooks>);
}
