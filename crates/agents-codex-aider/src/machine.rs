//! The computer an adapter reads.

use std::fmt;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::ReadEnvironment;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_launch::disk::Disk;

/// Its disk, its clock, its environment, and where its user's files are.
#[derive(Clone)]
pub struct Machine {
    pub disk: Arc<dyn Disk>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// The zone a time without one is read in, and the days of the user.
    pub zone: TimeZone,
    /// `os.homedir()`
    pub home: String,
    /// `os.tmpdir()`
    pub temp: String,
    /// `process.env`
    pub environment: ReadEnvironment,
}

impl Machine {
    /// This computer.
    #[must_use]
    pub fn system(home: impl Into<String>, temp: impl Into<String>) -> Self {
        Self {
            disk: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
            platform: Platform::current(),
            zone: TimeZone::system(),
            home: home.into(),
            temp: temp.into(),
            environment: Arc::new(process_environment),
        }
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
