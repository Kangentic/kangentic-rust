//! Child processes as Node's `child_process` has them, behind a trait.
//!
//! The order and the meaning of the events is Node's: [`ChildEvent::Exit`] is the end of the process itself,
//! and [`ChildEvent::Close`] comes once its output has ended too, which a program it started can hold back.

#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "most of it is what libuv does on Windows only")
)]
mod launch;
mod system;
#[cfg(windows)]
mod windows;

#[cfg(test)]
pub(crate) mod fake;

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::shared::child_env::{Environment, process_environment};
use crate::text_enum::text_enum;

pub use system::SystemProcesses;
pub(crate) use system::{call_text, code_of, file_error, named_call};

/// An error of Node's: its message, and its `code` such as `ENOENT`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct NodeError {
    /// `error.message`
    pub message: String,
    /// `error.code`
    pub code: Option<String>,
}

text_enum! {
    /// The signals this app sends.
    pub enum Signal {
        Interrupt = "SIGINT",
        Terminate = "SIGTERM",
        Kill = "SIGKILL",
    }
}

text_enum! {
    /// `CliStopMode` of `src/main/pty/host/protocol.ts`: how much of a run ends, and how.
    pub enum CliStopMode {
        Tree = "tree",
        TreeNow = "treeNow",
        Process = "process",
    }
}

/// How a process ended: `code` when it ended by itself, `signal` when it was ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExitStatus {
    /// The exit code. A Windows code is a number without a sign, as in Node.
    pub code: Option<i64>,
    /// The name of the signal, such as `SIGTERM`.
    pub signal: Option<String>,
}

/// What a child tells, in the order it happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildEvent {
    /// `spawn`
    Spawned,
    /// `data` on `stdout`
    Stdout(Vec<u8>),
    /// `data` on `stderr`
    Stderr(Vec<u8>),
    /// `error` on `stdin`: the process stopped reading.
    StdinFailed(NodeError),
    /// `error`: it could not be started, or its host was lost.
    Failed(NodeError),
    /// `exit`
    Exit(ExitStatus),
    /// `close`: nothing comes after it.
    Close(ExitStatus),
}

/// A running child, as `CliChildProcess` of `off-main-cli.ts` without its events.
pub trait ChildHandle: Send + Sync {
    /// `pid`. `None` for one that did not start.
    fn pid(&self) -> Option<u32>;

    /// `exitCode` and `signalCode`. Both are missing while it runs.
    fn exit_status(&self) -> ExitStatus;

    /// `stdin.write(chunk)`. What a child no longer reads is dropped.
    fn write_stdin(&self, chunk: &[u8]);

    /// `stdin.end()`
    fn end_stdin(&self);

    /// `kill(signal)`: ends the process itself, not what it started. Whether there was one to end.
    fn kill(&self, signal: Signal) -> bool;

    /// Whether another process runs this child and stops it there, which is `stopTree` being there.
    fn is_hosted(&self) -> bool {
        false
    }

    /// `stopTree(mode)`, for a child that is hosted.
    fn stop_tree(&self, _mode: CliStopMode) {}
}

/// A child and what it tells. Dropping the events is `resume()`: its output is still read, and thrown away.
pub struct Child {
    /// To talk to it and to end it.
    pub handle: Arc<dyn ChildHandle>,
    /// What it tells.
    pub events: mpsc::UnboundedReceiver<ChildEvent>,
}

/// Where a child's output goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChildStdio {
    /// To [`ChildEvent`]s.
    #[default]
    Pipe,
    /// Nowhere.
    Ignore,
}

/// `OffMainCliOptions` and `OffMainSpawnOptions`, which are options of Node's `spawn` and four of the app's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnOptions {
    /// The folder it starts in. This process's own when it is missing.
    pub cwd: Option<String>,
    /// Its whole environment.
    pub env: Environment,
    /// Run the command as a line of the platform's shell.
    pub shell: bool,
    /// Lead a process group of its own.
    pub detached: bool,
    /// See [`ChildStdio`].
    pub stdio: ChildStdio,
    /// Show no console window on Windows, as the original asks for it. Here none shows either way, because this app
    /// has no console that a program could use instead.
    pub windows_hide: bool,
    /// Leave it running when the app quits.
    pub outlives_app: bool,
    /// A file it reads as its stdin.
    pub stdin_file: Option<String>,
    /// The user wrote the command, so it may start this very app.
    pub user_command: bool,
    /// The arguments are already quoted for Windows.
    pub windows_verbatim_arguments: bool,
    /// In a development build, who asked for it.
    pub caller: Option<String>,
}

impl Default for SpawnOptions {
    /// Piped, hidden, no shell, in this process's folder and environment.
    fn default() -> Self {
        Self {
            cwd: None,
            env: process_environment(),
            shell: false,
            detached: false,
            stdio: ChildStdio::Pipe,
            windows_hide: true,
            outlives_app: false,
            stdin_file: None,
            user_command: false,
            windows_verbatim_arguments: false,
            caller: None,
        }
    }
}

/// Whom a signal goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalTarget {
    /// One process.
    Process(u32),
    /// A process group, by the process that leads it. There are none on Windows.
    Group(u32),
}

/// Why a signal did not arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignalError {
    /// `ESRCH`
    #[error("kill ESRCH")]
    NoSuchProcess,
    /// `EPERM`
    #[error("kill EPERM")]
    NotPermitted,
}

/// The computer's processes.
pub trait Processes: Send + Sync {
    /// `spawn(command, args, options)`. One that cannot start is a child too, whose first event is
    /// [`ChildEvent::Failed`] and whose last is [`ChildEvent::Close`].
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child;

    /// `process.kill(pid, signal)`. No signal only asks whether the process is there.
    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError>;

    /// `taskkill /pid N /T /F`: ends a process on Windows, and all it started. The child is that run. It tells the exit code of
    /// `taskkill`: 0 when the process was ended, 128 when it was not there, and 1 when it may not be ended.
    ///
    /// The real one starts no `taskkill` (see [`SystemProcesses`]), and whatever wraps it has to hand this on. The line below is
    /// what a double writes down, as the original's tests have it.
    fn end_tree(&self, pid: u32) -> Child {
        let args = ["/pid", &pid.to_string(), "/T", "/F"].map(str::to_owned);
        let options = SpawnOptions {
            stdio: ChildStdio::Ignore,
            ..SpawnOptions::default()
        };
        self.spawn("taskkill", &args, &options)
    }
}
