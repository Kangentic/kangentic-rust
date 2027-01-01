//! The computer an adapter reads.

use std::fmt;
use std::fs::{self, File, FileTimes};
use std::io;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::{SystemFiles, is_not_a_directory, is_not_found};
use kangentic_agent_common::shared::child_env::{process_environment, variable};
use kangentic_agent_launch::disk::Disk;

/// What Claude, Droid and Warp do with files beside what every adapter does.
pub trait HomeDisk: Disk {
    /// Copies a file to a path that leads nowhere yet: `COPYFILE_EXCL`.
    ///
    /// # Errors
    /// `AlreadyExists` when something is there, and when the file cannot be copied.
    fn copy_new(&self, from: &str, to: &str) -> io::Result<()>;

    /// Gives a file the times of another.
    ///
    /// # Errors
    /// When they cannot be read or set.
    fn copy_times(&self, from: &str, to: &str) -> io::Result<()>;
}

impl HomeDisk for SystemFiles {
    fn copy_new(&self, from: &str, to: &str) -> io::Result<()> {
        let copy = |source: &mut File, target: &mut File| {
            io::copy(source, target)?;
            let there = source.metadata()?;
            if cfg!(windows) {
                // Node copies with `CopyFile` there, which keeps the time of the last change.
                target.set_times(FileTimes::new().set_modified(there.modified()?))?;
            }
            target.set_permissions(there.permissions())
        };
        let mut source = File::open(from)?;
        let mut target = File::create_new(to)?;
        let copied = copy(&mut source, &mut target);
        if copied.is_err() {
            drop(target);
            // The copy's own failure is what the caller hears about.
            let _ = fs::remove_file(to);
        }
        copied
    }

    fn copy_times(&self, from: &str, to: &str) -> io::Result<()> {
        let source = fs::metadata(from)?;
        let times = FileTimes::new()
            .set_accessed(source.accessed()?)
            .set_modified(source.modified()?);
        open_for_its_times(to)?.set_times(times)
    }
}

/// Opens a file to change its times, which a file that may only be read allows as well.
#[cfg(windows)]
fn open_for_its_times(path: &str) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    File::options()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .open(path)
}

/// Opens a file to change its times, which a file that may only be read allows as well.
#[cfg(not(windows))]
fn open_for_its_times(path: &str) -> io::Result<File> {
    File::open(path)
}

/// `os.tmpdir()`. Rust's own `temp_dir` asks Windows, which reads the variables in another order, and Unix only for
/// `TMPDIR`.
fn temp_directory(platform: Platform, variable: impl Fn(&str) -> Option<String>) -> String {
    let filled = |name: &str| variable(name).filter(|value| !value.is_empty());
    if platform.is_windows() {
        let path = filled("TEMP").or_else(|| filled("TMP")).unwrap_or_else(|| {
            let system = filled("SystemRoot").or_else(|| filled("windir"));
            format!(r"{}\temp", system.unwrap_or_default())
        });
        return match path.strip_suffix('\\') {
            Some(folder) if !folder.is_empty() && !folder.ends_with(':') => folder.to_owned(),
            _ => path,
        };
    }
    let path = ["TMPDIR", "TMP", "TEMP"].into_iter().find_map(filled);
    let path = path.unwrap_or_else(|| "/tmp".to_owned());
    match path.strip_suffix('/') {
        Some(folder) if !folder.is_empty() => folder.to_owned(),
        _ => path,
    }
}

/// Its disk, its clock, and where its user's files are.
#[derive(Clone)]
pub struct Machine {
    pub disk: Arc<dyn HomeDisk>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// The zone a time without one is read in.
    pub zone: TimeZone,
    /// `os.homedir()`
    pub home: String,
    /// `os.tmpdir()`
    pub temp_directory: String,
    /// `process.env`, read at each use.
    pub environment: ReadEnvironment,
}

impl Machine {
    /// This computer.
    #[must_use]
    pub fn system(home: impl Into<String>) -> Self {
        let (platform, environment) = (Platform::current(), process_environment());
        let temp_directory = temp_directory(platform, |name| {
            variable(&environment, name, platform).map(str::to_owned)
        });
        Self {
            disk: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
            platform,
            zone: TimeZone::system(),
            home: home.into(),
            temp_directory,
            environment: Arc::new(process_environment),
        }
    }

    /// `path.join(...parts)`
    pub fn join(&self, parts: &[&str]) -> String {
        self.platform.join(parts)
    }

    /// `process.env[name]`
    pub fn variable(&self, name: &str) -> Option<String> {
        variable(&(self.environment)(), name, self.platform).map(str::to_owned)
    }

    /// `readdirSync(folder)`. Node sorts the names by their bytes on macOS and Linux. On Windows both leave them as the
    /// disk has them.
    pub fn names_in(&self, folder: &str) -> io::Result<Vec<String>> {
        let mut names = self.disk.names_in(folder)?;
        if !self.platform.is_windows() {
            names.sort_unstable();
        }
        Ok(names)
    }

