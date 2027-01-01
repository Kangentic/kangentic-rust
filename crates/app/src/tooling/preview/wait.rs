//! `--wait`: watches a preview until it ends, and says by its own exit code how. An agent runs it in the background, and
//! the end of this program is the news.

use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::AppError;
use kangentic_preview::files::{Files, is_alive, running_previews};

/// The preview may have been started just now.
const ATTACH: Duration = Duration::from_secs(5);
/// One that ended before the watcher came still tells how.
const RECENT: Duration = Duration::from_secs(60);
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// How a preview ended, as the exit code of the watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Cleanly,
    /// There was nothing to watch.
    NotThere,
    Crashed,
    /// It is gone and said nothing.
    Vanished,
}

impl Ended {
    fn code(self) -> u8 {
        match self {
            Self::Cleanly => 0,
            Self::NotThere => 1,
            Self::Crashed => 2,
            Self::Vanished => 3,
        }
    }

    fn of_record(exit_code: i32) -> Self {
        if exit_code == 0 {
            Self::Cleanly
        } else {
            Self::Crashed
        }
    }
}

pub fn wait_for_the_end(worktree: &Path, port: Option<u16>) -> Result<ExitCode, AppError> {
    let Some(port) = port else {
        let found: Vec<String> = running_previews(worktree)
            .iter()
            .map(|preview| preview.port.to_string())
            .collect();
        eprintln!(
            "[preview] --wait requires --port=<port>. {}",
            if found.is_empty() {
                "No previews are currently running in this worktree.".to_owned()
            } else {
                format!("Running previews in this worktree: {}", found.join(", "))
            }
        );
        return Ok(ExitCode::from(Ended::NotThere.code()));
    };
    let files = Files::new(worktree, port);
    let ended = watch(&files, port, is_alive, thread::sleep);
    Ok(ExitCode::from(ended.code()))
}

fn watch(
    files: &Files,
    port: u16,
    is_alive: impl Fn(u32) -> bool,
    sleep: impl Fn(Duration),
) -> Ended {
    let end = Instant::now() + ATTACH;
    let pid = loop {
        if let Some(pid) = files.read_pid() {
            break pid;
        }
        let record = files.read_record();
        if let Some(record) = record.filter(|_| files.record_age().is_some_and(|age| age <= RECENT))
        {
            return say(files, port, Ended::of_record(record.exit_code));
        }
        if Instant::now() > end {
            eprintln!("[preview] No preview running on port {port} in this worktree.");
            return Ended::NotThere;
        }
        sleep(LOOK_AGAIN);
    };
    println!("[preview] Watching port {port} (PID {pid})...");
    let mut was_asked = false;
    loop {
        // Only the stop file. The other one is there after a crash too.
        was_asked |= files.stop().exists();
        let record = || files.read_record().filter(|record| record.pid == pid);
        if let Some(record) = record() {
            return say(files, port, Ended::of_record(record.exit_code));
        }
        // Its number can be another program's by now, so the file has to name it too.
        if files.read_pid() != Some(pid) || !files.runs(pid, &is_alive) {
            sleep(LOOK_AGAIN);
            let ended = match record() {
                Some(record) => Ended::of_record(record.exit_code),
                None if was_asked => Ended::Cleanly,
                None => Ended::Vanished,
            };
            return say(files, port, ended);
        }
        sleep(LOOK_AGAIN);
    }
}

fn say(files: &Files, port: u16, ended: Ended) -> Ended {
    let log = files.log();
    let log = log.display();
    match ended {
        Ended::Cleanly => println!("[preview] Port {port}: exited cleanly."),
        Ended::Crashed => {
            println!("[preview] Port {port}: crashed (non-zero exit). Its output is in {log}");
        }
        Ended::Vanished => println!(
            "[preview] Port {port}: vanished (its process is gone, with no recorded exit). Its output is in {log}"
        ),
        Ended::NotThere => {}
    }
    files.clear_record();
    ended
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;

    use super::*;

    /// A worktree of its own, so its record has a name of its own too.
    fn worktree() -> (tempfile::TempDir, Files) {
        let worktree = tempfile::tempdir().unwrap();
        let files = Files::new(worktree.path(), 5174);
        files.make_folders().unwrap();
        (worktree, files)
    }

    #[test]
    fn tells_a_clean_end_from_a_crash() {
        for (exit_code, expected) in [(0, Ended::Cleanly), (1, Ended::Crashed)] {
            let (_worktree, files) = worktree();
            files.write_pid().unwrap();
            let looks = Cell::new(0);
            let ended = watch(
                &files,
                5174,
                |_| true,
                |_| {
                    looks.set(looks.get() + 1);
                    if looks.get() == 2 {
                        files.write_record(exit_code).unwrap();
                    }
                },
            );
            assert_eq!(ended, expected);
            assert_eq!(
                files.read_record(),
                None,
                "the next preview on this port is another one"
            );
        }
    }

    #[test]
    fn a_preview_that_is_gone_without_a_word_has_vanished_unless_it_was_asked() {
        let (_worktree, files) = worktree();
        files.write_pid().unwrap();
        assert_eq!(watch(&files, 5174, |_| false, |_| {}), Ended::Vanished);
        // It was on its way out after a crash, and could not write its record.
        fs::write(files.stopping(), "").unwrap();
        assert_eq!(watch(&files, 5174, |_| false, |_| {}), Ended::Vanished);
        fs::write(files.stop(), "").unwrap();
        assert_eq!(watch(&files, 5174, |_| false, |_| {}), Ended::Cleanly);
    }

    #[test]
    fn one_that_ended_a_moment_ago_still_tells() {
        let (_worktree, files) = worktree();
        files.write_record(1).unwrap();
        assert_eq!(watch(&files, 5174, |_| true, |_| {}), Ended::Crashed);
    }

    #[test]
    fn the_codes_are_those_of_the_original() {
        let all = [
            Ended::Cleanly,
            Ended::NotThere,
            Ended::Crashed,
            Ended::Vanished,
        ];
        assert_eq!(all.map(Ended::code), [0, 1, 2, 3]);
    }
}
