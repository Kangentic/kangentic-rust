//! What the cleanup of a project asks of the rest of the app.

use std::any::Any;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use indexmap::IndexMap;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_git_core::history::ref_reader::RefReader;
use kangentic_git_core::process::git_spawn::GitSpawnOptions;
use kangentic_git_core::{Git, GitError};
use kangentic_git_worktrees::removal::project_ownership::set_aside::SetAsideKind;
use kangentic_mobile_bridge_relay::uploads::sweep::VerifiedOwnership;
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_shared_types::{Session, Task};

const WORKTREE_LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// The worktrees of the projects, and the folders beside them.
pub trait CleanupWorktrees {
    /// The proof that this app's database owns a project's folder.
    type Ownership: VerifiedOwnership + Sync;
    type Removals: DoneRemovals;

    /// The task a worktree is marked with (`readTaskMark`).
    fn read_task_mark<'a>(
        &'a self,
        folder: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>>;

    fn is_marked_for_another_task<'a>(
        &'a self,
        folder: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, bool>;

    /// Whether a worktree is being set up at the path (`isWorktreeCreationInFlight`).
    fn is_creation_in_flight(&self, folder: &str) -> bool;

    /// Whether it is the name of a worktree that is kept ready for a task to come.
    fn is_spare(&self, folder_name: &str) -> bool;

    /// Takes the links out of a worktree, and its `node_modules`. False when a link stays, and then a delete
    /// would go on into what it leads to.
    fn clear_links<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool>;

    fn remove_with_retry<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, Result<(), Caught>>;

    /// A folder that cannot be moved stays where it is.
    fn move_into_set_aside<'a>(
        &'a self,
        project_path: &'a str,
        kind: SetAsideKind,
        folder: &'a str,
    ) -> LocalBoxFuture<'a, ()>;

    fn purge_expired_set_aside<'a>(
        &'a self,
        ownership: &'a Self::Ownership,
        now_ms: i64,
    ) -> LocalBoxFuture<'a, ()>;

    /// Starts to delete the worktrees that finished tasks left, and does not wait for it.
    fn schedule_removed_worktree_deletion(&self, project_path: &str);

    /// The worktree manager of a project.
    fn removals<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Self::Removals, Caught>>;
}

/// Takes away the worktrees of finished tasks. Each removal starts when it is polled.
pub trait DoneRemovals {
    /// Runs the work when it is the project's turn, after everything a user waits for (`withLock`).
    fn in_turn(
        &self,
        label: String,
        work: BoxFuture<'static, Result<bool, Caught>>,
    ) -> LocalBoxFuture<'_, Result<bool, Caught>>;

    /// `moveWorktreeAside`, for the task that owns the worktree.
    fn move_aside(
        &self,
        task: &Task,
        folder: &str,
        timeout: Duration,
    ) -> BoxFuture<'static, Result<bool, Caught>>;

    /// `removeWorktree`, for the task that owns the worktree: the `fast` profile of a `startup_retry`.
    fn remove_in_place(
        &self,
        task: &Task,
        folder: &str,
        timeout: Duration,
        reap_left_running: bool,
    ) -> BoxFuture<'static, Result<bool, Caught>>;
}

/// The git runs that cleanup makes itself.
pub trait CleanupGit {
    /// Runs git on this computer, also for a project on a host.
    fn run_here<'a>(
        &'a self,
        project_path: &'a str,
        args: &'a [&'a str],
    ) -> LocalBoxFuture<'a, Result<(), ExecError>>;

    fn local_branch_sha<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<String>>;

    /// What `git worktree list --porcelain` prints, where the repository is.
    fn list_worktrees<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<String, GitError>>;

    fn runs_on_host(&self, project_path: &str) -> bool;

    /// The branches of the repository on this computer, also for a project on a host.
    fn branches<'a>(&'a self, project_path: &'a str) -> Box<dyn BranchLook + 'a>;
}

/// Looks for branches. The original starts one `git rev-parse --verify` for each task in To Do.
pub trait BranchLook {
    /// Asks for all of these at once, for whoever looks for one of them later.
    fn look_ahead(&self, names: Vec<String>) -> LocalBoxFuture<'_, ()>;

    fn is_there<'a>(&'a self, name: &'a str) -> LocalBoxFuture<'a, bool>;
}

