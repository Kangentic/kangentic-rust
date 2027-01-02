//! What the whole app has one of.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_print::parse_json_line;
use kangentic_agent_common::telemetry::Telemetry;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_diagnostics::logs::project_log::carry_project_log_into;
use kangentic_git_core::{Git, GitError};
use kangentic_shared_domain::js;
use kangentic_shared_types::Task;
use serde_json::{Map, Value};

use crate::create::run_init_script::RunningScripts;
use crate::create::worktree_creation_registry::CreationRegistry;
use crate::disk::{DiskError, WorktreeDisk};
use crate::git::git_queue::GitQueues;
use crate::git::git_remotes::RemotesCache;
use crate::git::local_only_commits::PullRequests;
use crate::git::remote_worktree::RemoteWorktreeResolver;
use crate::removal::removed_worktrees::Drains;
use crate::removal::worktree_removal::{RemovalListeners, WorktreeProcesses};
use crate::worktree_copy::worktree_copy_client::WorktreeCopyClient;

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// So many random digits of a hexadecimal number, at most eight.
pub(crate) fn random_hex(length: usize) -> String {
    let digits = uuid::Uuid::new_v4().simple().to_string();
    digits.chars().take(length).collect()
}

/// `JSON.parse(text)` of an object, and `None` for anything else. Around it JSON allows fewer kinds of space
/// than [`parse_json_line`] takes off, and no byte order mark.
pub(crate) fn parse_json_object(text: &str) -> Option<Map<String, Value>> {
    let trimmed = text.trim_matches([' ', '\t', '\r', '\n']);
    if js::trim(text) == trimmed {
        parse_json_line(trimmed)
    } else {
        None
    }
}

/// `src/main/fs/directory-move.ts`
pub trait DirectoryMoves: Send + Sync {
    /// `renameWithRetry(sourcePath, destinationPath)`
    fn rename_with_retry<'a>(
        &'a self,
        from: &'a str,
        to: &'a str,
    ) -> BoxFuture<'a, Result<(), DiskError>>;

    /// `TRANSIENT_HANDLE_CODES.has(code)`
    fn is_transient(&self, code: &str) -> bool;
}

/// `src/main/open-reads.ts` and `src/main/safe-write.ts`
pub trait AppFiles: Send + Sync {
    /// `readFileTracked(filePath)`
    fn read_file_tracked<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<String, DiskError>>;

    /// `openReadBlockingRename(filePath)`: until a write can go ahead.
    fn open_read_blocking_rename<'a>(&'a self, path: &'a str) -> BoxFuture<'a, ()>;

    /// `safeWriteJson(filePath, value, source)`, which blocks: whether it was written.
    fn safe_write_json(&self, path: &str, value: &Value, source: &'static str) -> bool;
}

/// What comes from outside.
pub struct WorktreesParts {
    /// Git, with the clock, the platform and the error reports it was given.
    pub git: Git,
    /// The disk.
    pub disk: Arc<dyn WorktreeDisk>,
    /// Where pull requests are looked up.
    pub pull_requests: Arc<dyn PullRequests>,
    /// How a folder is moved.
    pub directory_moves: Arc<dyn DirectoryMoves>,
    /// How the app reads and writes its small files.
    pub app_files: Arc<dyn AppFiles>,
    /// How the programs in a worktree are found, and ended.
    pub processes: Arc<dyn WorktreeProcesses>,
    /// Where what goes wrong is counted.
    pub telemetry: Arc<dyn Telemetry>,
    /// What copies a folder.
    pub copy_client: Arc<WorktreeCopyClient>,
    /// `worktreeFoldersOf(rows)`: every worktree folder these tasks name.
    pub worktree_folders_of: fn(&[Task]) -> HashSet<String>,
}

struct Inner {
    parts: WorktreesParts,
    remotes: RemotesCache,
    creations: CreationRegistry,
    running_scripts: RunningScripts,
    drains: Drains,
    /// When this run of the app began.
    started_at: i64,
    git_queues: GitQueues,
    remote_resolver: RwLock<Option<RemoteWorktreeResolver>>,
    removal_listeners: Mutex<RemovalListeners>,
    removal_reporter: ChokepointReporter,
    ownership_claim: Mutex<()>,
}

/// The worktrees of every project. A clone is the same one.
#[derive(Clone)]
pub struct Worktrees {
    inner: Arc<Inner>,
}

impl Worktrees {
    /// One for the whole app.
    #[must_use]
    pub fn new(parts: WorktreesParts) -> Self {
        let reports = Arc::clone(&parts.git.parts().reports);
        let started_at = parts.git.parts().clock.now_ms();
        let inner = Inner {
            parts,
            remotes: RemotesCache::default(),
            creations: CreationRegistry::default(),
            running_scripts: RunningScripts::default(),
            drains: Drains::default(),
            started_at,
            git_queues: GitQueues::default(),
            remote_resolver: RwLock::default(),
            removal_listeners: Mutex::default(),
            removal_reporter: ChokepointReporter::new("worktree_removal", reports),
            ownership_claim: Mutex::default(),
        };
        Self {
            inner: Arc::new(inner),
        }
    }

