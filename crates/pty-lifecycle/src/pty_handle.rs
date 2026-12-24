//! A running terminal, as the code that starts and ends one sees it.

use thiserror::Error;

/// Names one terminal. The host client counts them up and never uses a number again, so two handles with the
/// same id are the same terminal, which a session id does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PtyId(pub u64);

/// Why a terminal could not be ended.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct PtyKillError {
    /// The system's name for the error, such as `ESRCH`.
    pub code: Option<String>,
    pub message: String,
}

/// A terminal in the host. Each call sends a command and does not wait for it.
pub trait PtyHandle {
    fn pty_id(&self) -> PtyId;

    /// The shell's process id on this computer. `None` for a terminal on another host: no number may stand in
    /// for it, because 0 and -1 name whole groups of processes to a kill.
    fn pid(&self) -> Option<u32>;

    fn columns(&self) -> u32;

    fn rows(&self) -> u32;

    fn write(&self, data: &str);

    fn resize(&self, columns: u32, rows: u32);

    /// # Errors
    /// When the terminal could not be ended, such as one that is gone.
    fn kill(&self) -> Result<(), PtyKillError>;

    /// From here on, what somebody types into this terminal is dropped. What the app writes still arrives.
    fn seal_user_input(&self);
}

/// Ends a subscription to a terminal's output or exit. Dropping it without a call leaves the subscription on,
/// as in the original.
pub type PtyDisposable = Box<dyn FnOnce()>;