    /// Does work that waits for the disk on a thread for that.
    pub async fn blocking<Answer: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> Answer + Send + 'static,
    ) -> Answer {
        let machine = self.clone();
        match tokio::task::spawn_blocking(move || work(&machine)).await {
            Ok(answer) => answer,
            // The runtime ends before the work began, and with it this wait.
            Err(failure) if failure.is_cancelled() => std::future::pending().await,
            Err(failure) => std::panic::resume_unwind(failure.into_panic()),
        }
    }
}

impl Machine {
    /// Every parent of a folder, the nearest first.
    pub fn parents_of(&self, folder: &str) -> Vec<String> {
        let next =
            |folder: &str| Some(self.platform.dirname(folder)).filter(|parent| parent != folder);
        std::iter::successors(next(folder), |folder| next(folder)).collect()
    }

    /// Whether something is there. A file that is locked or may not be read is, and reading it says so.
    pub fn is_present(&self, path: &str) -> bool {
        match self.disk.stat(path) {
            Ok(_) => true,
            Err(error) => !is_not_found(&error) && !is_not_a_directory(&error),
        }
    }

    /// `<config>/projects` for `<config>/projects/<folder>/<file>`.
    pub fn projects_root_of(&self, transcript_path: &str) -> String {
        self.platform
            .dirname(&self.platform.dirname(transcript_path))
    }
}

impl fmt::Debug for Machine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Machine")
            .field("platform", &self.platform)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_agent_common::files::Files;

    #[test]
    fn sorts_the_names_of_a_folder_as_node_does() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["b", "a", "_z", "C"] {
            SystemFiles
                .write(&folder.path().join(name).to_string_lossy(), b"")
                .unwrap();
        }
        let mut machine = Machine::system("/home/dev".to_owned());
        machine.platform = Platform::Linux;
        let names = machine.names_in(&folder.path().to_string_lossy()).unwrap();
        assert_eq!(names, ["C", "_z", "a", "b"]);
    }

    #[test]
    fn copies_a_real_file_once_and_its_times() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
        let (from, to) = (path("from"), path("to"));
        SystemFiles.write(&from, b"plan").unwrap();
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(2_000);
        let file = File::options().write(true).open(&from).unwrap();
        file.set_times(FileTimes::new().set_modified(old)).unwrap();
        // A copy of a file that may only be read is such a file too, and gets its times all the same.
        let writable = fs::metadata(&from).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&from, read_only).unwrap();
        SystemFiles.copy_new(&from, &to).unwrap();
        assert!(fs::metadata(&to).unwrap().permissions().readonly());
        if cfg!(windows) {
            assert_eq!(
                SystemFiles.stat(&to).unwrap().modified_ns,
                2_000_000_000_000
            );
        }
        SystemFiles.copy_times(&from, &to).unwrap();
        for path in [&from, &to] {
            fs::set_permissions(path, writable.clone()).unwrap();
        }
        assert_eq!(SystemFiles.read(&to).unwrap(), b"plan");
        assert_eq!(
            SystemFiles.stat(&to).unwrap().modified_ns,
            2_000_000_000_000
        );
        let again = SystemFiles.copy_new(&from, &to).unwrap_err();
        assert_eq!(again.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(SystemFiles.read(&to).unwrap(), b"plan");
    }

    /// What Node 24 answered on Windows, and what its source does elsewhere.
    #[test]
    fn finds_the_temp_folder_as_node_does() {
        let found = |platform, variables: &[(&str, &str)]| {
            let value = |name: &str| variables.iter().find(|(known, _)| *known == name);
            temp_directory(platform, |name| {
                value(name).map(|(_, value)| (*value).to_owned())
            })
        };
        for (variables, folder) in [
            ([("TEMP", r"C:\a\"), ("TMP", r"C:\b")], r"C:\a"),
            ([("TEMP", ""), ("TMP", r"C:\b")], r"C:\b"),
            ([("SystemRoot", r"C:\W"), ("windir", r"C:\V")], r"C:\W\temp"),
            ([("SystemRoot", ""), ("windir", r"C:\V")], r"C:\V\temp"),
            ([("TEMP", r"C:\"), ("TMP", "")], r"C:\"),
            ([("TEMP", r"C:\a\\"), ("TMP", "")], r"C:\a\"),
            ([("TEMP", "C:/a/"), ("TMP", "")], "C:/a/"),
            ([("TEMP", r"\"), ("TMP", "")], r"\"),
        ] {
            assert_eq!(found(Platform::Windows, &variables), folder);
        }
        for (variables, folder) in [
            ([("TMPDIR", "/a/"), ("TMP", "/b")], "/a"),
            ([("TMPDIR", ""), ("TMP", "/b")], "/b"),
            ([("TMPDIR", "/"), ("TEMP", "/c")], "/"),
            ([("TMP", ""), ("TEMP", "/c")], "/c"),
            ([("TMP", ""), ("TEMP", "")], "/tmp"),
        ] {
            assert_eq!(found(Platform::Linux, &variables), folder);
        }
    }
}
