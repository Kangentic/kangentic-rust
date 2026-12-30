//! A project's rows, for work that comes back to them after waiting for something else.

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_database::{Stamps, sqlite_code};
use kangentic_db_repositories::{RepositoryError, SessionRepository};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use rusqlite::Connection;

type Work<'work> = &'work mut dyn FnMut(&Connection, &dyn Stamps) -> Result<(), RepositoryError>;

/// The database of one project. It is held only while `work` runs, because it can be closed in between.
pub trait ProjectRows {
    /// Runs `work` once.
    ///
    /// # Errors
    /// What `work` returns, or that the database is closed.
    fn with(&self, work: Work<'_>) -> Result<(), RepositoryError>;
}

impl dyn ProjectRows {
    /// Runs `work` once, and gives what it answered.
    ///
    /// # Errors
    /// See [`ProjectRows::with`].
    pub fn read<T>(
        &self,
        work: impl FnOnce(&Connection, &dyn Stamps) -> Result<T, RepositoryError>,
    ) -> Result<T, RepositoryError> {
        let mut work = Some(work);
        let mut answer = None;
        self.with(&mut |connection, stamps| {
            if let Some(work) = work.take() {
                answer = Some(work(connection, stamps)?);
            }
            Ok(())
        })?;
        answer.ok_or_else(|| {
            RepositoryError::Failed("The database connection is not open".to_owned())
        })
    }

    /// [`read`](Self::read), for the sessions.
    ///
    /// # Errors
    /// See [`ProjectRows::with`].
    pub fn sessions<T>(
        &self,
        work: impl FnOnce(&SessionRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Result<T, RepositoryError> {
        self.read(|connection, stamps| work(&SessionRepository::new(connection, stamps)))
    }
}

/// A failed read or write, as a report and a log line read it.
pub(crate) fn caught(error: &RepositoryError) -> Caught {
    let (name, code) = match error {
        RepositoryError::Sqlite(sqlite) => ("SqliteError", sqlite_code(sqlite)),
        RepositoryError::Refused(_) => ("RefusalError", None),
        RepositoryError::StaleWorkflowRevision { .. } => ("StaleWorkflowRevisionError", None),
        RepositoryError::Failed(_) | RepositoryError::Open(_) | RepositoryError::File(_) => {
            ("Error", None)
        }
    };
    let error = CaughtError {
        name: Some(name.to_owned()),
        message: error.to_string(),
        code: code.map(|code| ErrorCode::Text(code.into_owned())),
        ..CaughtError::default()
    };
    Caught::new(
        Facts {
            error,
            ..Facts::default()
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use kangentic_db_repositories::RepositoryError;
    use kangentic_shared_types::Number;

    use super::caught;

    /// A report tells a refusal from a defect by the name of the error.
    #[test]
    fn a_turned_down_change_of_the_board_keeps_the_name_the_original_gave_it() {
        let cases = [
            (RepositoryError::Refused("no".to_owned()), "RefusalError"),
            (
                RepositoryError::StaleWorkflowRevision {
                    current: Number::new(3.0),
                },
                "StaleWorkflowRevisionError",
            ),
            (RepositoryError::Failed("no".to_owned()), "Error"),
        ];
        for (error, name) in cases {
            assert_eq!(caught(&error).error().name.as_deref(), Some(name));
        }
    }
}
