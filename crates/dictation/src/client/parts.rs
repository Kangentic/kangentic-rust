//! What the client needs from outside: a process, and what the app shares between its workers.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncRead;
use tokio::sync::mpsc;

use crate::messages::{WorkerReply, WorkerRequest};

pub struct ClientParts {
    pub launcher: Arc<dyn WorkerLauncher>,
    pub policy: Arc<dyn RestartPolicy>,
    pub memory: WorkerMemory,
}

pub trait WorkerLauncher: Send + Sync {
    fn launch(&self) -> io::Result<StartedWorker>;
}

pub struct StartedWorker {
    pub process: Arc<dyn WorkerProcess>,
    /// Ends with [`WorkerEvent::Exited`].
    pub events: mpsc::UnboundedReceiver<WorkerEvent>,
    pub stderr: Option<WorkerStderr>,
}

pub type WorkerStderr = Box<dyn AsyncRead + Send + Unpin>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerEvent {
    Reply(WorkerReply),
    Exited(Option<i64>),
}

/// The worker's process. Neither call waits.
pub trait WorkerProcess: Send + Sync {
    fn id(&self) -> Option<u32>;
    /// A request to a process that is gone is lost. Its exit is what tells.
    fn send(&self, request: WorkerRequest);
    fn kill(&self);
}

/// Decides whether a crashed worker may start again: `UtilityRestartPolicy`, for the service
/// `kangentic-dictation` with at most 3 crashes.
pub trait RestartPolicy: Send + Sync {
    /// It crashed too often, and none is started for now.
    fn is_exhausted(&self) -> bool;
    /// False when it gave up, and for a moment after each crash.
    fn may_start(&self) -> bool;
    /// How the last one ended, such as `exited with code 1`.
    fn last_crash(&self) -> Option<String>;
    /// The process could not be started. It counts as a crash.
    fn start_failed(&self);
    fn begin_run(&self) -> Arc<dyn WorkerRun>;
}

/// One run of the worker, with what it wrote to stderr: a `StderrTail`.
pub trait WorkerRun: Send + Sync {
    /// Reads stderr to its end. A worker whose stderr nobody reads gets stuck.
    fn capture_stderr(&self, stderr: WorkerStderr);
    /// The lines so far that say the worker's own thread was held up.
    fn held_lines(&self) -> usize;
    /// The lines so far that say the system did not run the worker.
    fn not_scheduled_lines(&self) -> usize;
    fn crashed(&self, exit_code: Option<i64>);
}

/// How much memory a worker may hold: `commit-ceiling.ts`.
pub struct WorkerMemory {
    /// The bytes a process has committed. `None` when they cannot be read.
    pub committed_bytes: Box<dyn Fn(u32) -> Option<u64> + Send + Sync>,
    pub ceiling_bytes: u64,
    /// How long a worker above the ceiling may idle.
    pub heavy_idle_limit: Duration,
}
