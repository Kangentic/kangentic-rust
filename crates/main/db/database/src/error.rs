//! What can go wrong with a database, in the words and codes the app uses.

use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::ffi;

/// How many differences a refusal names before it only counts them.
const NAMED_DIFFERENCES: usize = 5;

/// Why a database could not be opened, read or written.
#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    /// `SQLite`'s own error. The text is its message alone, as the app shows it.
    #[error("{}", sqlite_message(.0))]
    Sqlite(#[from] rusqlite::Error),
    /// The file holds tables, but not those of 0.74.0. Nothing in it was changed.
    #[error("{path} does not hold the tables of Kangentic 0.74.0, and older data is not updated: {differences}", path = shown(.path))]
    OtherTables {
        path: PathBuf,
        differences: Differences,
    },
    /// The folder of the databases could not be made.
    #[error("cannot make the folder {}: {source}", shown(.path))]
    Folder { path: PathBuf, source: io::Error },
    /// The file or its folder is a link, which could lead to the daily app's data.
    #[error("{} is a link, and a database is never opened through one", shown(.path))]
    Link { path: PathBuf },
    /// The project id does not name one file in the projects folder.
    #[error("{0:?} is not a project id")]
    ProjectId(String),
}

impl DatabaseError {
    /// The name better-sqlite3 gives the error, such as `SQLITE_BUSY`. None when `SQLite` was not
    /// what failed.
    #[must_use]
    pub fn code(&self) -> Option<Cow<'static, str>> {
        match self {
            Self::Sqlite(error) => sqlite_code(error),
            _ => None,
        }
    }
}

/// The path as a person writes it. The run guard's paths have the long form `\\?\C:\...` on Windows.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    match text.strip_prefix(r"\\?\") {
        Some(plain) => plain.to_owned(),
        None => text,
    }
}

/// What makes the tables of a file other than those of 0.74.0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Differences(pub Vec<String>);

impl fmt::Display for Differences {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let named: Vec<&str> = self
            .0
            .iter()
            .take(NAMED_DIFFERENCES)
            .map(String::as_str)
            .collect();
        formatter.write_str(&named.join(", "))?;
        match self.0.len().saturating_sub(NAMED_DIFFERENCES) {
            0 => Ok(()),
            more => write!(formatter, ", and {more} more"),
        }
    }
}

/// Whether another connection holds the lock this statement needed.
///
/// Only the plain `SQLITE_BUSY`, as the app compares it. `SQLITE_BUSY_SNAPSHOT` and
/// `SQLITE_BUSY_RECOVERY` have names of their own, and rusqlite's `DatabaseBusy` covers all three.
#[must_use]
pub fn is_busy(error: &rusqlite::Error) -> bool {
    extended_code(error) == Some(ffi::SQLITE_BUSY)
}

/// [`is_busy`] for an error that may only have it as its cause, or as the cause of that one.
#[must_use]
pub fn is_busy_below(error: &(dyn Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if error.downcast_ref().is_some_and(is_busy) {
            return true;
        }
        cause = error.source();
    }
    false
}

/// Whether a code of [`sqlite_code`] says that our statement was wrong: SQL that is, or a row a constraint
/// refused. Every other code is the machine's doing: a lock, a full disk, a file that would not open.
#[must_use]
pub fn is_statement_defect(code: &str) -> bool {
    const KINDS: [&str; 5] = ["ERROR", "MISUSE", "RANGE", "MISMATCH", "CONSTRAINT"];
    code.strip_prefix("SQLITE_").is_some_and(|name| {
        KINDS.iter().any(|kind| {
            name.strip_prefix(kind)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
        })
    })
}

/// `SQLite`'s message alone. rusqlite's own text for a mistake in the SQL adds the statement to it.
#[must_use]
pub fn sqlite_message(error: &rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(_, Some(message)) => message.clone(),
        rusqlite::Error::SqlInputError { msg, .. } => msg.clone(),
        other => other.to_string(),
    }
}

/// The name better-sqlite3 puts in an error's `code`. None for an error `SQLite` did not raise.
#[must_use]
pub fn sqlite_code(error: &rusqlite::Error) -> Option<Cow<'static, str>> {
    let code = extended_code(error)?;
    let known = NAMES.iter().find(|(value, _)| *value == code);
    Some(known.map_or_else(
        || Cow::Owned(format!("UNKNOWN_SQLITE_ERROR_{code}")),
        |(_, name)| Cow::Borrowed(*name),
    ))
}

