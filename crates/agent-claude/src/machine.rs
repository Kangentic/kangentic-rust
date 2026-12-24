//! The computer an adapter reads.

use std::fmt;
use std::fs::{self, File, FileTimes};
use std::io;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::ReadEnvironment;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::{process_environment, variable};
use kangentic_agent_launch::disk::Disk;

/// What this crate does with files beside what every adapter does.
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
        let mut source = File::open(from)?;
        let mut target = File::create_new(to)?;
        let copied = io::copy(&mut source, &mut target)
            .and_then(|_| target.set_permissions(source.metadata()?.permissions()));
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
        File::options().write(true).open(to)?.set_times(times)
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
        Self {
            disk: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
            platform: Platform::current(),
            zone: TimeZone::system(),
            home: home.into(),
            temp_directory: std::env::temp_dir().to_string_lossy().into_owned(),
            environment: Arc::new(process_environment),
        }
    }

    /// `path.join(...parts)`
    pub(crate) fn join(&self, parts: &[&str]) -> String {
        self.platform.join(parts)
    }

    /// `process.env[name]`
    pub(crate) fn variable(&self, name: &str) -> Option<String> {
        variable(&(self.environment)(), name, self.platform).map(str::to_owned)
    }

    /// `readdirSync(folder)`. Node sorts the names by their bytes on macOS and Linux. On Windows both leave them as the
    /// disk has them.
    pub(crate) fn names_in(&self, folder: &str) -> io::Result<Vec<String>> {
        let mut names = self.disk.names_in(folder)?;
        if !self.platform.is_windows() {
            names.sort_unstable();
        }
        Ok(names)
    }

    /// Does work that waits for the disk on a thread for that.
    pub(crate) async fn blocking<Answer: Send + 'static>(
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
        SystemFiles.copy_new(&from, &to).unwrap();
        SystemFiles.copy_times(&from, &to).unwrap();
        assert_eq!(SystemFiles.read(&to).unwrap(), b"plan");
        assert_eq!(SystemFiles.stat(&to).unwrap().modified_ns, 2_000_000_000_000);
        let again = SystemFiles.copy_new(&from, &to).unwrap_err();
        assert_eq!(again.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(SystemFiles.read(&to).unwrap(), b"plan");
    }
}
