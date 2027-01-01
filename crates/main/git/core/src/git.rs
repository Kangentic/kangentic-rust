//! What every module here needs of the app: where programs run, the disk, and who hears of a failure.

use std::io;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::agent::cli::which::ProgramLookup;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::shared::cached_singleton::CachedSingleton;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::handled_report::{ChokepointReporter, ErrorReports};
use kangentic_remote_link::node_error;
#[cfg(windows)]
use kangentic_shared_domain::file_call::system_error;
use tokio::task::JoinHandle;

use crate::diff::line_count::line_count_client::{LineCountClient, StartLineCountWorker};
use crate::history::branch_adds_nothing::AddsNothing;
use crate::process::fetch_throttle::{FETCH_TIMEOUT, Fetches};
use crate::process::git_read_queue::GitReadQueue;
use crate::process::remote_git::RemoteGitResolver;
use crate::process::spawn_with_abort::ResolveShellLaunch;
use crate::worktree::git_worktree_report::GIT_WORKTREE_SOURCE;
#[cfg(windows)]
use crate::worktree::windows_error_codes::code_of_windows_error;

/// What a [`Git`] is made of.
pub struct GitParts {
    /// Where programs are started.
    pub off_main: Arc<OffMain>,
    /// The disk.
    pub files: Arc<dyn Files>,
    /// The platform both are on.
    pub platform: Platform,
    /// `process.env`
    pub environment: ReadEnvironment,
    /// `process.cwd()`. `None` when the folder is gone.
    pub current_directory: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// `which`
    pub look_up: ProgramLookup,
    /// `Date.now()`
    pub clock: Arc<dyn Clock>,
    /// Where a failure is reported that nobody is shown.
    pub reports: Arc<dyn ErrorReports>,
    /// Starts the worker that counts the lines of many files.
    pub start_line_count_worker: StartLineCountWorker,
    /// When it may start again. Made with [`crate::diff::line_count::line_count_client::line_count_policy_options`].
    pub line_count_policy: UtilityRestartPolicy,
    /// `resolveShellLaunch`
    pub resolve_shell_launch: ResolveShellLaunch,
}

/// Git, as this app runs it. The app has one, and every clone is that one.
#[derive(Clone)]
pub struct Git {
    inner: Arc<Inner>,
}

struct Inner {
    parts: GitParts,
    remote: RwLock<Option<RemoteGitResolver>>,
    reads: GitReadQueue,
    fetches: Fetches,
    fetch_timeout: Duration,
    adds_nothing: AddsNothing,
    installed_version: CachedSingleton<String, ()>,
    reporter: Arc<ChokepointReporter>,
    line_counts: LineCountClient,
}

impl Git {
    /// Git over the app's own parts.
    #[must_use]
    pub fn new(parts: GitParts) -> Self {
        Self::waiting_for_origin(parts, FETCH_TIMEOUT)
    }

    /// The same, where the fetch of a branch may take this long. The app's limit is a real 15 seconds, and a test
    /// that starts a real git beside many others needs more.
    #[must_use]
    pub fn waiting_for_origin(parts: GitParts, fetch_timeout: Duration) -> Self {
        let reporter = Arc::new(ChokepointReporter::new(
            GIT_WORKTREE_SOURCE,
            Arc::clone(&parts.reports),
        ));
        Self {
            inner: Arc::new(Inner {
                remote: RwLock::new(None),
                reads: GitReadQueue::default(),
                fetches: Fetches::default(),
                fetch_timeout,
                adds_nothing: AddsNothing::default(),
                installed_version: CachedSingleton::new(),
                line_counts: LineCountClient::new(
                    Arc::clone(&parts.start_line_count_worker),
                    parts.line_count_policy.clone(),
                    Arc::clone(&reporter),
                ),
                reporter,
                parts,
            }),
        }
    }

    /// What it was made of.
    #[must_use]
    pub fn parts(&self) -> &GitParts {
        &self.inner.parts
    }

    /// `gitWorktreeReporter`
    #[must_use]
    pub fn worktree_reporter(&self) -> &Arc<ChokepointReporter> {
        &self.inner.reporter
    }

    /// `lineCountClient`. The app disposes of it when it quits.
    #[must_use]
    pub fn line_count_client(&self) -> &LineCountClient {
        &self.inner.line_counts
    }

    pub(crate) fn platform(&self) -> Platform {
        self.inner.parts.platform
    }

    pub(crate) fn remote_resolver(&self) -> &RwLock<Option<RemoteGitResolver>> {
        &self.inner.remote
    }

    pub(crate) fn reads(&self) -> &GitReadQueue {
        &self.inner.reads
    }

    pub(crate) fn fetches(&self) -> &Fetches {
        &self.inner.fetches
    }

    pub(crate) fn fetch_timeout(&self) -> Duration {
        self.inner.fetch_timeout
    }

