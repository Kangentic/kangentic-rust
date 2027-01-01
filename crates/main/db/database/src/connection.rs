//! Opening the two databases (`src/main/db/database.ts`).
//!
//! The data folder comes from a [`RunGuard`], so the daily app's databases cannot be opened here.
//!
//! No trait stands in front of the disk or `SQLite`. What this module does is what `SQLite` leaves in a
//! file, so its tests use real files in temp folders.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kangentic_run_guard::RunGuard;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};

use crate::error::{DatabaseError, Differences};
use crate::schema::{Contents, DatabaseKind, Missing};
use crate::stamps::Stamps;
use crate::transaction::write_transaction;
use crate::upkeep;

/// How long a statement waits for another connection's lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// How large the write-ahead log is left after a checkpoint, so one that grew in a burst of writes
/// shrinks again.
const JOURNAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;

/// How many pages the write-ahead log holds before a commit checkpoints it, unless a caller sets it.
const DEFAULT_WAL_AUTO_CHECKPOINT_PAGES: u32 = 1000;

/// Which step of opening a database failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenStage {
    /// The file itself, or its folder.
    Open,
    /// Reading it and setting the connection up.
    Pragma,
    /// Its tables: making them, comparing them, or the repairs of each open.
    Migrate,
}

/// Why a database did not open. The connection is closed again, so a retry does not meet its lock.
#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub struct OpenFailure {
    pub database: DatabaseKind,
    pub stage: OpenStage,
    pub error: DatabaseError,
}

/// Where the global database is. On Windows the path has the form `\\?\C:\...`, which many other
/// programs do not take.
#[must_use]
pub fn global_database_path(guard: &RunGuard) -> PathBuf {
    guard.data_dir().join("index.db")
}

/// Where a project's database is, in the form [`global_database_path`] has.
///
/// # Errors
/// When the id is not a plain name, and so could lead out of the projects folder.
pub fn project_database_path(guard: &RunGuard, project_id: &str) -> Result<PathBuf, DatabaseError> {
    let plain =
        |character: char| character.is_ascii_alphanumeric() || matches!(character, '-' | '_');
    if project_id.is_empty() || !project_id.chars().all(plain) {
        return Err(DatabaseError::ProjectId(project_id.to_owned()));
    }
    Ok(projects_folder(guard).join(format!("{project_id}.db")))
}

fn projects_folder(guard: &RunGuard) -> PathBuf {
    guard.data_dir().join("projects")
}

/// Open the global database, and make it first when there is none.
///
/// # Errors
/// When the file cannot be opened or written, or holds other tables than those of 0.74.0 or later. It is not
/// changed then, with one exception: `SQLite` first undoes a change that a crash left half made in a
/// file without a write-ahead log, because the file cannot be read before that.
pub fn open_global(guard: &RunGuard, stamps: &dyn Stamps) -> Result<Connection, OpenFailure> {
    let opening = Opening {
        kind: DatabaseKind::Global,
        wal_auto_checkpoint: None,
    };
    opening.open_or_create(guard, &global_database_path(guard), stamps)
}

/// Open a project's database, and make it with its seven columns first when there is none.
///
/// `wal_auto_checkpoint` is the pages the write-ahead log holds before a commit checkpoints it: 0
/// while another process does that, and None for the usual 1000.
///
/// # Errors
/// As [`open_global`], and when `project_id` is not a plain name.
pub fn open_project(
    guard: &RunGuard,
    project_id: &str,
    wal_auto_checkpoint: Option<u32>,
    stamps: &dyn Stamps,
) -> Result<Connection, OpenFailure> {
    let opening = Opening {
        kind: DatabaseKind::Project,
        wal_auto_checkpoint,
    };
    let file = project_database_path(guard, project_id)
        .map_err(|error| opening.failure(OpenStage::Open, error))?;
    opening.open_or_create(guard, &file, stamps)
}

/// Open a project's database a second time, for a process that shares it with the one that called
/// [`open_project`]. The file has to be there, and its tables are neither compared nor repaired.
///
/// # Errors
/// When the file is not there, or cannot be opened.
pub fn attach_project(
    guard: &RunGuard,
    project_id: &str,
    wal_auto_checkpoint: Option<u32>,
) -> Result<Connection, OpenFailure> {
    let opening = Opening {
        kind: DatabaseKind::Project,
        wal_auto_checkpoint,
    };
    let connection = project_database_path(guard, project_id)
        .and_then(|file| {
            refuse_link(guard.data_dir())?;
            refuse_link(&projects_folder(guard))?;
            open_file(&file, OpenFlags::empty())
        })
        .map_err(|error| opening.failure(OpenStage::Open, error))?;
    connection
        .busy_timeout(BUSY_TIMEOUT)
        .and_then(|()| opening.configure(&connection))
        .map_err(|error| opening.failure(OpenStage::Pragma, error.into()))?;
    Ok(connection)
}

