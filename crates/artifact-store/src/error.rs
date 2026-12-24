//! Why something about an artifact did not happen. The type is the one the rest of the artifact code uses.

use std::io;

use kangentic_analytics_push::analytics::caught::{Caught, Facts};
use kangentic_remote_hosts::error::{ErrorKind, HostError};
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};

pub use kangentic_diagnostics::artifacts::ArtifactError;

pub type Result<T, E = ArtifactError> = std::result::Result<T, E>;

/// `new LocalArtifactRefusal(message)`: the app says no, and tells the user or the agent why.
pub(crate) fn refused<T>(message: impl Into<String>) -> Result<T> {
    Err(ArtifactError::Refused(message.into()))
}

/// `new Error(message)`
#[track_caller]
pub(crate) fn failed(message: &str) -> ArtifactError {
    ArtifactError::Failed(Caught::named("Error", message))
}

/// A failure of the link to a host, or of a file on it.
#[track_caller]
pub(crate) fn host_failed(error: &HostError) -> ArtifactError {
    let cause = error
        .error
        .cause
        .as_deref()
        .map(|cause| Caught::new(facts(cause, None), None));
    let facts = Facts {
        is_user_configuration: error.kind != ErrorKind::Plain,
        ..facts(&error.error, error.syscall.clone())
    };
    ArtifactError::from(Caught::new(facts, cause))
}

/// A failed look at this computer's disk, in Node's words.
#[track_caller]
pub(crate) fn disk_failed(error: &io::Error, call: &str, path: &str) -> ArtifactError {
    host_failed(&HostError::file(error, call, path))
}

/// A failed call on a file that is open already, for which Node names no path.
#[track_caller]
pub(crate) fn open_file_failed(error: &io::Error, call: &str) -> ArtifactError {
    host_failed(&HostError::open_file(error, call))
}

/// A failed `copyFile`, for which Node names both paths.
#[track_caller]
pub(crate) fn copy_failed(error: &io::Error, from: &str, to: &str) -> ArtifactError {
    disk_failed(error, "copyfile", &format!("{from}' -> '{to}"))
}

/// A failed `rename`, in Node's words.
#[track_caller]
pub(crate) fn rename_failed(error: &io::Error, from: &str, to: &str) -> ArtifactError {
    host_failed(&HostError::rename(error, from, to))
}

fn facts(error: &RemoteError, syscall: Option<String>) -> Facts {
    Facts {
        error: CaughtError {
            name: Some(error.name.clone()),
            message: error.message.clone(),
            code: error.code.clone().map(ErrorCode::Text),
            errno: error.errno,
            syscall,
            ..CaughtError::default()
        },
        ..Facts::default()
    }
}
