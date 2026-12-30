//! Errors as Node names them. The user reads the text, and an error report goes by the name and code.

use std::io;
use std::path::Path;

use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_domain::missing_file::is_not_found;

/// An error with the name, code and text Node gives it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct NodeError {
    pub name: &'static str,
    pub code: Option<&'static str>,
    /// The system call that failed, such as `connect`.
    pub syscall: Option<&'static str>,
    pub message: String,
}

impl NodeError {
    pub(crate) fn plain(message: impl Into<String>) -> Self {
        Self {
            name: "Error",
            code: None,
            syscall: None,
            message: message.into(),
        }
    }

    pub(crate) fn coded(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code: Some(code),
            ..Self::plain(message)
        }
    }

    /// A code the system gave, with the call that met it.
    pub(crate) fn system(
        code: &'static str,
        syscall: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            syscall: Some(syscall),
            ..Self::coded(code, message)
        }
    }

    pub(crate) fn invalid_url() -> Self {
        Self {
            name: "TypeError",
            ..Self::coded("ERR_INVALID_URL", "Invalid URL")
        }
    }

    /// A failed file call. `call` is Node's word for it, such as `open`.
    pub(crate) fn file(error: &io::Error, call: &'static str, path: &Path) -> Self {
        let failure = Self::file_call(error, call);
        Self {
            message: format!("{} '{}'", failure.message, path.display()),
            ..failure
        }
    }

    /// A failed file call whose text names no path, such as a write.
    pub(crate) fn file_call(error: &io::Error, call: &'static str) -> Self {
        let (code, meaning) = file_code(error);
        Self::system(code, call, format!("{code}: {meaning}, {call}"))
    }
}

impl From<&NodeError> for CaughtError {
    fn from(error: &NodeError) -> Self {
        Self {
            name: Some(error.name.to_owned()),
            message: error.message.clone(),
            code: error.code.map(|code| ErrorCode::Text(code.to_owned())),
            syscall: error.syscall.map(str::to_owned),
            ..Self::default()
        }
    }
}

/// Node's code and words for a failed file call.
fn file_code(error: &io::Error) -> (&'static str, &'static str) {
    const BUSY: (&str, &str) = ("EBUSY", "resource busy or locked");
    const NOT_PERMITTED: (&str, &str) = ("EPERM", "operation not permitted");
    const TOO_MANY_FILES: (&str, &str) = ("EMFILE", "too many open files");
    const DEVICE_ERROR: (&str, &str) = ("EIO", "i/o error");
    // Windows: a file someone else has open, or a locked part of one.
    if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
        return BUSY;
    }
    // Rust has no kind for these.
    match error.raw_os_error() {
        Some(4) if cfg!(windows) => return TOO_MANY_FILES,
        Some(24) if cfg!(unix) => return TOO_MANY_FILES,
        // Windows: a bad checksum, a device that does not work, a device error, a damaged disk.
        Some(23 | 31 | 1117 | 1393) if cfg!(windows) => return DEVICE_ERROR,
        Some(5) if cfg!(unix) => return DEVICE_ERROR,
        _ => {}
    }
    match error.kind() {
        io::ErrorKind::NotFound if is_not_found(error) => ("ENOENT", "no such file or directory"),
        // Node reads Windows' "access denied" as EPERM.
        io::ErrorKind::PermissionDenied if cfg!(windows) || error.raw_os_error() == Some(1) => {
            NOT_PERMITTED
        }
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
        // A firewall's refusal.
        io::ErrorKind::PermissionDenied if cfg!(unix) && error.raw_os_error() == Some(1) => "EPERM",
        io::ErrorKind::PermissionDenied => "EACCES",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// libuv's table for these systems, and Node's words from `util.getSystemErrorMap()`.
    #[test]
    fn a_failed_file_call_has_nodes_code() {
        let cases = if cfg!(windows) {
            vec![
                (4, "EMFILE: too many open files"),
                (1117, "EIO: i/o error"),
                (32, "EBUSY: resource busy or locked"),
                (3, "ENOENT: no such file or directory"),
                // A network share that does not answer says nothing about the file.
                (53, "UNKNOWN: unknown error"),
            ]
        } else {
            vec![
                (24, "EMFILE: too many open files"),
                (5, "EIO: i/o error"),
                (2, "ENOENT: no such file or directory"),
            ]
        };
        for (number, expected) in cases {
            let failure = NodeError::file_call(&io::Error::from_raw_os_error(number), "write");
            assert_eq!(failure.message, format!("{expected}, write"));
            assert_eq!(
                CaughtError::from(&failure).syscall.as_deref(),
                Some("write")
            );
        }
    }

    /// Node's words from `util.getSystemErrorMap()`.
    #[test]
    fn each_kind_of_file_failure_has_nodes_words() {
        let denied = if cfg!(windows) {
            "EPERM: operation not permitted"
        } else {
            "EACCES: permission denied"
        };
        for (kind, expected) in [
            (io::ErrorKind::PermissionDenied, denied),
            (io::ErrorKind::AlreadyExists, "EEXIST: file already exists"),
            (io::ErrorKind::NotADirectory, "ENOTDIR: not a directory"),
            (
                io::ErrorKind::IsADirectory,
                "EISDIR: illegal operation on a directory",
            ),
            (
                io::ErrorKind::DirectoryNotEmpty,
                "ENOTEMPTY: directory not empty",
            ),
            (
                io::ErrorKind::StorageFull,
                "ENOSPC: no space left on device",
            ),
            (
                io::ErrorKind::ReadOnlyFilesystem,
                "EROFS: read-only file system",
            ),
            (
                io::ErrorKind::ResourceBusy,
                "EBUSY: resource busy or locked",
            ),
            (io::ErrorKind::Other, "UNKNOWN: unknown error"),
        ] {
            let failure = NodeError::file_call(&io::Error::from(kind), "write");
            assert_eq!(failure.message, format!("{expected}, write"), "{kind:?}");
        }
        if cfg!(unix) {
            let refused = io::Error::from_raw_os_error(1);
            let failure = NodeError::file_call(&refused, "write");
            assert_eq!(failure.message, "EPERM: operation not permitted, write");
            assert_eq!(network_code(&refused), Some("EPERM"));
        }
    }

    #[test]
    fn each_kind_of_network_failure_has_nodes_code() {
        for (kind, code) in [
            (io::ErrorKind::ConnectionRefused, "ECONNREFUSED"),
            (io::ErrorKind::ConnectionReset, "ECONNRESET"),
            (io::ErrorKind::ConnectionAborted, "ECONNABORTED"),
            (io::ErrorKind::TimedOut, "ETIMEDOUT"),
            (io::ErrorKind::NetworkUnreachable, "ENETUNREACH"),
            (io::ErrorKind::HostUnreachable, "EHOSTUNREACH"),
            (io::ErrorKind::NetworkDown, "ENETDOWN"),
            (io::ErrorKind::AddrNotAvailable, "EADDRNOTAVAIL"),
            (io::ErrorKind::BrokenPipe, "EPIPE"),
            (io::ErrorKind::PermissionDenied, "EACCES"),
        ] {
            assert_eq!(network_code(&io::Error::from(kind)), Some(code), "{kind:?}");
        }
        assert_eq!(network_code(&io::Error::from(io::ErrorKind::Other)), None);
    }

    #[test]
    fn a_refused_connection_has_nodes_code() {
        let refused = io::Error::from_raw_os_error(if cfg!(windows) { 10013 } else { 13 });
        assert_eq!(network_code(&refused), Some("EACCES"));
    }
}