impl BranchLook for RefReader<'_> {
    fn look_ahead(&self, names: Vec<String>) -> LocalBoxFuture<'_, ()> {
        Box::pin(self.read_ahead(names))
    }

    fn is_there<'a>(&'a self, name: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(async move { self.id_of(name).await.is_some() })
    }
}

impl CleanupGit for Git {
    fn run_here<'a>(
        &'a self,
        project_path: &'a str,
        args: &'a [&'a str],
    ) -> LocalBoxFuture<'a, Result<(), ExecError>> {
        Box::pin(async move {
            let args: Vec<String> = args.iter().map(|&argument| argument.to_owned()).collect();
            let options = ExecOptions {
                cwd: Some(project_path.to_owned()),
                ..ExecOptions::default()
            };
            let run = self.parts().off_main.exec_file_async("git", &args, options);
            run.await.map(drop)
        })
    }

    fn local_branch_sha<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<String>> {
        Box::pin(self.read_local_branch_sha(project_path, branch))
    }

    fn list_worktrees<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<String, GitError>> {
        Box::pin(async move {
            let args = ["worktree", "list", "--porcelain"];
            let options = GitSpawnOptions::within(WORKTREE_LIST_TIMEOUT);
            let output = self
                .run_git_with_timeout(project_path, &args, options)
                .await?;
            Ok(output.stdout)
        })
    }

    fn runs_on_host(&self, project_path: &str) -> bool {
        self.remote_git_runner_for(project_path).is_some()
    }

    fn branches<'a>(&'a self, project_path: &'a str) -> Box<dyn BranchLook + 'a> {
        Box::new(self.ref_reader(project_path))
    }
}

/// A task whose agent is done, and the worktree it had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndedTask {
    pub id: String,
    pub worktree_path: Option<String>,
}

/// What a look for left processes found.
pub type LateEntries = Rc<dyn Fn(&[LeftoverEntry])>;

/// How a terminal is ended.
pub trait SessionEnds {
    /// # Errors
    /// When there is no such session.
    fn kill(&self, session_id: &str) -> Result<(), Caught>;

    /// Waits from this call on, and not from the first poll.
    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>>;

    /// # Errors
    /// When the session cannot be taken out.
    fn remove(&self, session_id: &str) -> Result<(), Caught>;
}

/// The terminals (`SessionManager`).
pub trait CleanupSessions: SessionEnds {
    fn list_sessions(&self) -> Vec<Session>;

    /// Stops what the tasks left running in their folders, for a `startup_sweep`. What it finds after the
    /// answer goes to `late`.
    fn reap_task_processes(
        &self,
        project_path: &str,
        tasks: Vec<EndedTask>,
        wsl_distros: Vec<String>,
        late: LateEntries,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>>;
}

/// The tasks with a process still at work in their worktree after a look for them (`ReapVerdict`).
pub type LeftRunning = Rc<HashSet<String>>;

/// Held until it is dropped.
pub type TaskLock = Box<dyn Any>;

/// The rest of the app.
pub trait CleanupApp {
    /// `withTaskLock`: one piece of work at a time for each task, in the order they asked.
    fn lock_task<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, TaskLock>;

    /// `waitForChurnRead`: a count of changed lines that still runs holds files of the folder open.
    fn wait_for_churn_read<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()>;

    /// `removeSessionFolders`. One of a session that runs stays.
    fn remove_session_folders<'a>(
        &'a self,
        project_path: &'a str,
        session_ids: Vec<String>,
    ) -> LocalBoxFuture<'a, ()>;

    /// `reapVerdictOf`
    fn left_running(&self, entries: &[LeftoverEntry]) -> LeftRunning;

    /// `holdsPRIdentity`
    fn holds_pr_identity(&self, task: &Task) -> bool;
}

/// What the user wants of the processes that finished tasks left, and is told of them.
pub trait LeftoverSweep {
    fn is_stopping_enabled(&self) -> bool;

    /// Says what was stopped, or could not be. The titles are those of every task looked at, by id.
    fn report(&self, entries: &[LeftoverEntry], task_titles: &IndexMap<String, String>);

    /// Takes what was left running on purpose.
    fn keep(&self, entries: &[LeftoverEntry]);

    /// The Linux systems on this computer that the tasks ran an agent in.
    ///
    /// # Errors
    /// When the tasks' sessions cannot be read.
    fn wsl_distros_of(&self, task_ids: &[String]) -> Result<Vec<String>, Caught>;
}
