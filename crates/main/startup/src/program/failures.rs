//! Errors that nobody else catches, and databases that do not open.

use std::error::Error;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use indexmap::IndexMap;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::client::sanitize_error_message;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportDetails, is_environment_failure,
};
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_config::databases::OpenStep;
use kangentic_database::DatabaseKind;
use kangentic_diagnostics::crashes::crash_capture::MainFailure;
use kangentic_diagnostics::crashes::stream_error::is_benign_stream_write_error;

use crate::quit::ShutdownFlag;

/// Where an error ended up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UncaughtSource {
    /// Nobody caught it.
    Exception,
    /// The work that failed had nobody waiting for it.
    Rejection,
    /// The start of the app failed.
    Startup,
}

impl UncaughtSource {
    const fn word(self) -> &'static str {
        match self {
            Self::Exception => "uncaughtException",
            Self::Rejection => "unhandledRejection",
            Self::Startup => "startupFailure",
        }
    }
}

pub(super) fn app_error(source: &str, message: &str) -> UmamiProps {
    UmamiProps::from([
        ("source".to_owned(), PropValue::from(source)),
        ("message".to_owned(), PropValue::from(message)),
    ])
}

/// Writes the crash record of an error that nobody caught.
pub type CrashRecords = Arc<dyn Fn(MainFailure, &str) + Send + Sync>;

/// Counts, logs and writes down the errors that reach the end. It is asked from any thread, a panic hook included.
#[derive(Clone)]
pub struct UncaughtErrors {
    usage: Arc<dyn UsageEvents>,
    shutdown: Arc<ShutdownFlag>,
    crashes: CrashRecords,
}

impl UncaughtErrors {
    #[must_use]
    pub fn new(
        usage: Arc<dyn UsageEvents>,
        shutdown: Arc<ShutdownFlag>,
        crashes: CrashRecords,
    ) -> Self {
        Self {
            usage,
            shutdown,
            crashes,
        }
    }

    /// `isSuppressibleUncaughtError(error)`. A console that nobody reads is no defect, and while the app quits its pipes
    /// close. The original's `ERR_IPC_CHANNEL_CLOSED` is of a channel that only Node has.
    fn is_suppressible(&self, error: &(dyn Error + 'static), is_stream_write: bool) -> bool {
        error
            .downcast_ref::<io::Error>()
            .is_some_and(is_benign_stream_write_error)
            && (is_stream_write || self.shutdown.is_set())
    }

    /// `is_stream_write` says that a write to the console failed, which the original reads off the error.
    pub fn report(
        &self,
        source: UncaughtSource,
        error: &(dyn Error + 'static),
        is_stream_write: bool,
    ) {
        if self.is_suppressible(error, is_stream_write) {
            return;
        }
        match source {
            UncaughtSource::Exception => tracing::error!("[APP] Uncaught exception: {error}"),
            UncaughtSource::Rejection => tracing::error!("[APP] Unhandled rejection: {error}"),
            UncaughtSource::Startup => tracing::error!("[APP] Startup failed: {error}"),
        }
        // The start catches its own failure, so that one is no crash.
        match source {
            UncaughtSource::Exception => {
                (self.crashes)(MainFailure::UncaughtException, &error.to_string());
            }
            UncaughtSource::Rejection => {
                (self.crashes)(MainFailure::UnhandledRejection, &error.to_string());
            }
            UncaughtSource::Startup => {}
        }
        if !self.shutdown.is_set() {
            let message = sanitize_error_message(&error.to_string());
            self.usage
                .track_event("app_error", Some(app_error(source.word(), &message)));
        }
    }
}

const fn database_word(database: DatabaseKind) -> &'static str {
    match database {
        DatabaseKind::Global => "global",
        DatabaseKind::Project => "project",
    }
}

/// Reports databases that fail, for the whole run of the app.
pub struct DatabaseFailures {
    reports: Arc<dyn ErrorReports>,
    opening: ChokepointReporter,
    migrating: ChokepointReporter,
    global_read_reported: AtomicBool,
}

impl DatabaseFailures {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            opening: ChokepointReporter::new("db_open", reports.clone()),
            migrating: ChokepointReporter::new("db_migration", reports.clone()),
            reports,
            global_read_reported: AtomicBool::new(false),
        }
    }

    /// A database did not open. A migration that fails for no reason of the computer's is a defect of the app.
    pub fn open_failed(&self, error: &Caught, database: DatabaseKind, stage: OpenStep) {
        let is_migration_defect = stage == OpenStep::Migrate && !is_environment_failure(error);
        let reporter = if is_migration_defect {
            &self.migrating
        } else {
            &self.opening
        };
        let details = ChokepointDetails {
            tags: IndexMap::from([
                ("database".to_owned(), database_word(database).to_owned()),
                ("stage".to_owned(), stage.word().to_owned()),
            ]),
            ..ChokepointDetails::default()
        };
        reporter.report(error, details);
    }

    /// The global database could not be read where the app needs it. Only the first such failure is reported.
    pub fn global_read_failed(&self, error: &Caught, operation: &str) {
        if error.is_reported() || self.global_read_reported.swap(true, Ordering::SeqCst) {
            return;
        }
        let tags = [
            ("source", "global_db_read"),
            ("operation", operation),
            ("database", "global"),
        ];
        let details = ReportDetails {
            tags: tags
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
            ..ReportDetails::default()
        };
        self.reports.report_handled_error(error, details);
    }
}
