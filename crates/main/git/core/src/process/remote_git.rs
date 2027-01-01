//! `remote-git.ts`: git for a folder that is on another computer.

use std::error::Error;
use std::fmt;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use futures_util::future::BoxFuture;

use crate::error::{Cause, GitError, source_of};
use crate::git::Git;
use crate::history::git_object_reader::{GitObjectRead, GitObjectReadOptions};

/// `RemoteGitResult`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteGitResult {
    /// The exit code.
    pub code: i64,
    /// What git printed, byte for byte.
    pub stdout: Vec<u8>,
    /// What it printed as errors.
    pub stderr: String,
}

/// `RemoteWorkingFile`
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteWorkingFile {
    /// The whole file.
    Bytes {
        /// What is in it.
        bytes: Vec<u8>,
        /// When it changed last.
        mtime_ms: f64,
    },
    /// It is over the limit.
    TooLarge {
        /// How big it is.
        size: u64,
        /// When it changed last.
        mtime_ms: f64,
    },
    /// It is not there.
    Missing,
}

/// `RemoteLineCount`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteLineCount {
    /// The lines of a new file.
    pub insertions: u64,
    /// It holds no text.
    pub binary: bool,
}

/// An answer that is on its way from the other computer.
pub type RemoteAnswer<'a, T> = BoxFuture<'a, Result<T, GitError>>;

/// `RemoteGitRunner`: git in one folder of another computer.
pub trait RemoteGitRunner: Send + Sync {
    /// `run(args, { timeoutMs })`
    fn run<'a>(
        &'a self,
        args: &'a [String],
        timeout: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult>;

    /// `readObject(objectName, options)`
    fn read_object<'a>(
        &'a self,
        object_name: &'a str,
        options: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead>;

    /// `readWorkingFile(relativePath, maxBytes)`
    fn read_working_file<'a>(
        &'a self,
        relative_path: &'a str,
        max_bytes: u64,
    ) -> RemoteAnswer<'a, RemoteWorkingFile>;

    /// `countUntracked(relativePaths)`: one count for each path, in their order.
    fn count_untracked<'a>(
        &'a self,
        relative_paths: &'a [String],
    ) -> RemoteAnswer<'a, Vec<RemoteLineCount>>;

    /// `fingerprint()`: a text that changes when the working tree does.
    fn fingerprint(&self) -> RemoteAnswer<'_, String>;
}

/// `RemoteGitUnavailableError`: the other computer cannot be reached.
#[derive(Debug, Clone)]
pub struct RemoteGitUnavailableError {
    message: String,
    cause: Option<Cause>,
}

impl RemoteGitUnavailableError {
    /// `error.name`
    pub const NAME: &'static str = "RemoteGitUnavailableError";

    /// `new RemoteGitUnavailableError(message, { cause })`
    #[must_use]
    pub fn new(message: impl Into<String>, cause: Option<Cause>) -> Self {
        Self {
            message: message.into(),
            cause,
        }
    }
}

impl fmt::Display for RemoteGitUnavailableError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for RemoteGitUnavailableError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        source_of(self.cause.as_ref())
    }
}

/// `RemoteGitResolver`: the runner for a folder, or `None` for one on this computer.
pub type RemoteGitResolver = Arc<dyn Fn(&str) -> Option<Arc<dyn RemoteGitRunner>> + Send + Sync>;

impl Git {
    /// `setRemoteGitResolver(next)`
    pub fn set_remote_git_resolver(&self, next: Option<RemoteGitResolver>) {
        *self
            .remote_resolver()
            .write()
            .unwrap_or_else(PoisonError::into_inner) = next;
    }

    /// `remoteGitRunnerFor(directory)`
    #[must_use]
    pub fn remote_git_runner_for(&self, directory: &str) -> Option<Arc<dyn RemoteGitRunner>> {
        let resolver = self
            .remote_resolver()
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        resolver(directory)
    }
}
