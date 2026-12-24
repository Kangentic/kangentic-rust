//! What every module here needs of the app: where programs run, the disk, and who hears of a failure.

use std::io;
use std::sync::{Arc, RwLock};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::ReadEnvironment;
use kangentic_agent_common::agent::which::ProgramLookup;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::shared::cached_singleton::CachedSingleton;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics_push::analytics::handled_report::{ChokepointReporter, ErrorReports};

use crate::branch_adds_nothing::AddsNothing;
use crate::fetch_throttle::Fetches;
use crate::git_read_queue::GitReadQueue;
use crate::git_worktree_report::GIT_WORKTREE_SOURCE;
use crate::line_count::line_count_client::{LineCountClient, StartLineCountWorker};
use crate::remote_git::RemoteGitResolver;
use crate::spawn_with_abort::ResolveShellLaunch;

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
    /// `which`
    pub look_up: ProgramLookup,
    /// `Date.now()`
    pub clock: Arc<dyn Clock>,
    /// Where a failure is reported that nobody is shown.
    pub reports: Arc<dyn ErrorReports>,
    /// Starts the worker that counts the lines of many files.
    pub start_line_count_worker: StartLineCountWorker,
    /// When it may start again. Made with [`crate::line_count::line_count_client::line_count_policy_options`].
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
    adds_nothing: AddsNothing,
    installed_version: CachedSingleton<String, ()>,
    reporter: Arc<ChokepointReporter>,
    line_counts: LineCountClient,
}

impl Git {
    /// Git over the app's own parts.
    #[must_use]
    pub fn new(parts: GitParts) -> Self {
        let reporter = Arc::new(ChokepointReporter::new(
            GIT_WORKTREE_SOURCE,
            Arc::clone(&parts.reports),
        ));
        Self {
            inner: Arc::new(Inner {
                remote: RwLock::new(None),
                reads: GitReadQueue::default(),
                fetches: Fetches::default(),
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
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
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
    let text = match code {
        "ENOENT" => "no such file or directory",
        "ENOTDIR" => "not a directory",
        "EACCES" => "permission denied",
        "EPERM" => "operation not permitted",
        "EBUSY" => "resource busy or locked",
        "EISDIR" => "illegal operation on a directory",
        "ELOOP" => "too many symbolic links encountered",
        "EMFILE" => "too many open files",
        "ENAMETOOLONG" => "name too long",
        "EINVAL" => "invalid argument",
        "EIO" => "i/o error",
        _ => "unknown error",
    };
    NodeError {
        message: format!("{code}: {text}, {call} '{path}'"),
        code: Some(code.to_owned()),
    }
}

/// `uv_translate_sys_error`, for what the disk answers.
#[cfg(windows)]
fn code_of(error: &io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(2 | 3 | 15 | 123 | 126 | 161 | 203 | 267 | 4392) => "ENOENT",
        Some(1) => "EISDIR",
        Some(4) => "EMFILE",
        Some(5 | 1314) => "EPERM",
        Some(740 | 998) => "EACCES",
        Some(32 | 33 | 231) => "EBUSY",
        Some(80 | 183) => "EEXIST",
        Some(145) => "ENOTEMPTY",
        Some(39 | 82 | 112 | 277 | 1100) => "ENOSPC",
        Some(19) => "EROFS",
        Some(17) => "EXDEV",
        Some(206) => "ENAMETOOLONG",
        Some(1921) => "ELOOP",
        Some(13 | 87 | 122 | 1464) => "EINVAL",
        Some(8 | 14) => "ENOMEM",
        Some(23 | 1117) => "EIO",
        None => code_of_kind(error.kind()),
        Some(_) => "UNKNOWN",
    }
}

#[cfg(unix)]
fn code_of(error: &io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(libc::ENOENT) => "ENOENT",
        Some(libc::ENOTDIR) => "ENOTDIR",
        Some(libc::EISDIR) => "EISDIR",
        Some(libc::EACCES) => "EACCES",
        Some(libc::EPERM) => "EPERM",
        Some(libc::EBUSY) => "EBUSY",
        Some(libc::EEXIST) => "EEXIST",
        Some(libc::ENOTEMPTY) => "ENOTEMPTY",
        Some(libc::ENOSPC) => "ENOSPC",
        Some(libc::EROFS) => "EROFS",
        Some(libc::EXDEV) => "EXDEV",
        Some(libc::ENAMETOOLONG) => "ENAMETOOLONG",
        Some(libc::ELOOP) => "ELOOP",
        Some(libc::EMFILE) => "EMFILE",
        Some(libc::ENFILE) => "ENFILE",
        Some(libc::EINVAL) => "EINVAL",
        Some(libc::ENOMEM) => "ENOMEM",
        Some(libc::EIO) => "EIO",
        None => code_of_kind(error.kind()),
        Some(_) => "UNKNOWN",
    }
}

/// For an error no system call made.
fn code_of_kind(kind: io::ErrorKind) -> &'static str {
    match kind {
        io::ErrorKind::NotFound => "ENOENT",
        io::ErrorKind::NotADirectory => "ENOTDIR",
        io::ErrorKind::PermissionDenied => "EACCES",
        _ => "UNKNOWN",
    }
}
