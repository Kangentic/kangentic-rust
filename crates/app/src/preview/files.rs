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

/// The second line of a question that wants more than an answer.
const RESTART: &str = "restart";

/// How the ending of a question's file begins. Its id comes after it.
const QUESTION: &str = "ask-";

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

    pub(super) fn with_temp(worktree: &Path, port: u16, temp: &Path) -> Self {
        Self {
            inside: inside(worktree),
            outside: shared_folder(temp),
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

    /// How far the preview is with what was saved (`state.rs`).
    pub fn state(&self) -> PathBuf {
        self.here("state")
    }

    /// Each question has a file of its own, because more than one can ask at once.
    fn questions(&self) -> Vec<PathBuf> {
        let start = format!("preview-{}.{QUESTION}", self.port);
        let entries = fs::read_dir(&self.inside).into_iter().flatten().flatten();
        let is_one = |entry: &fs::DirEntry| entry.file_name().to_string_lossy().starts_with(&start);
        entries.filter(is_one).map(|entry| entry.path()).collect()
    }

    /// Asks the supervisor for its state, or for a restart too. The state names this question once it is answered.
    pub fn ask(&self, id: &str, wants_restart: bool) -> io::Result<()> {
        let part = self.here(&format!("part-{id}"));
        fs::write(
            &part,
            format!("{id}\n{}", if wants_restart { RESTART } else { "" }),
        )?;
        fs::rename(&part, self.here(&format!("{QUESTION}{id}"))).inspect_err(|_| forget(&part))
    }

    /// The questions, and whether each asks for a restart. Once.
    pub fn take_questions(&self) -> Vec<(String, bool)> {
        let take = |file: PathBuf| {
            let text = fs::read_to_string(&file).ok()?;
            forget(&file);
            let mut lines = text.lines();
            Some((lines.next()?.to_owned(), lines.next() == Some(RESTART)))
        };
        self.questions().into_iter().filter_map(take).collect()
    }

    fn there(&self, ending: &str) -> PathBuf {
        self.outside
            .join(format!("{}-{}.{ending}", self.key, self.port))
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

    fn life(&self) -> PathBuf {
        self.there("lock")
    }

    /// Held by the supervisor for as long as it runs, with its number in it. After a crash the number in the other file can
    /// be another program's, and this tells them apart.
    pub fn hold_life(&self) -> io::Result<HeldFile> {
        let life = HeldFile::when_free(&self.life())?;
        life.write(&std::process::id().to_string())?;
        Ok(life)
    }

    /// Whether the preview with this number is certainly gone: it held that file, and holds it no more. An Electron one never
    /// has such a file, and one of an earlier preview names another number.
    fn is_over(&self, pid: u32) -> bool {
        let life = self.life();
        life.exists()
            && matches!(HeldFile::if_free(&life), Ok(Some(_)))
            && number_in(&life) == Some(pid)
    }

    /// Whether the preview with this number runs. Asked with what says so of a process.
    pub fn runs(&self, pid: u32, is_alive: impl Fn(u32) -> bool) -> bool {
        is_alive(pid) && !self.is_over(pid)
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
        Some(
            SystemTime::now()
                .duration_since(written)
                .unwrap_or_default(),
        )
    }

    pub fn clear_record(&self) {
        forget(&self.record());
    }

    /// What a preview that ended badly on this port left behind. Its number may be another program's by now.
    pub fn clear_stale(&self) {
        let own = [
            self.pid(),
            self.stop(),
            self.stopping(),
            self.restart(),
            self.state(),
        ];
        own.iter()
            .chain(&self.questions())
            .for_each(|file| forget(file));
    }
}

/// The state of the preview whose app asks for a restart through this file.
#[cfg(any(test, feature = "devtools"))]
pub fn state_beside(restart_file: &str) -> Option<PathBuf> {
    let file = Path::new(restart_file);
    let port = file
        .file_name()?
        .to_str()?
        .strip_prefix("dev-")?
        .strip_suffix(".restart")?;
    Some(file.with_file_name(format!("preview-{port}.state")))
}

/// One start at a time picks a port. Held until the preview holds the port that was picked.
pub fn turn_to_start() -> io::Result<HeldFile> {
    HeldFile::when_free(&starting()?)
}

/// `None` while a preview starts. As long as it is held, no other one does.
pub fn turn_to_start_if_free() -> io::Result<Option<HeldFile>> {
    HeldFile::if_free(&starting()?)
}

fn starting() -> io::Result<PathBuf> {
    let folder = shared_folder(&temp());
    fs::create_dir_all(&folder)?;
    Ok(folder.join("starting.lock"))
}

fn temp() -> PathBuf {
    PathBuf::from(Machine::system("").temp_directory)
}

/// What the previews of all worktrees have in common, and the original's too.
pub fn shared_folder(temp: &Path) -> PathBuf {
    temp.join("kangentic-preview")
}

fn inside(worktree: &Path) -> PathBuf {
    worktree.join(".kangentic")
}

/// A file that is not there is as good, and one that stays is looked at again by the next start.
pub fn forget(file: &Path) {
    // The next start looks at one that stays.
    let _ = fs::remove_file(file);
}

/// `normalizeWorktreeKey` and the start of its hash.
fn key_of(worktree: &str, is_windows: bool) -> String {
    let path = worktree.replace('\\', "/");
    let path = if is_windows {
        path.to_lowercase()
    } else {
        path
    };
    let digest = Sha1::digest(path.as_bytes());
    digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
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
    let entries = fs::read_dir(inside(worktree))
        .into_iter()
        .flatten()
        .flatten();
    let mut ports: Vec<u16> = entries
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.strip_prefix("preview-")?
                .strip_suffix(".pid")?
                .parse()
                .ok()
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
        (pid != std::process::id() && files.runs(pid, &is_alive)).then(|| Running {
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
        assert_eq!(
            key_of(r"C:\Repo\.kangentic\worktrees\7", true),
            "636416aaacea"
        );
        assert_eq!(
            key_of("/repo/.kangentic/worktrees/7", false),
            "ab42bda05ab0"
        );
        let folder = tempfile::tempdir().unwrap();
        let files = Files::with_temp(&folder.path().join("7"), 5174, folder.path());
        files.make_folders().unwrap();
        assert_eq!(files.read_record(), None);
        files.write_record(1).unwrap();
        let text = fs::read_to_string(files.record()).unwrap();
        assert_eq!(
            text,
            format!(r#"{{"pid":{},"exitCode":1}}"#, std::process::id())
        );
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

    /// After a crash or a restart of the computer, the number of a preview can be any program's.
    #[test]
    fn another_program_with_the_number_of_a_dead_preview_is_none() {
        let worktree = tempfile::tempdir().unwrap();
        let files = Files::with_temp(worktree.path(), 5174, worktree.path());
        files.make_folders().unwrap();
        let own = std::process::id();
        let runs = |pid| files.runs(pid, |_| true);
        assert!(runs(own), "an Electron preview has no such file");
        let life = files.hold_life().unwrap();
        assert!(runs(own) && !files.runs(own, |_| false));
        drop(life);
        assert!(!runs(own), "the program with this number is another one");
        assert!(runs(own + 1), "that file was an earlier preview's");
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
        let running = |port, pid, is_ending| Running {
            port,
            pid,
            is_ending,
        };
        assert_eq!(found, [running(5175, 20, true), running(5176, 30, false)]);
    }

    #[test]
    fn a_new_start_forgets_what_a_dead_one_left() {
        let worktree = tempfile::tempdir().unwrap();
        let files = Files::with_temp(worktree.path(), 5174, worktree.path());
        files.make_folders().unwrap();
        for file in [
            files.pid(),
            files.stop(),
            files.stopping(),
            files.restart(),
            files.state(),
        ] {
            fs::write(file, "1").unwrap();
        }
        files.ask("1", false).unwrap();
        fs::write(inside(worktree.path()).join("config.json"), "{}").unwrap();
        files.clear_stale();
        let left = fs::read_dir(inside(worktree.path())).unwrap().count();
        assert_eq!(left, 1, "only its own files go");
    }

    #[test]
    fn each_question_is_taken_once_and_says_what_it_wants() {
        let worktree = tempfile::tempdir().unwrap();
        let files = Files::with_temp(worktree.path(), 5174, worktree.path());
        files.make_folders().unwrap();
        assert_eq!(
            state_beside(&files.restart().to_string_lossy()),
            Some(files.state())
        );
        assert_eq!(state_beside("another.file"), None);
        assert!(files.take_questions().is_empty());
        files.ask("7", true).unwrap();
        files.ask("8", false).unwrap();
        Files::with_temp(worktree.path(), 5175, worktree.path())
            .ask("9", false)
            .unwrap();
        let mut questions = files.take_questions();
        questions.sort();
        assert_eq!(questions, [("7".to_owned(), true), ("8".to_owned(), false)]);
        assert!(files.take_questions().is_empty());
        assert!(
            ports(worktree.path()).is_empty(),
            "none of them names a preview"
        );
    }
}
