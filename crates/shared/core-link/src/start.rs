//! Finding the process a window needs, or starting it.

use std::io;
use std::process::{Command, Stdio};
use std::time::Duration;

use kangentic_run_guard::RunGuard;
use tokio::time::Instant;

use crate::error::LinkError;
use crate::message::Role;
use crate::window::Window;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as platform;
#[cfg(windows)]
use self::windows as platform;

const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// Connect to the process in this role, and call `start` first when there is none.
///
/// Two windows can both find none and both start one. The second process fails to
/// [`claim`](crate::claim) and ends, and both windows reach the first.
///
/// `start` runs where it may block, because Windows makes a new process on the calling thread. `wait` begins anew once it
/// is done.
///
/// # Errors
/// Whatever `start` failed with. After `wait`, [`LinkError::NotRunning`] when there is still none, or
/// [`LinkError::ConnectionLost`] when there is one that did not answer.
pub async fn find_or_start(
    guard: &RunGuard,
    role: Role,
    wait: Duration,
    start: impl FnOnce() -> io::Result<()> + Send + 'static,
) -> Result<Window, LinkError> {
    let mut start = Some(start);
    let mut deadline = Instant::now() + wait;
    loop {
        let found = tokio::time::timeout_at(deadline, Window::connect(guard, role))
            .await
            .unwrap_or(Err(LinkError::ConnectionLost));
        match (&found, Instant::now() < deadline) {
            (Err(LinkError::NotRunning { .. }), true) => {
                if let Some(start) = start.take() {
                    tokio::task::spawn_blocking(start)
                        .await
                        .map_err(io::Error::other)??;
                    // Windows can hold a new program back for longer than the whole wait, to look for viruses in it.
                    deadline = Instant::now() + wait;
                }
            }
            // It was just ending, or has yet to answer. Look again.
            (Err(LinkError::ConnectionLost), true) => {}
            _ => return found,
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

/// A process started with [`start_detached`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Detached {
    pub pid: u32,
    /// False when the new process is in a Windows job, because one this process is in lets nothing out.
    /// If that job ends its members when it closes, the new process ends with it. Always true elsewhere.
    pub free_of_job: bool,
}

/// How a process ends that was started with [`start_watched`]. Dropping it leaves the process alone.
pub struct Ending(platform::Ending);

impl Ending {
    /// The code it ended with, once it has. `None` when it still runs after this time. Windows has codes without a sign, and
    /// elsewhere one that a signal ended has 128 and the number of the signal, as a shell says it.
    #[must_use]
    pub fn code_within(&mut self, patience: Duration) -> Option<i64> {
        self.0.code_within(patience)
    }

    /// Waits for its end, however long that takes.
    #[must_use]
    pub fn code(self) -> Option<i64> {
        self.0.code()
    }
}

/// Start a process that goes on when this one ends, closed or crashed: no console, none of this process's
/// input and output, and out of its job or group.
///
/// # Errors
/// When the system cannot start it.
pub fn start_detached(command: &mut Command) -> io::Result<Detached> {
    start_watched(command).map(|(started, _)| started)
}

/// [`start_detached`] for whoever has to know how it ended.
///
/// # Errors
/// When the system cannot start it.
pub fn start_watched(command: &mut Command) -> io::Result<(Detached, Ending)> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    platform::spawn_free(command).map(|(started, ending)| (started, Ending(ending)))
}
