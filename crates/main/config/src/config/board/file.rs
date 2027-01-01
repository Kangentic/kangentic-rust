//! The board's files on disk (`atomic-write.ts`), and the refusal to write one that cannot be read.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use kangentic_error_reporting::refusal::RefusalError;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::js::{
    are_members_written_the_same, stringify_members_pretty, stringify_pretty,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::format::LOCAL_FILE;
use crate::config::Values;
use crate::disk::{Disk, DiskError, Syscall};

/// Who saved the file last. A file that differs in nothing else is not written again.
pub(crate) const MODIFIED_BY: &str = "_modifiedBy";

/// Why a change did not reach a board's file.
#[derive(Debug, thiserror::Error)]
pub enum BoardFileError {
    /// The file as it stands cannot be read, so it is not written over (`BoardConfigUnreadableError`). Or it has a change
    /// that the board has not.
    #[error(transparent)]
    Unreadable(RefusalError),
    #[error(transparent)]
    Write(#[from] DiskError),
}

impl BoardFileError {
    pub(crate) fn unreadable(file_name: &str, reason: &str, is_newer_format: bool) -> Self {
        Self::Unreadable(RefusalError::new(if is_newer_format {
            format!(
                "{file_name} was saved by a newer version of Kangentic, so this change was not saved to it. Update Kangentic and try again."
            )
        } else {
            format!(
                "{file_name} could not be read, so this change was not saved to it. Fix the file and try again. {reason}"
            )
        }))
    }

    pub(crate) fn local_not_applied() -> Self {
        Self::Unreadable(RefusalError::new(format!(
            "{LOCAL_FILE} has changes that are not on the board yet. Apply or undo them, then copy the board."
        )))
    }
}

/// The SHA-256 of a text, as hex digits.
pub(crate) fn hash_text(content: &str) -> String {
    let mut digits = String::with_capacity(64);
    for byte in Sha256::digest(content) {
        // Writing to a text cannot fail.
        let _ = write!(digits, "{byte:02x}");
    }
    digits
}

/// A file's text, read as Node does: a bad byte becomes U+FFFD.
pub(crate) fn read_text(disk: &dyn Disk, file: &Path) -> io::Result<String> {
    let content = disk.read(file)?;
    Ok(String::from_utf8_lossy(&content).into_owned())
}

/// The text of a board's file.
pub(crate) fn serialize_board_json(value: &Values) -> String {
    stringify_members_pretty(value) + "\n"
}

/// Whether the text holds what would be written, but for who saved it. The order of the keys counts.
///
/// A byte order mark is no JSON here, although the rest of the original reads past one. So a file that has one is
/// written again.
pub(crate) fn content_matches(existing: &str, config: &Values) -> bool {
    let existing = parse_json(existing).ok();
    let existing = existing.as_ref().and_then(Value::as_object);
    existing.is_some_and(|existing| config_matches(existing, config))
}

/// [`content_matches`] for a text that was read already, and has no byte order mark.
pub(crate) fn config_matches(existing: &Values, config: &Values) -> bool {
    are_members_written_the_same(existing, config, Some(MODIFIED_BY))
}

/// Writes the file whole, by way of a second one, and answers the hash of its text. The manager does the same in two
/// steps.
#[cfg(test)]
fn write_board_file(disk: &dyn Disk, file: &Path, value: &Values) -> Result<String, DiskError> {
    let content = serialize_board_json(value);
    replace_file(disk, file, &content)?;
    Ok(hash_text(&content))
}

/// Writes any JSON the way the board's files are written, so that a reader never meets half of it
/// (`atomicWriteJson`).
///
/// # Errors
/// When the disk refuses. The file is as it was then.
pub fn atomic_write_json(disk: &dyn Disk, file: &Path, value: &Value) -> Result<(), DiskError> {
    replace_file(disk, file, &(stringify_pretty(value) + "\n"))
}

pub(crate) fn replace_file(disk: &dyn Disk, file: &Path, content: &str) -> Result<(), DiskError> {
    let mut beside = file.as_os_str().to_owned();
    beside.push(format!(".tmp.{}", std::process::id()));
    let beside = PathBuf::from(beside);
    disk.write(&beside, content.as_bytes())?;
    disk.rename(&beside, file).map_err(|source| DiskError {
        syscall: Syscall::Rename,
        path: beside,
        target: Some(file.to_path_buf()),
        source,
    })
}

/// This computer's mark on the files it saves. It names neither the computer nor the user.
#[must_use]
pub fn board_fingerprint(host_name: &str, user_name: &str) -> String {
    let mut fingerprint = hash_text(&format!("{host_name}\0{user_name}"));
    fingerprint.truncate(12);
    fingerprint
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::LocalDisk;
    use kangentic_port_fixtures::load;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn compares_what_would_be_written() {
        for case in load(CRATE, "board-content-matches") {
            let existing: String = case.argument(0);
            let matches = content_matches(&existing, &case.argument(1));
            case.assert_returns(&(matches, hash_text(&existing)));
        }
    }

    #[test]
    fn writes_the_same_text() {
        for case in load(CRATE, "board-serialize") {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("kangentic.json");
            let hash = write_board_file(&LocalDisk, &file, &case.argument(0)).unwrap();
            case.assert_returns(&(read_text(&LocalDisk, &file).unwrap(), hash));
            assert_eq!(folder.path().read_dir().unwrap().count(), 1);
        }
    }

    #[test]
    fn a_refused_write_leaves_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("missing").join("kangentic.json");
        let error = write_board_file(&LocalDisk, &file, &Values::new()).unwrap_err();
        assert_eq!((error.syscall, error.code()), (Syscall::Open, "ENOENT"));

        // A folder with something in it cannot be replaced by a file on any system.
        let file = folder.path().join("kangentic.json");
        std::fs::create_dir_all(file.join("inside")).unwrap();
        let error = write_board_file(&LocalDisk, &file, &Values::new()).unwrap_err();
        assert_eq!(error.syscall, Syscall::Rename);
        assert!(file.join("inside").exists());
    }

    #[test]
    fn marks_a_file_by_computer_and_user() {
        for case in load(CRATE, "board-fingerprint") {
            let (host_name, user_name): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&board_fingerprint(&host_name, &user_name));
        }
    }

    #[test]
    fn a_refusal_says_what_to_do() {
        for case in load(CRATE, "board-unreadable-error") {
            let (file, reason): (String, String) = (case.argument(0), case.argument(1));
            let error = BoardFileError::unreadable(&file, &reason, case.argument(2));
            case.assert_returns(&error.to_string());
        }
    }
}