    pub(crate) fn adds_nothing(&self) -> &AddsNothing {
        &self.inner.adds_nothing
    }

    pub(crate) fn installed_version(&self) -> &CachedSingleton<String, ()> {
        &self.inner.installed_version
    }

    /// Work on the disk, off the threads that must not wait for it.
    pub(crate) async fn on_disk<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Files) -> T + Send + 'static,
    ) -> T {
        on_disk(&self.inner.parts.files, work).await
    }
}

/// [`Git::on_disk`] for what has a disk and no git.
pub(crate) async fn on_disk<T: Send + 'static>(
    files: &Arc<dyn Files>,
    work: impl FnOnce(&dyn Files) -> T + Send + 'static,
) -> T {
    let files = Arc::clone(files);
    blocking(move || work(&*files)).await
}

/// Work that blocks, off the threads that must not wait for it.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    joined(tokio::task::spawn_blocking(work)).await
}

/// What a task gives. Its panic goes on here.
pub(crate) async fn joined<T>(task: JoinHandle<T>) -> T {
    match task.await {
        Ok(value) => value,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // The runtime is shutting down, so nothing waits for this any more.
            Err(_) => std::future::pending().await,
        },
    }
}

/// An error of the disk's as Node words it: `ENOENT: no such file or directory, stat 'x'`.
pub(crate) fn node_error(error: &io::Error, call: &str, path: &str) -> NodeError {
    let code = code_of(error);
    let text = match code.as_str() {
        "UNKNOWN" => "unknown error",
        "ECHARSET" => "invalid Unicode character",
        "EFTYPE" => "inappropriate file type or format",
        "EOF" => "end of file",
        code => node_error::text_of(code).unwrap_or(code),
    };
    NodeError {
        message: format!("{code}: {text}, {call} '{path}'"),
        code: Some(code),
    }
}

/// `error.code`
#[cfg(windows)]
fn code_of(error: &io::Error) -> String {
    match system_error(error).raw_os_error() {
        Some(number) => code_of_windows_error(number)
            .unwrap_or("UNKNOWN")
            .to_owned(),
        // No system call made it.
        None => node_error::code_of(error),
    }
}

/// A number the system has no name for here is `Unknown system error -N`.
#[cfg(unix)]
fn code_of(error: &io::Error) -> String {
    node_error::code_of(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words are libuv's, which `util.getSystemErrorMap()` lists.
    #[test]
    fn words_an_error_of_the_disk_as_node_does() {
        let cases = if cfg!(windows) {
            vec![
                (145, "ENOTEMPTY: directory not empty, open 'a'"),
                (112, "ENOSPC: no space left on device, open 'a'"),
                (31, "EIO: i/o error, open 'a'"),
                (64, "ECONNRESET: connection reset by peer, open 'a'"),
                (1113, "ECHARSET: invalid Unicode character, open 'a'"),
                (193, "EFTYPE: inappropriate file type or format, open 'a'"),
                (109, "EOF: end of file, open 'a'"),
                (4390, "UNKNOWN: unknown error, open 'a'"),
            ]
        } else {
            vec![
                (17, "EEXIST: file already exists, open 'a'"),
                (28, "ENOSPC: no space left on device, open 'a'"),
                (
                    4095,
                    "Unknown system error -4095: Unknown system error -4095, open 'a'",
                ),
            ]
        };
        for (number, message) in cases {
            let error = node_error(&io::Error::from_raw_os_error(number), "open", "a");
            assert_eq!(error.message, message);
            // The disk words its errors, and the number stays the one of the system.
            let worded = io::Error::from_raw_os_error(number);
            let worded = kangentic_shared_domain::file_call::with_text(worded, "w".to_owned());
            assert_eq!(node_error(&worded, "open", "a").message, message);
        }
        let error = node_error(&io::ErrorKind::NotADirectory.into(), "stat", "a/b");
        assert_eq!(error.message, "ENOTDIR: not a directory, stat 'a/b'");
        assert_eq!(error.code.as_deref(), Some("ENOTDIR"));
    }

    /// A test of this crate that fails inside such work fails with its own words, and does not hang.
    #[tokio::test]
    async fn a_panic_goes_on_to_whoever_waits() {
        let work = blocking(|| -> u8 { panic!("the work failed") });
        let panic = tokio::spawn(work).await.unwrap_err().into_panic();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"the work failed"));
    }

    /// The runtime ends while somebody waits: neither an answer nor a panic comes of it.
    #[tokio::test]
    async fn a_task_that_was_called_off_gives_nothing() {
        let task = tokio::spawn(std::future::pending::<()>());
        task.abort();
        let waited = tokio::time::timeout(Duration::from_millis(50), joined(task)).await;
        assert!(waited.is_err());
    }
}
