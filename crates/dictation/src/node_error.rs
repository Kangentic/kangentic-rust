//! Errors as Node names them. The user reads the text, and an error report goes by the name and code.

use std::io;
use std::path::Path;

use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};

/// An error with the name, code and text Node gives it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct NodeError {
    pub name: &'static str,
    pub code: Option<&'static str>,
    pub message: String,
}

impl NodeError {
    pub(crate) fn plain(message: impl Into<String>) -> Self {
        Self {
            name: "Error",
            code: None,
            message: message.into(),
        }
    }

    pub(crate) fn coded(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code: Some(code),
            ..Self::plain(message)
        }
    }

    pub(crate) fn invalid_url() -> Self {
        Self {
            name: "TypeError",
            ..Self::coded("ERR_INVALID_URL", "Invalid URL")
        }
    }

    /// A failed file call. `call` is Node's word for it, such as `open`.
    pub(crate) fn file(error: &io::Error, call: &str, path: &Path) -> Self {
        let failure = Self::file_call(error, call);
        Self {
            message: format!("{} '{}'", failure.message, path.display()),
            ..failure
        }
    }

    /// A failed file call whose text names no path, such as a write.
    pub(crate) fn file_call(error: &io::Error, call: &str) -> Self {
        let (code, meaning) = file_code(error);
        Self::coded(code, format!("{code}: {meaning}, {call}"))
    }
}

impl From<&NodeError> for CaughtError {
    fn from(error: &NodeError) -> Self {
        Self {
            name: Some(error.name.to_owned()),
            message: error.message.clone(),
            code: error.code.map(|code| ErrorCode::Text(code.to_owned())),
            errno: None,
            syscall: None,
            stack: None,
        }
    }
}

/// Node's code and words for a failed file call.
fn file_code(error: &io::Error) -> (&'static str, &'static str) {
    const BUSY: (&str, &str) = ("EBUSY", "resource busy or locked");
    const NOT_PERMITTED: (&str, &str) = ("EPERM", "operation not permitted");
    // Windows: a file someone else has open, or a locked part of one.
    if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
        return BUSY;
    }
    match error.kind() {
        io::ErrorKind::NotFound => ("ENOENT", "no such file or directory"),
        // Node reads Windows' "access denied" as EPERM.
        io::ErrorKind::PermissionDenied if cfg!(windows) || error.raw_os_error() == Some(1) => NOT_PERMITTED,
        io::ErrorKind::PermissionDenied => ("EACCES", "permission denied"),
        io::ErrorKind::AlreadyExists => ("EEXIST", "file already exists"),
        io::ErrorKind::NotADirectory => ("ENOTDIR", "not a directory"),
        io::ErrorKind::IsADirectory => ("EISDIR", "illegal operation on a directory"),
        io::ErrorKind::DirectoryNotEmpty => ("ENOTEMPTY", "directory not empty"),
        io::ErrorKind::StorageFull => ("ENOSPC", "no space left on device"),
        io::ErrorKind::ReadOnlyFilesystem => ("EROFS", "read-only file system"),
        io::ErrorKind::ResourceBusy => BUSY,
        _ => ("UNKNOWN", "unknown error"),
    }
}

/// Node's code for a failed connection.
pub(crate) fn network_code(error: &io::Error) -> Option<&'static str> {
    Some(match error.kind() {
        io::ErrorKind::ConnectionRefused => "ECONNREFUSED",
        io::ErrorKind::ConnectionReset => "ECONNRESET",
        io::ErrorKind::ConnectionAborted => "ECONNABORTED",
        io::ErrorKind::TimedOut => "ETIMEDOUT",
        io::ErrorKind::NetworkUnreachable => "ENETUNREACH",
        io::ErrorKind::HostUnreachable => "EHOSTUNREACH",
        io::ErrorKind::NetworkDown => "ENETDOWN",
        io::ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL",
        io::ErrorKind::BrokenPipe => "EPIPE",
        _ => return None,
    })
}
