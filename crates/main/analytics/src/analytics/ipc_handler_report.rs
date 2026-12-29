//! Reports what the handlers of the window's requests fail with.
//!
//! The original wraps `ipcMain.handle` once at startup, so every handler registered later is covered. Here
//! the code that takes the window's requests runs each through [`IpcHandlerReports`].

use std::future::Future;
use std::sync::Arc;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::reported_failure_marker::{
    REPORTED_FAILURE_MARKER, has_reported_failure_marker,
};

use super::caught::{Caught, Facts};
use super::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel, fingerprint_of,
    ran_for_bucket,
};
use super::run_state::Tags;
use crate::outside::Clock;

pub const IPC_HANDLER_REPORT_SOURCE: &str = "ipc_handler";
pub const IPC_HANDLER_KEY_CAP: usize = 100;

/// Runs the handlers of the window's requests.
pub struct IpcHandlerReports {
    reporter: ChokepointReporter,
    clock: Arc<dyn Clock>,
}

/// What the window gets for an error. One that was sent says so at its end, so the window does not report
/// it again.
#[must_use]
pub fn rejection_to_rethrow(error: &Caught) -> Caught {
    let caught = error.error();
    if !error.is_error() || !error.was_sent() || has_reported_failure_marker(&caught.message) {
        return error.clone();
    }
    let marked = CaughtError {
        name: caught.name.clone(),
        message: format!("{}{REPORTED_FAILURE_MARKER}", caught.message),
        stack: caught.stack.clone(),
        ..CaughtError::default()
    };
    let marked = Facts {
        error: marked,
        ..Facts::default()
    };
    Caught::new(marked, None)
}

fn tags<const COUNT: usize>(tags: [(&str, &str); COUNT]) -> Tags {
    let tags = tags.into_iter();
    tags.map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// What to group a report by. An error of a handler has no stack of the place it was made at, only the one it was
/// caught at, which is the same for all of them. So the channel tells two apart.
fn by_channel(error: &Caught, channel: &str) -> Vec<String> {
    fingerprint_of(error, ReportLevel::Error)
        .unwrap_or_else(|| vec!["{{ default }}".to_owned(), channel.to_owned()])
}

impl IpcHandlerReports {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>, clock: Arc<dyn Clock>) -> Self {
        let reporter = ChokepointReporter::new(IPC_HANDLER_REPORT_SOURCE, reports);
        Self {
            reporter: reporter.with_cap(IPC_HANDLER_KEY_CAP),
            clock,
        }
    }

    /// Runs the handler of a request the window waits for.
    ///
    /// # Errors
    /// What the handler failed with, marked when it was reported.
    pub async fn run_handler<Answer>(
        &self,
        channel: &str,
        handler: impl Future<Output = Result<Answer, Caught>>,
    ) -> Result<Answer, Caught> {
        let started_at = self.clock.now();
        handler.await.map_err(|error| {
            let ran_for = ran_for_bucket(self.clock.now() - started_at);
            let details = ChokepointDetails {
                tags: tags([("channel", channel)]),
                detail_tags: tags([("ran_for", ran_for.as_str())]),
                fingerprint: Some(by_channel(&error, channel)),
                ..ChokepointDetails::default()
            };
            self.reporter.report(&error, details);
            rejection_to_rethrow(&error)
        })
    }

    /// Runs the handler of a message the window does not wait on. A failure ends here.
    pub async fn run_listener(
        &self,
        channel: &str,
        listener: impl Future<Output = Result<(), Caught>>,
    ) {
        if let Err(error) = listener.await {
            self.listener_failed(channel, &error);
        }
    }

    /// Reports the failure of a message the window does not wait on.
    pub fn listener_failed(&self, channel: &str, error: &Caught) {
        let details = ChokepointDetails {
            tags: tags([("channel", channel), ("kind", "listener")]),
            fingerprint: Some(by_channel(error, channel)),
            ..ChokepointDetails::default()
        };
        self.reporter.report(error, details);
        tracing::error!("[IPC] listener for {channel} failed: {error}");
    }
}