/// Set the write-ahead log's checkpoint on an open connection. None is the usual 1000 pages.
pub fn set_wal_auto_checkpoint(connection: &Connection, pages: Option<u32>) {
    let pages = pages.unwrap_or(DEFAULT_WAL_AUTO_CHECKPOINT_PAGES);
    // The original ignores a failure too. The connection keeps the setting it had, and loses no write.
    let _ = connection.pragma_update_and_check(None, "wal_autocheckpoint", pages, |_| Ok(()));
}

/// A new global database in memory, for a test.
///
/// # Errors
/// When `SQLite` fails.
pub fn global_in_memory(stamps: &dyn Stamps) -> Result<Connection, DatabaseError> {
    in_memory(DatabaseKind::Global, stamps)
}

/// A new project database in memory, with its seven columns, for a test.
///
/// # Errors
/// When `SQLite` fails.
pub fn project_in_memory(stamps: &dyn Stamps) -> Result<Connection, DatabaseError> {
    in_memory(DatabaseKind::Project, stamps)
}

/// [`project_in_memory`] for a test that repeats what 0.74.0 did. That version made no board, so the home board
/// takes the id `home-board` and none from `stamps`, and each later row has the id it has in the recording.
///
/// # Errors
/// When `SQLite` fails.
pub fn project_in_memory_of_0_74_0(stamps: &dyn Stamps) -> Result<Connection, DatabaseError> {
    struct BoardAside<'a>(&'a dyn Stamps, Cell<usize>);
    impl Stamps for BoardAside<'_> {
        fn now(&self) -> String {
            self.0.now()
        }

        fn new_id(&self) -> String {
            let made = self.1.replace(self.1.get() + 1);
            if made == upkeep::DEFAULT_SWIMLANES.len() {
                return "home-board".to_owned();
            }
            self.0.new_id()
        }
    }
    project_in_memory(&BoardAside(stamps, Cell::new(0)))
}

fn in_memory(kind: DatabaseKind, stamps: &dyn Stamps) -> Result<Connection, DatabaseError> {
    let connection = Connection::open_in_memory()?;
    let opening = Opening {
        kind,
        wal_auto_checkpoint: None,
    };
    opening.configure(&connection)?;
    opening.bring_up(&connection, Path::new(":memory:"), None, stamps)?;
    Ok(connection)
}

/// The tables of a file when it was compared, and `SQLite`'s count of changes to them at that time.
struct Compared {
    version: i64,
    missing: Missing,
}

struct Opening {
    kind: DatabaseKind,
    wal_auto_checkpoint: Option<u32>,
}

impl Opening {
    fn failure(&self, stage: OpenStage, error: DatabaseError) -> OpenFailure {
        OpenFailure {
            database: self.kind,
            stage,
            error,
        }
    }

    fn open_or_create(
        &self,
        guard: &RunGuard,
        file: &Path,
        stamps: &dyn Stamps,
    ) -> Result<Connection, OpenFailure> {
        make_folder(guard.data_dir())
            .and_then(|()| make_folder(&projects_folder(guard)))
            .map_err(|error| self.failure(OpenStage::Open, error))?;
        let log_waiting = has_waiting_log(file);
        let connection = open_file(file, OpenFlags::SQLITE_OPEN_CREATE)
            .map_err(|error| self.failure(OpenStage::Open, error))?;

        // The tables are compared before the switch to a write-ahead log, which writes to the file.
        let compared = connection
            .busy_timeout(BUSY_TIMEOUT)
            .map_err(DatabaseError::from)
            .and_then(|()| {
                let reading = connection.unchecked_transaction()?;
                let compared = self.compare(&connection, file);
                reading.finish()?;
                compared
            });
        let compared = compared.map_err(|error| {
            if log_waiting {
                // Closing would copy the waiting log into the file, and a refused file stays as it is. SQLite refuses this
                // setting only to a connection that is closed.
                let _ = connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true);
            }
            let stage = match error {
                DatabaseError::OtherTables { .. } => OpenStage::Migrate,
                _ => OpenStage::Pragma,
            };
            self.failure(stage, error)
        })?;

