//! What a failed read says about the file: that it is not there, or nothing.

use std::io;

/// Whether Node calls the error `ENOENT`. On Windows Rust's own kind does not say it: it leaves codes out, and it counts a
/// network share that cannot be reached, which proves nothing about a file.
#[must_use]
pub fn is_not_found(error: &io::Error) -> bool {
    // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_INVALID_DRIVE, ERROR_INVALID_NAME, ERROR_MOD_NOT_FOUND,
    // ERROR_BAD_PATHNAME, ERROR_DIRECTORY and ERROR_INVALID_REPARSE_DATA
    let by_code = [2, 3, 15, 123, 126, 161, 267, 4392];
    match error.raw_os_error() {
        Some(code) if cfg!(windows) => by_code.contains(&code),
        _ => error.kind() == io::ErrorKind::NotFound,
    }
}

/// Whether Node calls the error `ENOTDIR`. On Windows it does so only when it lists a file as a folder, and Rust's error for
/// that is one of [`is_not_found`]. So a list that has to tell the two apart asks for the kind of the entry first.
#[must_use]
pub fn is_not_a_directory(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotADirectory
        && !(cfg!(windows) && error.raw_os_error().is_some())
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::is_not_found;

    #[test]
    fn a_file_that_is_not_there_is_not_found() {
        let folder = tempfile::tempdir().unwrap();
        let error = std::fs::metadata(folder.path().join("gone/file")).unwrap_err();
        assert!(is_not_found(&error));
        assert!(is_not_found(&io::ErrorKind::NotFound.into()));
        assert!(!is_not_found(&io::ErrorKind::PermissionDenied.into()));
    }

    /// Node says `UNKNOWN` for both. Else a conversation on a share would be given up when the network is away.
    #[cfg(windows)]
    #[test]
    fn a_network_share_out_of_reach_does_not_prove_that_a_file_is_gone() {
        // ERROR_BAD_NETPATH and ERROR_BAD_NET_NAME
        for code in [53, 67] {
            let error = io::Error::from_raw_os_error(code);
            assert_eq!(error.kind(), io::ErrorKind::NotFound);
            assert!(!is_not_found(&error), "{code}");
        }
    }
}
