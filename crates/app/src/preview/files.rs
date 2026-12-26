//! The files that a preview, its launchers and the app of its task speak through. Names, places and contents are those of
//! `scripts/dev.js`, `scripts/preview-isolation.js` and `scripts/preview-exit-record.js`, because the app of the task may
//! be an Electron one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use kangentic_agent_claude::Machine;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::process_liveness;
use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::held_file::HeldFile;

/// How a preview ended. It lies outside the worktree, so it outlives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExitRecord {
    pub pid: u32,
    pub exit_code: i32,
}

/// Those of the preview on one port.
#[derive(Debug, Clone)]
pub struct Files {
    inside: PathBuf,
    outside: PathBuf,
    key: String,
    port: u16,
}

impl Files {
    pub fn new(worktree: &Path, port: u16) -> Self {
        Self::with_temp(worktree, port, &temp())
    }

    fn with_temp(worktree: &Path, port: u16, temp: &Path) -> Self {
        Self {
            inside: inside(worktree),
            outside: outside(temp),
            key: key_of(&worktree.to_string_lossy(), cfg!(windows)),
            port,
        }
    }

    fn here(&self, ending: &str) -> PathBuf {
        self.inside.join(format!("preview-{}.{ending}", self.port))
    }

    /// The number of the supervisor's process.
    pub fn pid(&self) -> PathBuf {
        self.here("pid")
    }

    /// Asks for the end.
    pub fn stop(&self) -> PathBuf {
        self.here("stop")
    }

    /// Says that it is on its way out.
    pub fn stopping(&self) -> PathBuf {
        self.here("stopping")
    }

    /// The app asks to be started again.
    pub fn restart(&self) -> PathBuf {
        self.inside.join(format!("dev-{}.restart", self.port))
    }

    fn there(&self, ending: &str) -> PathBuf {
        self.outside.join(format!("{}-{}.{ending}", self.key, self.port))
    }

    pub fn log(&self) -> PathBuf {
        self.there("log")
    }

    fn record(&self) -> PathBuf {
        self.there("json")
    }

    /// Makes both folders.
    pub fn make_folders(&self) -> io::Result<()> {
        fs::create_dir_all(&self.inside)?;
        fs::create_dir_all(&self.outside)
    }

    /// The preview holds its port from its first moment, because its server listens only seconds later. `None` when
    /// another one has it.
    pub fn hold_port(&self) -> io::Result<Option<HeldFile>> {
        HeldFile::if_free(&self.outside.join(format!("port-{}.lock", self.port)))
    }

    pub fn write_pid(&self) -> io::Result<()> {
        fs::write(self.pid(), std::process::id().to_string())
    }

    pub fn read_pid(&self) -> Option<u32> {
        number_in(&self.pid())
    }

    /// Without it a watcher goes by whether the process is there.
    pub fn write_record(&self, exit_code: i32) -> io::Result<()> {
        let pid = std::process::id();
        fs::write(
            self.record(),
            serde_json::to_string(&ExitRecord { pid, exit_code })?,
        )
    }

    pub fn read_record(&self) -> Option<ExitRecord> {
        serde_json::from_slice(&fs::read(self.record()).ok()?).ok()
    }

    /// How long ago it was written.
    pub fn record_age(&self) -> Option<Duration> {
        let written = fs::metadata(self.record())
            .and_then(|about| about.modified())
            .ok()?;
        Some(SystemTime::now().duration_since(written).unwrap_or_default())
    }

    pub fn clear_record(&self) {
        forget(&self.record());
    }

    /// What a preview that ended badly on this port left behind. Its number may be another program's by now.
    pub fn clear_stale(&self) {
        for file in [self.pid(), self.stop(), self.stopping(), self.restart()] {
            forget(&file);
        }
    }
}

/// One start at a time picks a port. Held until the preview holds the port that was picked.
pub fn turn_to_start() -> io::Result<HeldFile> {
    let folder = outside(&temp());
    fs::create_dir_all(&folder)?;
    HeldFile::when_free(&folder.join("starting.lock"))
}

fn temp() -> PathBuf {
    PathBuf::from(Machine::system("").temp_directory)
}

fn outside(temp: &Path) -> PathBuf {
    temp.join("kangentic-preview")
}

fn inside(worktree: &Path) -> PathBuf {
    worktree.join(".kangentic")
}

/// A file that is not there is as good, and one that stays is looked at again by the next start.
pub fn forget(file: &Path) {
    let _ = fs::remove_file(file);
}

/// `normalizeWorktreeKey` and the start of its hash.
fn key_of(worktree: &str, is_windows: bool) -> String {
    let path = worktree.replace('\\', "/");
    let path = if is_windows { path.to_lowercase() } else { path };
    let digest = Sha1::digest(path.as_bytes());
    digest.iter().take(6).map(|byte| format!("{byte:02x}")).collect()
}

