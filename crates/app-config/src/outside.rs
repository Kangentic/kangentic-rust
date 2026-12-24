//! What this crate asks of parts of the app that other crates own.

use std::error::Error;
use std::io;

use indexmap::IndexMap;
use kangentic_database::{DatabaseError, OpenFailure, sqlite_code, sqlite_message};
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};

use crate::config::DataFolderError;
use crate::databases::OpenError;
use crate::disk::{DiskError, errno_name};

/// The words a report is sorted by. Fixed words only, never a path or a user's text.
pub type ReportTags = IndexMap<&'static str, String>;

/// Where failures are reported to the developers (`src/main/analytics/`).
pub trait ErrorReports: Send + Sync {
    /// A failure that was caught where it happened: `createChokepointReporter(source).report(error, options)`.
    /// The implementation drops repeats and expected failures, and builds the copy that names no path.
    fn report(&self, source: &'static str, error: &CaughtError, tags: ReportTags, level: ReportLevel);

    /// A report that is built already: `reportHandledError`.
    fn send(&self, report: HandledReport);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportLevel {
    Error,
    Warning,
}

/// The arguments of `reportHandledError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandledReport {
    pub message: String,
    pub tags: ReportTags,
    /// What the report is grouped by.
    pub fingerprint: Vec<String>,
}

/// Whether the app is quitting (`isShuttingDown`).
pub trait ShutdownState: Send + Sync {
    fn is_shutting_down(&self) -> bool;
}

/// What the original would read off the error: its class, its message, its code and its system call.
#[must_use]
pub fn caught_error(error: &(dyn Error + 'static)) -> CaughtError {
    if let Some(error) = error.downcast_ref::<OpenError>() {
        return match error {
            OpenError::Folder(error) => caught_error(error),
            OpenError::Open(error) => caught_error(error),
            OpenError::Initialize(error) => caught_error(&**error),
        };
    }
    if let Some(error) = error.downcast_ref::<RepositoryError>() {
        return match error {
            RepositoryError::Sqlite(error) => caught_sqlite(error),
            RepositoryError::Open(error) => caught_error(error),
            RepositoryError::File(error) => caught_error(error),
            other => plain("Error", other.to_string()),
        };
    }
    if let Some(error) = error.downcast_ref::<OpenFailure>() {
        return caught_error(&error.error);
    }
    if let Some(error) = error.downcast_ref::<DatabaseError>() {
        return match error {
            DatabaseError::Sqlite(error) => caught_sqlite(error),
            other => plain("Error", other.to_string()),
        };
    }
    if let Some(error) = error.downcast_ref::<rusqlite::Error>() {
        return caught_sqlite(error);
    }
    if let Some(error) = error.downcast_ref::<DataFolderError>() {
        return caught_disk(&error.error);
    }
    if let Some(error) = error.downcast_ref::<DiskError>() {
        return caught_disk(error);
    }
    if let Some(error) = error.downcast_ref::<io::Error>() {
        // An error of this crate can be on its way inside one.
        if let Some(inner) = error.get_ref() {
            return caught_error(inner);
        }
        return CaughtError {
            code: Some(ErrorCode::Text(errno_name(error).to_owned())),
            ..plain("Error", error.to_string())
        };
    }
    plain("Error", error.to_string())
}

fn plain(name: &str, message: String) -> CaughtError {
    CaughtError {
        name: Some(name.to_owned()),
        message,
        ..CaughtError::default()
    }
}

fn caught_sqlite(error: &rusqlite::Error) -> CaughtError {
    CaughtError {
        code: sqlite_code(error).map(|code| ErrorCode::Text(code.into_owned())),
        ..plain("SqliteError", sqlite_message(error))
    }
}

fn caught_disk(error: &DiskError) -> CaughtError {
    CaughtError {
        code: Some(ErrorCode::Text(error.code().to_owned())),
        syscall: Some(error.syscall.name().to_owned()),
        ..plain("Error", error.to_string())
    }
}
