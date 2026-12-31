//! What this crate asks of parts of the app that other crates own.

use std::error::Error;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
pub use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_database::{DatabaseError, OpenFailure, sqlite_code, sqlite_message};
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_domain::file_call::system_error;
use kangentic_shared_types::{ActivityState, Session};
use serde_json::Value;

use crate::config::{BoardFileError, DataFolderError};
use crate::databases::OpenError;
use crate::disk::{DiskError, errno_name};

/// The words a report is sorted by. Fixed words only, never a path or a user's text.
pub type ReportTags = IndexMap<&'static str, String>;

/// Where failures are reported to the developers (`src/main/analytics/`).
pub trait ErrorReports: Send + Sync {
    /// A failure that was caught where it happened: `createChokepointReporter(source).report(error, options)`.
    /// The implementation drops repeats and expected failures, and builds the copy that names no path.
    fn report(
        &self,
        source: &'static str,
        error: &CaughtError,
        tags: ReportTags,
        level: ReportLevel,
    );

    /// A report that is built already: `reportHandledError`.
    fn send(&self, report: HandledReport);
}

/// The arguments of `reportHandledError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandledReport {
    pub message: String,
    pub tags: ReportTags,
    /// What the report is grouped by.
    pub fingerprint: Vec<String>,
}

/// Writes a JSON file whole, by way of a second one: `safeWriteJson` of `src/main/safe-write.ts`.
///
/// It makes the folder, tries again while Windows holds the old file, and tells
/// [`WriteFailureNotices`](crate::config::WriteFailureNotices) how it went, under `source`.
pub trait SafeWrite: Send + Sync {
    /// False when the file was not written.
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) -> bool;
}

/// Work that is waited for in the background.
pub type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Reads that are under way, which Windows lets hold up a rename (`src/main/open-reads.ts`).
pub trait OpenReads: Send + Sync {
    /// Reads the file, and counts the read until it is done (`readFileTracked`).
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>>;

    fn is_rename_blocked(&self, path: &Path) -> bool;

    /// Waits for those reads, or for the time one may take. None when nothing blocks the rename
    /// (`openReadBlockingRename`).
    fn blocking_rename(&self, path: &Path) -> Option<Later<()>>;
}

/// Told how long a named piece of work held up its thread (`timeSyncWork`).
pub type SyncWorkTimer = Arc<dyn Fn(&'static str, Duration) + Send + Sync>;

/// Whether the app is quitting (`isShuttingDown`).
pub trait ShutdownState: Send + Sync {
    fn is_shutting_down(&self) -> bool;
}

/// The sessions of this app (`SessionManager`).
pub trait SessionEvents: Send + Sync {
    /// Every session it knows. A listener calls this, so an event is told with no lock held.
    fn list_sessions(&self) -> Vec<Session>;

    /// Tells `listener` each event, in order, until the result is dropped.
    fn listen(&self, listener: Box<dyn Fn(SessionEvent<'_>) + Send + Sync>)
    -> Box<dyn Send + Sync>;
}

/// The events of `SessionManager` this crate listens to.
#[derive(Debug, Clone, Copy)]
pub enum SessionEvent<'a> {
    Activity {
        session_id: &'a str,
        activity: ActivityState,
    },
    /// `session-changed`
    Changed {
        session_id: &'a str,
        session: &'a Session,
    },
    Exit {
        session_id: &'a str,
    },
    /// `session-removed`
    Removed {
        session_id: &'a str,
    },
    /// The process that runs the terminals is gone.
    PtyHostLost,
    PtyHostRestarted,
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
    if let Some(BoardFileError::Write(error)) = error.downcast_ref::<BoardFileError>() {
        return caught_disk(error);
    }
    if let Some(error) = error.downcast_ref::<DiskError>() {
        return caught_disk(error);
    }
    if let Some(error) = error.downcast_ref::<io::Error>() {
        // An error of this crate can be on its way inside one. Other words for what the system said hide no such error.
        let has_other_words = !std::ptr::eq(system_error(error), error);
        if let Some(inner) = error.get_ref().filter(|_| !has_other_words) {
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