fn number_in(file: &Path) -> Option<u32> {
    let number = fs::read_to_string(file).ok()?.trim().parse().ok()?;
    (number > 0).then_some(number)
}

pub fn is_alive(pid: u32) -> bool {
    process_liveness::is_process_alive(&SystemProcesses, pid)
}

/// The time as the original writes it.
pub fn now_iso() -> String {
    js::to_iso_string(jiff::Timestamp::now())
}

/// A preview of the worktree whose supervisor runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Running {
    pub port: u16,
    pub pid: u32,
    pub is_ending: bool,
}

/// The ports that have a file with a process number, in their order.
pub fn ports(worktree: &Path) -> Vec<u16> {
    let entries = fs::read_dir(inside(worktree)).into_iter().flatten().flatten();
    let mut ports: Vec<u16> = entries
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.strip_prefix("preview-")?.strip_suffix(".pid")?.parse().ok()
        })
        .collect();
    ports.sort_unstable();
    ports
}

/// `findOtherPreviewInstances`
pub fn running_previews(worktree: &Path) -> Vec<Running> {
    running_by(worktree, is_alive)
}

fn running_by(worktree: &Path, is_alive: impl Fn(u32) -> bool) -> Vec<Running> {
    let found = ports(worktree).into_iter().filter_map(|port| {
        let files = Files::new(worktree, port);
        let pid = files.read_pid()?;
        (pid != std::process::id() && is_alive(pid)).then(|| Running {
            port,
            pid,
            is_ending: files.stop().exists() || files.stopping().exists(),
        })
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exit_record_is_where_the_original_looks() {
        // Said by `exitRecordPath` of `scripts/preview-exit-record.js` for these two.
        assert_eq!(key_of(r"C:\Repo\.kangentic\worktrees\7", true), "636416aaacea");
        assert_eq!(key_of("/repo/.kangentic/worktrees/7", false), "ab42bda05ab0");
        let folder = tempfile::tempdir().unwrap();
        let files = Files::with_temp(&folder.path().join("7"), 5174, folder.path());
        files.make_folders().unwrap();
        assert_eq!(files.read_record(), None);
        files.write_record(1).unwrap();
        let text = fs::read_to_string(files.record()).unwrap();
        assert_eq!(text, format!(r#"{{"pid":{},"exitCode":1}}"#, std::process::id()));
        assert_eq!(files.read_record().map(|record| record.exit_code), Some(1));
        assert!(files.record_age().unwrap() < Duration::from_secs(60));
        files.clear_record();
        assert_eq!(files.record_age(), None);
    }

    #[test]
    fn two_previews_never_hold_one_port() {
        let temp = tempfile::tempdir().unwrap();
        let of = |worktree: &str, port| {
            let files = Files::with_temp(&temp.path().join(worktree), port, temp.path());
            files.make_folders().unwrap();
            files.hold_port().unwrap()
        };
        let first = of("7", 5174);
        assert!(first.is_some());
        assert!(of("8", 5174).is_none());
        assert!(of("8", 5175).is_some());
        drop(first);
        assert!(of("8", 5174).is_some());
    }

    // runs-here: it asks whether a process is there, and starts and ends none.
    #[test]
    fn finds_the_previews_that_run() {
        let worktree = tempfile::tempdir().unwrap();
        assert!(running_previews(worktree.path()).is_empty());
        let write = |name: &str, text: &str| {
            fs::create_dir_all(inside(worktree.path())).unwrap();
            fs::write(inside(worktree.path()).join(name), text).unwrap();
        };
        write("preview-5176.pid", "30\n");
        write("preview-5175.pid", "20");
        write("preview-5175.stopping", "");
        write("preview-5174.pid", "10");
        write("preview-5177.pid", "no number");
        write("preview-5178.pid", &std::process::id().to_string());
        write("preview-x.pid", "10");
        assert_eq!(ports(worktree.path()), [5174, 5175, 5176, 5177, 5178]);
        let found = running_by(worktree.path(), |pid| pid != 10);
        let running = |port, pid, is_ending| Running { port, pid, is_ending };
        assert_eq!(found, [running(5175, 20, true), running(5176, 30, false)]);
    }

    #[test]
    fn a_new_start_forgets_what_a_dead_one_left() {
        let worktree = tempfile::tempdir().unwrap();
        let files = Files::with_temp(worktree.path(), 5174, worktree.path());
        files.make_folders().unwrap();
        for file in [files.pid(), files.stop(), files.stopping(), files.restart()] {
            fs::write(file, "1").unwrap();
        }
        fs::write(inside(worktree.path()).join("config.json"), "{}").unwrap();
        files.clear_stale();
        let left = fs::read_dir(inside(worktree.path())).unwrap().count();
        assert_eq!(left, 1, "only its own files go");
    }
}
