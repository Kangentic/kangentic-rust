//! What holds all the programs of a preview together: its window, the core, the terminals, the agents and what those start.
//!
//! On Windows that is a job (`Fence` of `run-guard`). The supervisor alone holds it and is not in it, so everything in it ends with
//! the supervisor, also when that one crashes. The window waits for [`INSIDE`] before it starts anything, because a program that
//! it started earlier would be outside. macOS and Linux have no jobs, and start no agent in a preview outside the container.

use std::io::{self, BufRead, Write};
use std::process::Child;

use kangentic_run_guard::{Fence, RunGuard};

use crate::error::AppError;

/// What the supervisor writes to the window once it is in the job. It is the first line.
const INSIDE: &str = "inside";

/// Dropping it ends all that is in it.
pub struct Together {
    #[cfg(windows)]
    job: kangentic_run_guard::PreviewJobHolder,
}

impl Together {
    #[cfg(windows)]
    pub fn new(guard: &RunGuard) -> io::Result<Self> {
        let job = kangentic_run_guard::PreviewJobHolder::new(guard).map_err(io::Error::other)?;
        Ok(Self { job })
    }

    #[cfg(unix)]
    #[expect(clippy::unnecessary_wraps, reason = "Windows can refuse a job")]
    pub const fn new(_guard: &RunGuard) -> io::Result<Self> {
        Ok(Self {})
    }

    /// Takes in a window that was just started, and tells it.
    pub fn take_in(&self, window: &mut Child) -> io::Result<()> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsHandle;
            self.job.take_in(window.as_handle())?;
        }
        let input = window.stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        writeln!(input, "{INSIDE}")
    }
}

/// The window's first step. It reads one line, and leaves the rest to `hear_the_supervisor`.
pub fn wait_until_inside(guard: &RunGuard) -> Result<(), AppError> {
    is_told(&mut io::stdin().lock())
        .map_err(AppError::io("the window of the preview was not let in"))?;
    Fence::enter(guard);
    Ok(())
}

fn is_told(input: &mut impl BufRead) -> io::Result<()> {
    let mut line = String::new();
    input.read_line(&mut line)?;
    if line.trim() == INSIDE {
        Ok(())
    } else {
        // Its supervisor is gone, or somebody else started this.
        Err(io::Error::other("nobody said that it is inside"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_goes_on_only_when_it_is_told() {
        let mut input = io::Cursor::new(format!("{INSIDE}\nquit\n"));
        assert!(is_told(&mut input).is_ok());
        let mut rest = String::new();
        input.read_line(&mut rest).unwrap();
        assert_eq!(rest, "quit\n");
        for other in ["", "quit\n", "core\n"] {
            assert!(is_told(&mut io::Cursor::new(other)).is_err());
        }
    }
}
