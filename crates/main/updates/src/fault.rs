//! Why something failed, in the words that the app's updater sorts errors by.

use std::io;

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};

/// A failure of the engine. The updater knows a denied password, a full disk and a lost connection by its text and code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Fault {
    pub name: &'static str,
    pub code: Option<String>,
    pub message: String,
}

impl Fault {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            name: "Error",
            code: None,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn coded(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: Some(code.to_owned()),
            ..Self::new(message)
        }
    }

    /// A failure of the disk or of a program's start. `what` is what was being done.
    #[must_use]
    pub fn of_system(what: &str, error: &io::Error) -> Self {
        let code = match error.kind() {
            io::ErrorKind::StorageFull => Some("ENOSPC"),
            io::ErrorKind::NotFound => Some("ENOENT"),
            io::ErrorKind::PermissionDenied => Some("EACCES"),
            io::ErrorKind::OutOfMemory => Some("ENOMEM"),
            io::ErrorKind::WouldBlock => Some("EAGAIN"),
            _ => too_many_files(error),
        };
        Self {
            code: code.map(str::to_owned),
            ..Self::new(format!("{what}: {error}"))
        }
    }

    /// As the updater and its reports take it.
    #[must_use]
    pub fn caught(&self) -> Caught {
        let error = CaughtError {
            name: Some(self.name.to_owned()),
            message: self.message.clone(),
            code: self.code.clone().map(ErrorCode::Text),
            ..CaughtError::default()
        };
        let facts = Facts {
            error,
            ..Facts::default()
        };
        Caught::new(facts, None)
    }
}

/// Rust has no kind for these two.
#[cfg(unix)]
fn too_many_files(error: &io::Error) -> Option<&'static str> {
    match error.raw_os_error()? {
        libc::EMFILE => Some("EMFILE"),
        libc::ENFILE => Some("ENFILE"),
        _ => None,
    }
}

#[cfg(windows)]
const fn too_many_files(_: &io::Error) -> Option<&'static str> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_has_the_code_the_updater_knows() {
        let full = Fault::of_system("Cannot keep the update", &io::ErrorKind::StorageFull.into());
        assert_eq!(full.code.as_deref(), Some("ENOSPC"));
        let caught = full.caught();
        let code = Some(ErrorCode::Text("ENOSPC".to_owned()));
        assert_eq!(caught.error().code, code);
        assert!(
            caught
                .error()
                .message
                .starts_with("Cannot keep the update: ")
        );
        for (kind, code) in [
            (io::ErrorKind::NotFound, Some("ENOENT")),
            (io::ErrorKind::PermissionDenied, Some("EACCES")),
            (io::ErrorKind::OutOfMemory, Some("ENOMEM")),
            (io::ErrorKind::WouldBlock, Some("EAGAIN")),
            (io::ErrorKind::TimedOut, None),
        ] {
            let other = Fault::of_system("Cannot keep the update", &kind.into());
            assert_eq!(other.code.as_deref(), code);
        }
        #[cfg(unix)]
        for (number, code) in [(libc::EMFILE, "EMFILE"), (libc::ENFILE, "ENFILE")] {
            let error = io::Error::from_raw_os_error(number);
            assert_eq!(Fault::of_system("", &error).code.as_deref(), Some(code));
        }
    }
}
