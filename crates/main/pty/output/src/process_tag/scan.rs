//! What a process reader answers.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// What a process is, where that keeps it running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProcessRole {
    /// It has a window the user can see.
    VisibleApp,
    /// A tmux server.
    Multiplexer,
    /// The process behind a Windows console, which says nothing about who uses its parent.
    ConsoleHost,
}

/// The memory a process has committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommitRead {
    /// The scan did not ask, or the process is not the caller's to measure.
    #[default]
    NotRead,
    /// The scan asked, and Windows did not answer.
    Unreadable,
    Bytes(u64),
}

/// A process and the moment it was made, so a pid the system handed on is not taken for the same process.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// When it was made, in the form its system reads. Empty when it could not be read.
    pub start_key: String,
}

/// One process of a scan.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScannedProcess {
    pub pid: u32,
    pub parent_pid: u32,
    /// See [`ProcessIdentity::start_key`].
    pub start_key: String,
    /// When it was made, in milliseconds since 1970, where the parent's pid may be a reused one (Windows).
    pub started_at_ms: Option<i64>,
    /// The tag's value. An empty text is a tag somebody cleared.
    pub tag: Option<String>,
    /// macOS hid the environment of one of Apple's own programs.
    pub environment_withheld: bool,
    pub environment_unreadable: bool,
    pub working_directory: Option<String>,
    /// It is ending, and the system still lists it.
    pub exited: bool,
    pub role: Option<ProcessRole>,
    pub commit: CommitRead,
}

impl ScannedProcess {
    #[must_use]
    pub fn identity(&self) -> ProcessIdentity {
        ProcessIdentity {
            pid: self.pid,
            start_key: self.start_key.clone(),
        }
    }

    pub(crate) fn has_tag(&self, task_id: &str) -> bool {
        self.tag.as_deref() == Some(task_id)
    }
}

/// What to read on top of the usual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScanOptions {
    /// Read each process's committed memory. Windows only.
    pub read_commit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessScan {
    pub processes: Vec<ScannedProcess>,
    /// How many of the user's own processes hid their environment.
    pub unreadable_count: u32,
}

/// The step of a scan that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanStep {
    ProcessList,
    WindowList,
    ConnectionList,
}

/// How a tool failed. It is sent with a report, so it never holds what the tool printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolFailureCause {
    SpawnError,
    ExitCode,
    Signal,
    Timeout,
}

impl ToolFailureCause {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SpawnError => "spawn_error",
            Self::ExitCode => "exit_code",
            Self::Signal => "signal",
            Self::Timeout => "timeout",
        }
    }
}

/// Why a reader has no answer. The text stays in the local log. Only the step and the cause are reported.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ReaderError {
    pub step: Option<ScanStep>,
    pub cause: Option<ToolFailureCause>,
    message: String,
}

impl ReaderError {
    /// A failure outside the steps that have a name.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            step: None,
            cause: None,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn at(step: ScanStep, cause: Option<ToolFailureCause>, message: impl Into<String>) -> Self {
        Self {
            step: Some(step),
            cause,
            message: message.into(),
        }
    }
}

/// Runs a program once, and gives what it printed.
pub trait ToolRunner {
    /// # Errors
    /// How the program failed. It has `timeout_ms` to finish.
    fn run(
        &self,
        program: &str,
        arguments: &[&str],
        timeout_ms: u64,
    ) -> Result<String, ToolFailureCause>;
}

/// A client on this computer and the listener it is connected to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalConnection {
    pub listener_pid: u32,
    pub client_pid: u32,
}

/// Pids only: no address or port leaves a reader.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalConnectionRead {
    pub pairs: Vec<LocalConnection>,
    pub listening_pids: Vec<u32>,
}

/// How hard to stop a process. Windows has one way for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KillStrength {
    Graceful,
    Force,
}

/// Looks at the computer's processes, and stops the ones it is told to.
pub trait ProcessReader {
    /// # Errors
    /// The reader cannot work on this computer at all.
    fn ready(&self) -> Result<(), ReaderError> {
        Ok(())
    }

    /// # Errors
    /// A step of the scan failed, so there is no table to decide from.
    fn scan(&self, options: ScanOptions) -> Result<ProcessScan, ReaderError>;

    /// Stops `target` if it is still the process the scan saw. Says whether it was told to stop.
    fn kill(&self, target: &ScannedProcess, strength: KillStrength) -> bool;

    /// A short name for each process it can still read. See [`super::label`].
    fn describe(&self, targets: &[&ScannedProcess]) -> HashMap<u32, String>;

    /// Whether the process still runs, or `None` when nothing proves it either way.
    fn is_running(&self, target: &ProcessIdentity) -> Option<bool>;

    /// Which of `clients` hold a connection to one of `listeners`, on this computer.
    ///
    /// # Errors
    /// The list of connections could not be read.
    fn connections(
        &self,
        listeners: &[&ScannedProcess],
        clients: &[&ScannedProcess],
    ) -> Result<LocalConnectionRead, ReaderError>;
}

/// The processes `is_seed` picks and everything under them, by where they are in `processes`.
pub fn seeds_and_descendants(
    processes: &[ScannedProcess],
    is_seed: impl Fn(&ScannedProcess) -> bool,
) -> Vec<usize> {
    let mut children: HashMap<u32, Vec<usize>> = HashMap::new();
    for (index, scanned) in processes.iter().enumerate() {
        children.entry(scanned.parent_pid).or_default().push(index);
    }
    let mut queue: Vec<usize> = (0..processes.len())
        .filter(|&index| is_seed(&processes[index]))
        .collect();
    let mut seen = HashSet::new();
    let mut reached = Vec::new();
    let mut cursor = 0;
    while let Some(&next) = queue.get(cursor) {
        cursor += 1;
        if !seen.insert(next) {
            continue;
        }
        reached.push(next);
        let pid = processes[next].pid;
        let under = children.get(&pid).into_iter().flatten();
        queue.extend(under.filter(|&&child| processes[child].pid != pid));
    }
    reached
}
