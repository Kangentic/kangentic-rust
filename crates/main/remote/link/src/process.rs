//! Starting a program, behind a trait: a test passes a fake, and only `ssh` and a host's shell are ever real.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use indexmap::IndexMap;
use tokio::sync::mpsc;

use crate::error::RemoteError;

/// Gives the whole environment of a program that is started now.
pub type ProgramEnv = Arc<dyn Fn() -> IndexMap<String, String> + Send + Sync>;

/// What a started program reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramInput {
    /// Nothing: it gets no input at all.
    Closed,
    /// What is written to [`RunningProgram::input`].
    Written,
    /// A file, which the program reads itself.
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramStart {
    pub program: String,
    pub args: Vec<String>,
    /// The folder it starts in. `None` is this program's own.
    pub folder: Option<String>,
    /// Its whole environment.
    pub env: IndexMap<String, String>,
    pub input: ProgramInput,
    /// Whether its standard output is read. Its error output always is.
    pub reads_output: bool,
    /// It leads a process group of its own, and stopping it stops the group.
    pub leads_group: bool,
}

/// How a program ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramExit {
    Code(i64),
    /// The signal's name, such as `SIGKILL`.
    Signal(String),
}

impl ProgramExit {
    /// The exit code, or `None` for a program a signal ended.
    #[must_use]
    pub const fn code(&self) -> Option<i64> {
        match self {
            Self::Code(code) => Some(*code),
            Self::Signal(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProgramEvent {
    Output(Bytes),
    ErrorOutput(Bytes),
    /// The program will print no more on its standard output.
    OutputEnded,
    /// The program will print no more on its error output.
    ErrorOutputEnded,
    /// The program ended. A child it left behind can still hold its output open.
    Exited(ProgramExit),
    /// The program ended and all of its output was read. Nothing follows.
    Closed(ProgramExit),
    /// The program could not be started, or not be waited for. Nothing follows.
    Failed(RemoteError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopMode {
    /// Ask, then make sure.
    Tree,
    /// End the program and all it started, now.
    TreeNow,
}

/// Ends a started program and what it started.
pub trait ProgramStop: Send + Sync {
    fn stop(&self, mode: StopMode);
}

/// What is written to a program, in order.
#[derive(Debug, Clone)]
pub struct ProgramWriter {
    pieces: mpsc::UnboundedSender<ProgramWrite>,
    waiting_bytes: Arc<AtomicUsize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramWrite {
    Bytes(Bytes),
    /// No more input.
    End,
}

/// The other end of a [`ProgramWriter`]: what the program has to be given.
#[derive(Debug)]
pub struct ProgramWrites {
    pieces: mpsc::UnboundedReceiver<ProgramWrite>,
    waiting_bytes: Arc<AtomicUsize>,
}

impl ProgramWriter {
    #[must_use]
    pub fn new() -> (Self, ProgramWrites) {
        let (sender, receiver) = mpsc::unbounded_channel();
        let waiting_bytes = Arc::new(AtomicUsize::new(0));
        let writes = ProgramWrites {
            pieces: receiver,
            waiting_bytes: Arc::clone(&waiting_bytes),
        };
        (
            Self {
                pieces: sender,
                waiting_bytes,
            },
            writes,
        )
    }

    /// Write bytes. A program that is gone loses them, and its end is an event of its own.
    pub fn write(&self, bytes: Bytes) {
        self.waiting_bytes.fetch_add(bytes.len(), Ordering::Relaxed);
        let _ = self.pieces.send(ProgramWrite::Bytes(bytes));
    }

    pub fn end(&self) {
        let _ = self.pieces.send(ProgramWrite::End);
    }

    /// Bytes the program has not taken yet.
    #[must_use]
    pub fn waiting_bytes(&self) -> usize {
        self.waiting_bytes.load(Ordering::Relaxed)
    }
}

impl ProgramWrites {
    /// The next piece, or `None` once the writer is gone.
    pub async fn next(&mut self) -> Option<ProgramWrite> {
        self.pieces.recv().await
    }

    /// The next piece if one is waiting.
    pub fn try_next(&mut self) -> Option<ProgramWrite> {
        self.pieces.try_recv().ok()
    }

    /// The program took this many bytes.
    pub fn taken(&self, bytes: usize) {
        self.waiting_bytes.fetch_sub(bytes, Ordering::Relaxed);
    }
}

/// A program that was started.
pub struct RunningProgram {
    /// What it does, in order. The channel is bounded, so a program whose output nobody reads waits.
    pub events: mpsc::Receiver<ProgramEvent>,
    /// Set for [`ProgramInput::Written`].
    pub input: Option<ProgramWriter>,
    pub stop: Arc<dyn ProgramStop>,
}

pub trait ProgramStarter: Send + Sync {
    /// Start a program. It needs a Tokio runtime.
    ///
    /// # Errors
    /// When the program cannot be started, worded as Node does: `spawn ssh ENOENT`. A starter that does not
    /// wait for the start gives the same error as a [`ProgramEvent::Failed`].
    fn start(&self, start: ProgramStart) -> Result<RunningProgram, RemoteError>;
}
