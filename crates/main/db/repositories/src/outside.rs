//! What the repositories ask of the rest of the app.

use std::error::Error;

use rusqlite::Connection;

use crate::error::Result;

/// The connection to the global database (`getGlobalDb`), opened when it is first needed. Opening can fail,
/// and the next call tries again.
pub trait GlobalDatabase {
    /// # Errors
    /// Why the database did not open.
    fn connection(&self) -> Result<&Connection>;
}

/// A connection that is open already.
impl GlobalDatabase for Connection {
    fn connection(&self) -> Result<&Connection> {
        Ok(self)
    }
}

/// How a failed access reads in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoftAccess {
    /// The access, which the log names once a run.
    pub operation: &'static str,
    /// What the answer given instead means.
    pub note: &'static str,
    /// The start of the line, such as `[db]`.
    pub tag: &'static str,
    /// Whether the line is a warning and not an error, because the failure is expected.
    pub expected: bool,
}

/// Where failures go that no caller hears of.
pub trait FailureLog {
    /// A failure that was caught where it happened (`dbReporter.report`). `stage` is a fixed word.
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str);

    /// An access that failed and was answered with an empty value (the catch of `softly`).
    fn degraded(&self, error: &(dyn Error + 'static), access: SoftAccess);
}

/// `softly`: the answer, or `fallback` when the access failed.
pub(crate) fn softly<T>(
    log: &dyn FailureLog,
    access: SoftAccess,
    fallback: T,
    answer: Result<T>,
) -> T {
    answer.unwrap_or_else(|error| {
        log.degraded(&error, access);
        fallback
    })
}

/// The ledger of project folders that error reports leave out (`rememberProjectRoots`).
pub trait ProjectRoots {
    /// Adds folders. None is ever taken out during a run.
    fn remember(&self, paths: &[&str]);
}