        self.configure(&connection)
            .map_err(|error| self.failure(OpenStage::Pragma, error.into()))?;
        self.bring_up(&connection, file, compared, stamps)
            .map_err(|error| self.failure(OpenStage::Migrate, error))?;
        Ok(connection)
    }

    /// The settings of a connection, which the app sets each time or its driver was built with.
    fn configure(&self, connection: &Connection) -> rusqlite::Result<()> {
        // better-sqlite3 builds SQLite with these. rusqlite does not.
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DQS_DML, false)?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DQS_DDL, false)?;
        connection.pragma_update(None, "cache_size", -16_000)?;

        let journal: String =
            connection.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        // NORMAL is safe only with a write-ahead log. A file system that cannot have one keeps the old
        // journal without an error, and then FULL, the default, has to stay.
        if journal == "wal" {
            connection.pragma_update(None, "synchronous", "NORMAL")?;
        }
        connection.pragma_update(None, "foreign_keys", true)?;
        if self.kind == DatabaseKind::Project {
            connection.pragma_update_and_check(
                None,
                "journal_size_limit",
                JOURNAL_SIZE_LIMIT_BYTES,
                |_| Ok(()),
            )?;
            set_wal_auto_checkpoint(connection, self.wal_auto_checkpoint);
        }
        Ok(())
    }

    /// None when the file has no table yet.
    fn compare(
        &self,
        connection: &Connection,
        file: &Path,
    ) -> Result<Option<Compared>, DatabaseError> {
        let version = schema_version(connection)?;
        match self.kind.schema().compare(connection)? {
            Contents::Empty => Ok(None),
            Contents::Current(missing) => Ok(Some(Compared { version, missing })),
            Contents::Other(differences) => Err(DatabaseError::OtherTables {
                path: file.to_path_buf(),
                differences: Differences(differences),
            }),
        }
    }

    /// Make the tables, or repair them, in one transaction. Another process can have made them since
    /// they were compared, so they are compared again when `SQLite` counts a change.
    fn bring_up(
        &self,
        connection: &Connection,
        file: &Path,
        compared: Option<Compared>,
        stamps: &dyn Stamps,
    ) -> Result<(), DatabaseError> {
        let schema = self.kind.schema();
        // The original takes no write lock for a global database that lacks nothing, so another
        // program's long write does not hold up the start. A project's repairs take it each time.
        if self.kind == DatabaseKind::Global
            && compared
                .as_ref()
                .is_some_and(|found| found.missing.is_empty())
        {
            return Ok(());
        }
        write_transaction(connection, |connection| {
            let version = schema_version(connection)?;
            let compared = match compared {
                Some(compared) if compared.version == version => Some(compared),
                _ => self.compare(connection, file)?,
            };
            match (compared, self.kind) {
                (None, DatabaseKind::Global) => schema.create(connection)?,
                (None, DatabaseKind::Project) => {
                    schema.create(connection)?;
                    upkeep::seed(connection, schema, stamps)?;
                }
                (Some(compared), kind) => {
                    schema.restore(connection, &compared.missing)?;
                    if kind == DatabaseKind::Project {
                        upkeep::repair(connection, stamps)?;
                    }
                }
            }
            Ok(())
        })
    }
}

fn schema_version(connection: &Connection) -> rusqlite::Result<i64> {
    connection.pragma_query_value(None, "schema_version", |row| row.get(0))
}

fn make_folder(folder: &Path) -> Result<(), DatabaseError> {
    refuse_link(folder)?;
    fs::create_dir_all(folder).map_err(|source| DatabaseError::Folder {
        path: folder.to_path_buf(),
        source,
    })
}

/// The guard resolved every link above the data folder. One below it could still lead to the daily
/// app's databases, so none is followed. A junction on Windows counts as one.
fn refuse_link(path: &Path) -> Result<(), DatabaseError> {
    let is_link = path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.file_type().is_symlink());
    if is_link {
        return Err(DatabaseError::Link {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

fn open_file(file: &Path, create: OpenFlags) -> Result<Connection, DatabaseError> {
    refuse_link(file)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX | create;
    Connection::open_with_flags(file, flags).map_err(|error| without_path(error, file).into())
}

/// rusqlite adds the path to this one error. The app shows `SQLite`'s text alone.
fn without_path(error: rusqlite::Error, file: &Path) -> rusqlite::Error {
    match error {
        rusqlite::Error::SqliteFailure(code, Some(message)) => {
            let path = format!(": {}", file.display());
            let message = message.strip_suffix(&path).unwrap_or(&message).to_owned();
            rusqlite::Error::SqliteFailure(code, Some(message))
        }
        other => other,
    }
}

/// Whether a write-ahead log holds writes that are not in the file yet, as after a crash.
fn has_waiting_log(file: &Path) -> bool {
    let mut log = file.as_os_str().to_owned();
    log.push("-wal");
    fs::metadata(log).is_ok_and(|metadata| metadata.len() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app shows this text to the user, so only the path that rusqlite added comes off it.
    #[test]
    fn an_error_of_opening_keeps_all_but_the_path() {
        let file = Path::new("/data/index.db");
        let failed = |message: Option<String>| {
            let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN);
            rusqlite::Error::SqliteFailure(code, message)
        };
        let with_path = format!("unable to open database file: {}", file.display());
        for (given, shown) in [
            (failed(Some(with_path)), "unable to open database file"),
            (failed(Some("no path here".to_owned())), "no path here"),
        ] {
            assert_eq!(without_path(given, file).to_string(), shown);
        }
        // An error of another kind, or with no text, is the one that came in.
        assert_eq!(without_path(failed(None), file), failed(None));
        let other = rusqlite::Error::InvalidQuery;
        assert_eq!(without_path(other, file), rusqlite::Error::InvalidQuery);
    }
}
