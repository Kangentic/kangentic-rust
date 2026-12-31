//! The failures the phone link reports.

use std::error::Error;
use std::io;

use kangentic_shared_domain::file_call::system_error;
use kangentic_shared_domain::missing_file::is_not_found;

/// What a report reads from an error: `name`, `message`, `code` and `cause` of the original's `Error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub name: String,
    pub message: String,
    /// The system's name for the failure, such as `EBUSY`.
    pub code: Option<&'static str>,
    pub cause: Option<Box<Failure>>,
}

impl Failure {
    #[must_use]
    pub fn named(name: &str, message: &str) -> Self {
        Self {
            name: name.to_owned(),
            message: message.to_owned(),
            code: None,
            cause: None,
        }
    }

    /// An error with no class of its own, with the error under it as the cause.
    #[must_use]
    pub fn of(error: &(dyn Error + 'static)) -> Self {
        Self {
            code: error.downcast_ref::<io::Error>().and_then(system_code),
            cause: error.source().map(|cause| Box::new(Self::of(cause))),
            ..Self::named("Error", &error.to_string())
        }
    }
}

/// The name Node gives a failure of a file. `None` for one it has no common name for.
#[must_use]
pub fn system_code(error: &io::Error) -> Option<&'static str> {
    // The answers of the system that the kind does not tell apart, or has no name for.
    let known = match system_error(error).raw_os_error() {
        Some(code) if cfg!(windows) => match code {
            4 => Some("EMFILE"),
            5 | 1314 => Some("EPERM"),
            17 => Some("EXDEV"),
            32 | 33 => Some("EBUSY"),
            // The name of a folder where a file is, or the other way round.
            123 | 161 | 267 => Some("ENOENT"),
            _ => None,
        },
        Some(code) => match code {
            1 => Some("EPERM"),
            5 => Some("EIO"),
            9 => Some("EBADF"),
            18 => Some("EXDEV"),
            19 => Some("ENODEV"),
            23 => Some("ENFILE"),
            24 => Some("EMFILE"),
            _ => None,
        },
        None => None,
    };
    if known.is_some() {
        return known;
    }
    Some(match error.kind() {
        // A network share that does not answer has this kind too, and Node has no name for that.
        io::ErrorKind::NotFound if is_not_found(error) => "ENOENT",
        io::ErrorKind::NotADirectory => "ENOTDIR",
        io::ErrorKind::IsADirectory => "EISDIR",
        io::ErrorKind::PermissionDenied => "EACCES",
        io::ErrorKind::AlreadyExists => "EEXIST",
        io::ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        io::ErrorKind::ResourceBusy => "EBUSY",
        io::ErrorKind::StorageFull => "ENOSPC",
        io::ErrorKind::QuotaExceeded => "EDQUOT",
        io::ErrorKind::ReadOnlyFilesystem => "EROFS",
        io::ErrorKind::InvalidFilename => "ENAMETOOLONG",
        _ => return None,
    })
}

/// One failure, with where it happened as short fixed words. Never a user's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeReport {
    pub failure: Failure,
    pub tags: Vec<(&'static str, String)>,
    /// How reports are grouped, where the failure's own name and code would not do.
    pub fingerprint: Option<Vec<String>>,
}

impl BridgeReport {
    #[must_use]
    pub fn at(stage: &str, failure: Failure) -> Self {
        Self {
            failure,
            tags: vec![("stage", stage.to_owned())],
            fingerprint: None,
        }
    }
}

/// `mobileBridgeReporter.report`: once per kind of failure in a run, and never for an expected one. Those
/// decisions are the implementation's.
pub trait BridgeReports: Send + Sync {
    fn report(&self, report: BridgeReport);
}
