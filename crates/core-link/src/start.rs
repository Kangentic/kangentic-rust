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
/// # Errors
/// Whatever `start` failed with, or [`LinkError::NotRunning`] when nothing answered within `wait`.
pub async fn find_or_start(
    guard: &RunGuard,
    role: Role,
    wait: Duration,
    start: impl FnOnce() -> io::Result<()>,
) -> Result<Window, LinkError> {
    let mut start = Some(start);
    let deadline = Instant::now() + wait;
    loop {
        let found = Window::connect(guard, role).await;
        match (&found, Instant::now() < deadline) {
            (Err(LinkError::NotRunning { .. }), true) => {
                if let Some(start) = start.take() {
                    start()?;
                }
            }
            // It was just ending. Look again until it is gone.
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
    /// False when this process is in a Windows job that lets nothing out. If that job ends its members
    /// when it closes, the new process ends with it. Always true elsewhere.
    pub free_of_job: bool,
}

/// Start a process that goes on when this one ends, closed or crashed: no console, no pipes, and out of
/// this process's job or group.
///
/// # Errors
/// When the system cannot start it.
pub fn start_detached(command: &mut Command) -> io::Result<Detached> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    platform::spawn_free(command)
}
