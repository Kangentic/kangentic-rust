//! What a failed read says about the file: that it is not there, or nothing.

use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::{fs, path::Path};

use crate::file_call::system_error;

/// Whether Node calls the error `ENOENT`. On Windows Rust's own kind does not say it: it leaves codes out, and it counts a
/// network share that cannot be reached, which proves nothing about a file.
#[must_use]
pub fn is_not_found(error: &io::Error) -> bool {
    // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_INVALID_DRIVE, ERROR_INVALID_NAME, ERROR_MOD_NOT_FOUND,
    // ERROR_BAD_PATHNAME, ERROR_DIRECTORY and ERROR_INVALID_REPARSE_DATA
    let by_code = [2, 3, 15, 123, 126, 161, 267, 4392];
    match system_error(error).raw_os_error() {
        Some(code) if cfg!(windows) => by_code.contains(&code),
        _ => error.kind() == io::ErrorKind::NotFound,
    }
}

/// Whether Node calls the error `ENOTDIR`. On Windows it does so only when it lists a file as a folder, and Rust's error for
/// that is one of [`is_not_found`]. So a list that has to tell the two apart asks for the kind of the entry first.
#[must_use]
pub fn is_not_a_directory(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotADirectory
        && !(cfg!(windows) && system_error(error).raw_os_error().is_some())
}

/// Removes a folder with all that is in it, or the file in its place. One that is not there is fine. The page has no files.
///
/// # Errors
/// When something at the path stays.
#[cfg(not(target_arch = "wasm32"))]
pub fn remove_tree(path: &Path) -> io::Result<()> {
    let removed = match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotADirectory => fs::remove_file(path),
        removed => removed,
    };
    match removed {
        Err(error) if is_not_found(&error) => Ok(()),
        removed => removed,
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use super::{is_not_found, remove_tree};

    #[test]
    fn a_folder_goes_whole_and_a_file_in_its_place_too() {
        let folder = tempfile::tempdir().unwrap();
        let (tree, file) = (folder.path().join("tree"), folder.path().join("file"));
        fs::create_dir_all(tree.join("deep")).unwrap();
        fs::write(tree.join("deep/text"), "text").unwrap();
        fs::write(&file, "text").unwrap();
        for path in [&tree, &file] {
            remove_tree(path).unwrap();
            assert!(!path.exists());
            remove_tree(path).unwrap();
        }
    }

    /// Node 24 says `ENOENT` for each of these.
    #[cfg(windows)]
    #[test]
    fn each_code_of_windows_for_a_missing_file_is_one() {
        for code in [2, 3, 15, 123, 126, 161, 267, 4392] {
            let error = io::Error::from_raw_os_error(code);
            assert!(
                is_not_found(&error) && !super::is_not_a_directory(&error),
                "{code}"
            );
        }
        // ERROR_ACCESS_DENIED and ERROR_SHARING_VIOLATION
        for code in [5, 32] {
            assert!(!is_not_found(&io::Error::from_raw_os_error(code)), "{code}");
        }
    }

    #[test]
    fn a_file_that_is_not_there_is_not_found() {
        let folder = tempfile::tempdir().unwrap();
        let error = std::fs::metadata(folder.path().join("gone/file")).unwrap_err();
        assert!(is_not_found(&error));
        assert!(is_not_found(&io::ErrorKind::NotFound.into()));
        assert!(!is_not_found(&io::ErrorKind::PermissionDenied.into()));
    }

    /// The disk words its errors with the call and the path, and the words must not change what they say of the file.
    #[cfg(windows)]
    #[test]
    fn an_error_with_other_words_says_the_same_of_the_file() {
        let of = |code| crate::file_call::with_text(io::Error::from_raw_os_error(code), "w".into());
        // ERROR_BAD_NETPATH and ERROR_BAD_NET_NAME
        for code in [53, 67] {
            assert!(!is_not_found(&of(code)), "{code}");
        }
        // ERROR_DIRECTORY, which Rust alone takes for `ENOTDIR`.
        let below_a_file = of(267);
        assert!(is_not_found(&below_a_file) && !super::is_not_a_directory(&below_a_file));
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
