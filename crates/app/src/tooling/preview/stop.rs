//! `--stop`: asks the previews of a worktree to end, and waits until they have.
//!
//! The original ends a preview that does not. This one says so and leaves it: all that it knows of the other process is a
//! number from a file, and that can be another program's by now. A preview of the Rust app that is gone is known by the
//! file it held (`files.rs`), so its number never keeps the next one waiting.

use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::AppError;
use kangentic_preview::files::{Files, is_alive, now_iso, ports};

const PATIENCE: Duration = Duration::from_secs(45);
const LOOK_AGAIN: Duration = Duration::from_millis(250);

pub fn stop(worktree: &Path, only: Option<u16>) -> Result<ExitCode, AppError> {
    let found = only.map_or_else(|| ports(worktree), |port| vec![port]);
    if found.is_empty() {
        println!("[preview] No running preview found (no PID file in .kangentic/)");
        return Ok(ExitCode::SUCCESS);
    }
    let mut all = true;
    for port in found {
        all &= stop_one(&Files::new(worktree, port), port, is_alive, PATIENCE)?;
    }
    Ok(if all {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn stop_one(
    files: &Files,
    port: u16,
    is_alive: impl Fn(u32) -> bool,
    patience: Duration,
) -> Result<bool, AppError> {
    let runs = |pid| files.runs(pid, &is_alive);
    let Some(pid) = files.read_pid().filter(|&pid| runs(pid)) else {
        println!("[preview] Port {port}: not running (stale files cleaned up)");
        files.clear_stale();
        return Ok(true);
    };
    if files.stopping().exists() {
        println!("[preview] Port {port}: PID {pid} is already shutting down, waiting...");
    } else {
        println!("[preview] Port {port}: requesting graceful stop of PID {pid}...");
        fs::write(files.stop(), now_iso())
            .map_err(AppError::io("cannot ask the preview to stop"))?;
    }
    let end = Instant::now() + patience;
    while runs(pid) {
        if Instant::now() > end {
            println!(
                "[preview] Port {port}: PID {pid} still runs after {}s. Its log is {}. If that process is no preview, delete {}",
                patience.as_secs(),
                files.log().display(),
                files.pid().display()
            );
            return Ok(false);
        }
        thread::sleep(LOOK_AGAIN);
    }
    println!("[preview] Port {port}: stopped cleanly");
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn a_preview() -> (tempfile::TempDir, Files) {
        let worktree = tempfile::tempdir().unwrap();
        let files = Files::new(worktree.path(), 5174);
        fs::create_dir_all(files.pid().parent().unwrap()).unwrap();
        fs::write(files.pid(), "77").unwrap();
        (worktree, files)
    }

    #[test]
    fn asks_and_waits() {
        let (_worktree, files) = a_preview();
        let looks = Cell::new(0);
        let stopped = stop_one(
            &files,
            5174,
            |pid| {
                assert_eq!(pid, 77);
                looks.set(looks.get() + 1);
                looks.get() < 3
            },
            PATIENCE,
        );
        assert!(stopped.unwrap());
        assert!(files.stop().exists(), "the supervisor takes it away");
    }

    #[test]
    fn a_preview_that_does_not_end_is_left_and_said() {
        let (_worktree, files) = a_preview();
        fs::write(files.stopping(), "").unwrap();
        assert!(!stop_one(&files, 5174, |_| true, Duration::ZERO).unwrap());
        assert!(!files.stop().exists(), "it is on its way out already");
    }

    #[test]
    fn a_dead_one_leaves_only_its_files() {
        let (_worktree, files) = a_preview();
        assert!(stop_one(&files, 5174, |_| false, PATIENCE).unwrap());
        assert!(!files.pid().exists());
    }

    /// As in the original, a port that is named is cleaned up even when no number is there.
    #[test]
    fn a_named_port_is_cleaned_up_and_no_other() {
        let (worktree, files) = a_preview();
        let named = Files::new(worktree.path(), 5175);
        fs::write(named.stop(), "").unwrap();
        stop(worktree.path(), Some(5175)).unwrap();
        assert!(!named.stop().exists() && files.pid().exists());
    }
}
