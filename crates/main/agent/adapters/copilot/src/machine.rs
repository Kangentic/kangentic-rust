//! The computer an adapter reads.

use std::fmt;
use std::fs::{FileTimes as FileTimesToSet, OpenOptions};
use std::io;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::ReadEnvironment;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::{FileStat, SystemFiles};
use kangentic_agent_common::shared::child_env::{process_environment, variable};
use kangentic_agent_launch::disk::Disk;

/// The times of files that [`Disk`] neither tells nor sets.
pub trait FileTimes: Send + Sync {
    /// `stat.birthtimeMs` in whole milliseconds. `None` where the file system keeps no time of creation.
    ///
    /// # Errors
    /// When there is nothing at the path, or it cannot be read.
    fn created_ms(&self, path: &str) -> io::Result<Option<i64>>;

    /// `fs.utimesSync(path, now, now)`
    ///
    /// # Errors
    /// When there is no file at the path, or it cannot be changed.
    fn set_changed_ms(&self, path: &str, now_ms: i64) -> io::Result<()>;
}

impl FileTimes for SystemFiles {
    fn created_ms(&self, path: &str) -> io::Result<Option<i64>> {
        let created = std::fs::metadata(path)?.created().ok();
        let since_1970 = created.and_then(|created| created.duration_since(UNIX_EPOCH).ok());
        Ok(since_1970.and_then(|since| i64::try_from(since.as_millis()).ok()))
    }

    fn set_changed_ms(&self, path: &str, now_ms: i64) -> io::Result<()> {
        let now = UNIX_EPOCH + Duration::from_millis(now_ms.unsigned_abs());
        let times = FileTimesToSet::new().set_accessed(now).set_modified(now);
        OpenOptions::new().write(true).open(path)?.set_times(times)
    }
}

/// `stat.mtimeMs`, worked out as Node does.
pub(crate) fn modified_ms(stat: &FileStat) -> f64 {
    const NS_PER_SECOND: i128 = 1_000_000_000;
    let seconds = stat.modified_ns.div_euclid(NS_PER_SECOND);
    let rest = stat.modified_ns.rem_euclid(NS_PER_SECOND);
    (seconds as f64).mul_add(1000.0, rest as f64 / 1_000_000.0)
}

/// Its disk, its clock, and where its user's files are.
#[derive(Clone)]
pub struct Machine {
    pub disk: Arc<dyn Disk>,
    pub file_times: Arc<dyn FileTimes>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// `process.env`, read each time as the original does.
    pub environment: ReadEnvironment,
    /// `os.homedir()`
    pub home: String,
    /// Where a time without a zone is read.
    pub time_zone: TimeZone,
}

impl Machine {
    /// This computer.
    #[must_use]
    pub fn system(home: impl Into<String>) -> Self {
        Self {
            disk: Arc::new(SystemFiles),
            file_times: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
            platform: Platform::current(),
            environment: Arc::new(process_environment),
            home: home.into(),
            time_zone: TimeZone::system(),
        }
    }

    /// `process.env[name]?.trim()`, or `None` when nothing is left.
    pub(crate) fn variable(&self, name: &str) -> Option<String> {
        let environment = (self.environment)();
        let value = variable(&environment, name, self.platform)?;
        let value = kangentic_shared_domain::js::trim(value);
        (!value.is_empty()).then(|| value.to_owned())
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