    pub(crate) fn parts(&self) -> &WorktreesParts {
        &self.inner.parts
    }

    /// The git it runs.
    #[must_use]
    pub fn git(&self) -> &Git {
        &self.inner.parts.git
    }

    pub(crate) fn platform(&self) -> Platform {
        self.git().parts().platform
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.git().parts().clock.now_ms()
    }

    /// `isShuttingDown()`
    pub(crate) fn is_shutting_down(&self) -> bool {
        self.git().parts().reports.is_shutting_down()
    }

    pub(crate) fn creations(&self) -> &CreationRegistry {
        &self.inner.creations
    }

    pub(crate) fn running_scripts(&self) -> &RunningScripts {
        &self.inner.running_scripts
    }

    /// When this run of the app began.
    pub(crate) fn started_at(&self) -> i64 {
        self.inner.started_at
    }

    pub(crate) fn drains(&self) -> &Drains {
        &self.inner.drains
    }

    pub(crate) fn remotes_cache(&self) -> &RemotesCache {
        &self.inner.remotes
    }

    pub(crate) fn git_queues(&self) -> &GitQueues {
        &self.inner.git_queues
    }

    pub(crate) fn remote_resolver(&self) -> &RwLock<Option<RemoteWorktreeResolver>> {
        &self.inner.remote_resolver
    }

    pub(crate) fn removal_listeners(&self) -> &Mutex<RemovalListeners> {
        &self.inner.removal_listeners
    }

    pub(crate) fn removal_reporter(&self) -> &ChokepointReporter {
        &self.inner.removal_reporter
    }

    /// Held while a token goes into a database and into its folder.
    pub(crate) fn ownership_claim(&self) -> MutexGuard<'_, ()> {
        lock(&self.inner.ownership_claim)
    }

    /// `fs.existsSync(path)`
    pub(crate) async fn exists(&self, path: &str) -> bool {
        let path = path.to_owned();
        self.on_disk(move |disk| disk.stat_path(&path).is_ok())
            .await
    }

    /// `gitAt(directory).raw(args)`
    pub(crate) async fn raw<Argument: AsRef<str>>(
        &self,
        directory: &str,
        args: &[Argument],
    ) -> Result<String, GitError> {
        self.git().git_at(directory).await?.raw(args).await
    }

    /// Does work that waits for the disk on a thread for that.
    pub(crate) async fn on_disk<Answer: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn WorktreeDisk) -> Answer + Send + 'static,
    ) -> Answer {
        let disk = Arc::clone(&self.parts().disk);
        blocking(move || work(&*disk)).await
    }
}

pub(crate) async fn blocking<Answer: Send + 'static>(
    work: impl FnOnce() -> Answer + Send + 'static,
) -> Answer {
    match tokio::task::spawn_blocking(carry_project_log_into(work)).await {
        Ok(answer) => answer,
        // The runtime ends before the work began, and with it this wait.
        Err(failure) if failure.is_cancelled() => std::future::pending().await,
        Err(failure) => std::panic::resume_unwind(failure.into_panic()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    use std::time::Duration;

    #[tokio::test]
    async fn a_panic_on_the_other_thread_goes_on_here() {
        let task = tokio::spawn(blocking(|| panic!("the disk is on fire")));
        let panic = task.await.unwrap_err().into_panic();
        assert_eq!(panic.downcast_ref(), Some(&"the disk is on fire"));
    }

    /// The app has ended its threads. The work never runs, and nobody gets an answer.
    #[test]
    fn work_that_never_began_answers_nobody() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let handle = runtime.handle().clone();
        // It waits until the threads are gone.
        runtime.shutdown_timeout(Duration::from_secs(60));
        let _guard = handle.enter();
        let work = Arc::new(());
        let held = Arc::clone(&work);
        let mut waiting = Box::pin(blocking(move || drop(held)));
        for _ in 0..3 {
            assert!((&mut waiting).now_or_never().is_none());
        }
        assert_eq!(Arc::strong_count(&work), 1, "the work was given up");
    }
}