fn extended_code(error: &rusqlite::Error) -> Option<i32> {
    match error {
        rusqlite::Error::SqliteFailure(error, _) | rusqlite::Error::SqlInputError { error, .. } => {
            Some(error.extended_code.get())
        }
        _ => None,
    }
}

macro_rules! names {
    ($($name:ident)*) => { &[$((ffi::$name, stringify!($name))),*] };
}

/// The codes better-sqlite3 13.2 knows by name (`src/util/constants.cpp`). It writes any other as a
/// number.
const NAMES: &[(i32, &str)] = names![
    SQLITE_OK SQLITE_ERROR SQLITE_INTERNAL SQLITE_PERM SQLITE_ABORT SQLITE_BUSY SQLITE_LOCKED
    SQLITE_NOMEM SQLITE_READONLY SQLITE_INTERRUPT SQLITE_IOERR SQLITE_CORRUPT SQLITE_NOTFOUND
    SQLITE_FULL SQLITE_CANTOPEN SQLITE_PROTOCOL SQLITE_EMPTY SQLITE_SCHEMA SQLITE_TOOBIG
    SQLITE_CONSTRAINT SQLITE_MISMATCH SQLITE_MISUSE SQLITE_NOLFS SQLITE_AUTH SQLITE_FORMAT
    SQLITE_RANGE SQLITE_NOTADB SQLITE_NOTICE SQLITE_WARNING SQLITE_ROW SQLITE_DONE
    SQLITE_ERROR_MISSING_COLLSEQ SQLITE_ERROR_RETRY SQLITE_ERROR_SNAPSHOT
    SQLITE_IOERR_READ SQLITE_IOERR_SHORT_READ SQLITE_IOERR_WRITE SQLITE_IOERR_FSYNC
    SQLITE_IOERR_DIR_FSYNC SQLITE_IOERR_TRUNCATE SQLITE_IOERR_FSTAT SQLITE_IOERR_UNLOCK
    SQLITE_IOERR_RDLOCK SQLITE_IOERR_DELETE SQLITE_IOERR_BLOCKED SQLITE_IOERR_NOMEM
    SQLITE_IOERR_ACCESS SQLITE_IOERR_CHECKRESERVEDLOCK SQLITE_IOERR_LOCK SQLITE_IOERR_CLOSE
    SQLITE_IOERR_DIR_CLOSE SQLITE_IOERR_SHMOPEN SQLITE_IOERR_SHMSIZE SQLITE_IOERR_SHMLOCK
    SQLITE_IOERR_SHMMAP SQLITE_IOERR_SEEK SQLITE_IOERR_DELETE_NOENT SQLITE_IOERR_MMAP
    SQLITE_IOERR_GETTEMPPATH SQLITE_IOERR_CONVPATH SQLITE_IOERR_VNODE SQLITE_IOERR_AUTH
    SQLITE_IOERR_BEGIN_ATOMIC SQLITE_IOERR_COMMIT_ATOMIC SQLITE_IOERR_ROLLBACK_ATOMIC
    SQLITE_IOERR_DATA SQLITE_IOERR_CORRUPTFS SQLITE_IOERR_IN_PAGE
    SQLITE_LOCKED_SHAREDCACHE SQLITE_LOCKED_VTAB SQLITE_BUSY_RECOVERY SQLITE_BUSY_SNAPSHOT
    SQLITE_CANTOPEN_NOTEMPDIR SQLITE_CANTOPEN_ISDIR SQLITE_CANTOPEN_FULLPATH
    SQLITE_CANTOPEN_CONVPATH SQLITE_CANTOPEN_DIRTYWAL SQLITE_CANTOPEN_SYMLINK
    SQLITE_CORRUPT_VTAB SQLITE_CORRUPT_SEQUENCE SQLITE_CORRUPT_INDEX
    SQLITE_READONLY_RECOVERY SQLITE_READONLY_CANTLOCK SQLITE_READONLY_ROLLBACK
    SQLITE_READONLY_DBMOVED SQLITE_READONLY_CANTINIT SQLITE_READONLY_DIRECTORY
    SQLITE_ABORT_ROLLBACK SQLITE_CONSTRAINT_CHECK SQLITE_CONSTRAINT_COMMITHOOK
    SQLITE_CONSTRAINT_FOREIGNKEY SQLITE_CONSTRAINT_FUNCTION SQLITE_CONSTRAINT_NOTNULL
    SQLITE_CONSTRAINT_PRIMARYKEY SQLITE_CONSTRAINT_TRIGGER SQLITE_CONSTRAINT_UNIQUE
    SQLITE_CONSTRAINT_VTAB SQLITE_CONSTRAINT_ROWID SQLITE_CONSTRAINT_PINNED
    SQLITE_CONSTRAINT_DATATYPE SQLITE_NOTICE_RECOVER_WAL SQLITE_NOTICE_RECOVER_ROLLBACK
    SQLITE_NOTICE_RBU SQLITE_WARNING_AUTOINDEX SQLITE_AUTH_USER SQLITE_OK_LOAD_PERMANENTLY
    SQLITE_OK_SYMLINK
];

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn failure(code: i32) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(ffi::Error::new(code), Some("words".to_owned()))
    }

    #[test]
    fn an_error_has_the_name_better_sqlite3_gives_it() {
        for (code, name) in [
            (5, "SQLITE_BUSY"),
            (517, "SQLITE_BUSY_SNAPSHOT"),
            (10, "SQLITE_IOERR"),
            (2067, "SQLITE_CONSTRAINT_UNIQUE"),
            (773, "UNKNOWN_SQLITE_ERROR_773"),
        ] {
            assert_eq!(sqlite_code(&failure(code)).as_deref(), Some(name));
            assert_eq!(sqlite_message(&failure(code)), "words");
        }
        assert_eq!(sqlite_code(&rusqlite::Error::QueryReturnedNoRows), None);
    }

    #[test]
    fn only_the_plain_lock_error_is_busy() {
        assert!(is_busy(&failure(5)));
        assert!(!is_busy(&failure(517)));
        assert!(!is_busy(&failure(261)));
        assert!(!is_busy(&failure(6)));
    }

    #[test]
    fn a_lock_is_found_below_the_error_that_tells_of_it() {
        let told = |code| DatabaseError::Folder {
            path: PathBuf::from("data"),
            source: io::Error::other(DatabaseError::from(failure(code))),
        };
        assert!(is_busy_below(&failure(5)));
        assert!(is_busy_below(&DatabaseError::from(failure(5))));
        assert!(!is_busy_below(&DatabaseError::from(failure(517))));
        assert!(!is_busy_below(&told(10)));
    }

    #[test]
    fn wrong_sql_and_a_refused_row_are_ours_and_the_rest_is_the_machines() {
        for code in [
            "SQLITE_ERROR",
            "SQLITE_ERROR_MISSING_COLLSEQ",
            "SQLITE_MISUSE",
            "SQLITE_RANGE",
            "SQLITE_MISMATCH",
            "SQLITE_CONSTRAINT",
            "SQLITE_CONSTRAINT_UNIQUE",
        ] {
            assert!(is_statement_defect(code), "{code}");
        }
        for code in [
            "SQLITE_BUSY",
            "SQLITE_BUSY_SNAPSHOT",
            "SQLITE_LOCKED",
            "SQLITE_CANTOPEN",
            "SQLITE_CANTOPEN_ISDIR",
            "SQLITE_FULL",
            "SQLITE_IOERR",
            "SQLITE_READONLY",
            "SQLITE_CORRUPT",
            "SQLITE_NOTADB",
            "SQLITE_ERRORS",
            "ERROR",
            "EACCES",
        ] {
            assert!(!is_statement_defect(code), "{code}");
        }
    }

    #[test]
    fn a_mistake_in_the_sql_reads_as_the_app_shows_it() {
        let connection = Connection::open_in_memory().unwrap();
        let error = connection.prepare("SELECT absent").unwrap_err();
        assert_eq!(sqlite_message(&error), "no such column: absent");
        assert_eq!(sqlite_code(&error).as_deref(), Some("SQLITE_ERROR"));
        assert_eq!(
            DatabaseError::from(error).to_string(),
            "no such column: absent"
        );
    }

    #[test]
    fn a_path_is_shown_without_its_long_form() {
        for (path, text) in [
            (r"\\?\C:\data\index.db", r"C:\data\index.db"),
            (r"\\?\UNC\server\share\index.db", r"\\server\share\index.db"),
            ("/data/index.db", "/data/index.db"),
        ] {
            let path = PathBuf::from(path);
            assert_eq!(
                DatabaseError::Link { path }.to_string(),
                format!("{text} is a link, and a database is never opened through one")
            );
        }
    }

    #[test]
    fn a_long_list_of_differences_is_cut() {
        let list =
            |count: usize| Differences((1..=count).map(|index| format!("d{index}")).collect());
        assert_eq!(list(2).to_string(), "d1, d2");
        assert_eq!(list(5).to_string(), "d1, d2, d3, d4, d5");
        assert_eq!(list(8).to_string(), "d1, d2, d3, d4, d5, and 3 more");
    }
}
