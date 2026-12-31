//! Why a database did not open, and how the user reads it (`sqlite-error.ts`).

use std::error::Error;
use std::io;

use kangentic_database::{DatabaseKind, OpenFailure, OpenStage};
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_content::error_reporting::handled_error_copy::ErrorCode;

use crate::config::DataFolderError;
use crate::outside::caught_error;

/// Why a database did not open.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The app's own folders could not be made, so no file was tried. The open-failure notifier does not hear
    /// of it, as in the original.
    #[error(transparent)]
    Folder(#[from] DataFolderError),
    #[error(transparent)]
    Open(#[from] OpenFailure),
    /// What [`Databases::set_project_initializer`](super::Databases::set_project_initializer) runs failed.
    #[error("{0}")]
    Initialize(Box<dyn Error + Send + Sync>),
}

/// Which step of an open failed, by the word a report carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenStep {
    Open,
    Pragma,
    Migrate,
    Initialize,
}

impl OpenStep {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Pragma => "pragma",
            Self::Migrate => "migrate",
            Self::Initialize => "initialize",
        }
    }
}

impl OpenError {
    /// The database and the step, for a report. None when no file was tried.
    #[must_use]
    pub fn step(&self) -> Option<(DatabaseKind, OpenStep)> {
        match self {
            Self::Folder(_) => None,
            Self::Open(failure) => {
                let step = match failure.stage {
                    OpenStage::Open => OpenStep::Open,
                    OpenStage::Pragma => OpenStep::Pragma,
                    OpenStage::Migrate => OpenStep::Migrate,
                };
                Some((failure.database, step))
            }
            Self::Initialize(_) => Some((DatabaseKind::Project, OpenStep::Initialize)),
        }
    }
}

impl From<OpenError> for RepositoryError {
    fn from(error: OpenError) -> Self {
        match error {
            OpenError::Open(failure) => Self::Open(failure),
            // The failure stays inside, so the dialog can still say that it is the folder.
            OpenError::Folder(error) => {
                Self::File(io::Error::new(error.error.source.kind(), error))
            }
            // Inside as well, so a report still has its class and its code.
            OpenError::Initialize(error) => Self::File(io::Error::other(error)),
        }
    }
}

/// The technical cause in one line, such as `disk I/O error (SQLITE_IOERR)` (`describeSqliteFailure`).
#[must_use]
pub fn describe_failure(error: &(dyn Error + 'static)) -> String {
    let caught = caught_error(error);
    match caught.code {
        Some(ErrorCode::Text(code)) if code.starts_with("SQLITE_") => {
            format!("{} ({code})", caught.message)
        }
        _ if caught.message.is_empty() => "Error".to_owned(),
        _ => caught.message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_shared_domain::file_call::with_text;
    use rusqlite::ffi;

    fn sqlite(code: i32, message: &str) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(ffi::Error::new(code), Some(message.to_owned()))
    }

    #[test]
    fn a_sqlite_error_is_shown_with_its_code() {
        let open = OpenError::from(OpenFailure {
            database: DatabaseKind::Global,
            stage: OpenStage::Pragma,
            error: sqlite(10, "disk I/O error").into(),
        });
        assert_eq!(open.step(), Some((DatabaseKind::Global, OpenStep::Pragma)));
        assert_eq!(describe_failure(&open), "disk I/O error (SQLITE_IOERR)");
        let repository = RepositoryError::from(open);
        assert_eq!(
            describe_failure(&repository),
            "disk I/O error (SQLITE_IOERR)"
        );
        assert_eq!(
            describe_failure(&sqlite(10, "disk I/O error")),
            "disk I/O error (SQLITE_IOERR)"
        );
    }

    #[test]
    fn a_refused_initializer_keeps_its_code() {
        let refused = OpenError::Initialize(Box::new(sqlite(10, "disk I/O error")));
        let repository = RepositoryError::from(refused);
        assert_eq!(
            describe_failure(&repository),
            "disk I/O error (SQLITE_IOERR)"
        );
        let caught = caught_error(&repository);
        assert_eq!(caught.name.as_deref(), Some("SqliteError"));
    }

    /// What no database said is reported as a plain `Error` with its own words.
    #[test]
    fn a_failure_that_sqlite_did_not_make_keeps_its_words() {
        let refused = OpenError::Initialize("no".into());
        let caught = caught_error(&refused);
        assert_eq!(
            (caught.name.as_deref(), caught.message.as_str()),
            (Some("Error"), "no")
        );
        let unusable = kangentic_database::DatabaseError::ProjectId("..".to_owned());
        let caught = caught_error(&unusable);
        assert_eq!(
            (caught.name.as_deref(), caught.message),
            (Some("Error"), unusable.to_string())
        );
    }

    #[test]
    fn a_refused_file_keeps_its_code_with_other_words() {
        // The fifth answer of a system, whose kind alone says another code.
        let code = if cfg!(windows) { "EPERM" } else { "EIO" };
        let text = format!("{code}: refused, open '/x'");
        let refused = with_text(io::Error::from_raw_os_error(5), text.clone());
        let caught = caught_error(&refused);
        assert_eq!(caught.message, text);
        assert_eq!(caught.code, Some(ErrorCode::Text(code.to_owned())));
    }

    /// The words are the `stage` tags of the original's reports, and none is sent for a folder.
    #[test]
    fn a_report_says_which_database_and_which_step() {
        for (stage, step, word) in [
            (OpenStage::Open, OpenStep::Open, "open"),
            (OpenStage::Pragma, OpenStep::Pragma, "pragma"),
            (OpenStage::Migrate, OpenStep::Migrate, "migrate"),
        ] {
            let failed = OpenError::from(OpenFailure {
                database: DatabaseKind::Project,
                stage,
                error: sqlite(10, "disk I/O error").into(),
            });
            assert_eq!(failed.step(), Some((DatabaseKind::Project, step)));
            assert_eq!(step.word(), word);
        }
        let refused = OpenError::Initialize("no".into());
        assert_eq!(
            refused.step(),
            Some((DatabaseKind::Project, OpenStep::Initialize))
        );
        assert_eq!(OpenStep::Initialize.word(), "initialize");
    }

    #[test]
    fn any_other_error_is_shown_by_its_text() {
        // The name better-sqlite3 gives an unknown code does not start with SQLITE_.
        assert_eq!(describe_failure(&sqlite(773, "words")), "words");
        assert_eq!(
            describe_failure(&RepositoryError::Failed("words".to_owned())),
            "words"
        );
        assert_eq!(
            describe_failure(&RepositoryError::Failed(String::new())),
            "Error"
        );
    }
}
