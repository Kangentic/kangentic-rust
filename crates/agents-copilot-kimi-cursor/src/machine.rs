//! The computer an adapter reads.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::ReadEnvironment;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::{FileStat, SystemFiles};
use kangentic_agent_common::shared::child_env::{process_environment, variable};
use kangentic_agent_launch::disk::Disk;

/// When a file or a folder was made, which [`Disk`] does not tell.
pub trait CreationTimes: Send + Sync {
    /// `stat.birthtimeMs > 0 ? stat.birthtimeMs : stat.mtimeMs`, in whole milliseconds. Some Linux file systems
    /// keep no time of creation.
    ///
    /// # Errors
    /// When there is nothing at the path, or it cannot be read.
    fn created_ms(&self, path: &str) -> io::Result<i64>;
}

impl CreationTimes for SystemFiles {
    fn created_ms(&self, path: &str) -> io::Result<i64> {
        let metadata = std::fs::metadata(path)?;
        let after_1970 = |time: std::time::SystemTime| {
            let since = time.duration_since(UNIX_EPOCH).ok()?;
            i64::try_from(since.as_millis()).ok()
        };
        let created = metadata.created().ok().and_then(after_1970);
        match created.filter(|created| *created > 0) {
            Some(created) => Ok(created),
            None => Ok(after_1970(metadata.modified()?).unwrap_or(0)),
        }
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
    pub creation_times: Arc<dyn CreationTimes>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// `process.env`, read each time as the original does.
    pub environment: ReadEnvironment,
    /// `os.homedir()`
    pub home: String,
}

impl Machine {
    /// This computer.
    #[must_use]
    pub fn system(home: impl Into<String>) -> Self {
        Self {
            disk: Arc::new(SystemFiles),
            creation_times: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
            platform: Platform::current(),
            environment: Arc::new(process_environment),
            home: home.into(),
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
