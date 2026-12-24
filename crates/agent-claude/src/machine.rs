//! The computer an adapter reads.

use std::fmt;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_launch::disk::Disk;

/// Its disk, its clock, and where its user's files are.
#[derive(Clone)]
pub struct Machine {
    pub disk: Arc<dyn Disk>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// The zone a time without one is read in.
    pub zone: TimeZone,
    /// `os.homedir()`
    pub home: String,
    /// `os.tmpdir()`
    pub temp_directory: String,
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
