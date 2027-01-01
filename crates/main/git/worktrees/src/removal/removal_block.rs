//! `removal-block.ts` of the desktop app after 0.74.0: what kept a file or a folder on the disk, as a fixed word for
//! a report.
//!
//! Windows answers every call the same for a folder whose rights deny this user and for one that is about to go
//! while a program still has it open. So no word here means that an entry will never go.

use crate::error::WorktreeError;
use crate::worktrees::Worktrees;

/// `RemovalBlock`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalBlock {
    /// It cannot even be read.
    NoAccess,
    /// It can be read and not deleted: its rights say so, or a program runs from it.
    NoDelete,
    /// Another program has it open.
    Held,
    /// Anything else, which includes an entry that is gone by now.
    Other,
}

impl RemovalBlock {
    /// The word for it in a report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoAccess => "no_access",
            Self::NoDelete => "no_delete",
            Self::Held => "held",
            Self::Other => "other",
        }
    }
}

/// `isAccessRefusal(code)`: whether access was refused, and the entry is not only in use.
pub(crate) fn is_access_refusal(code: &str) -> bool {
    matches!(code, "EPERM" | "EACCES")
}

/// `READING_SYSCALLS`: the calls that only read an entry, so a refusal of one is a refusal to read it.
fn is_reading(syscall: &str) -> bool {
    matches!(
        syscall,
        "readlink" | "scandir" | "opendir" | "lstat" | "stat"
    )
}

impl Worktrees {
    /// `removalBlockOf(error)`, for the error a removal ended with. Never for the first one, because a hold that is
    /// about to end can look the same. It reads the path, so the error has to be about this computer.
    pub async fn removal_block_of(&self, error: &WorktreeError) -> RemovalBlock {
        let Some(failure) = error.disk_error() else {
            return block_without_a_path(error.start_code());
        };
        match failure.code() {
            "EBUSY" => return RemovalBlock::Held,
            code if !is_access_refusal(code) => return RemovalBlock::Other,
            // The call decides before the look does: on macOS and Linux a folder nobody may list still answers it.
            _ if is_reading(failure.syscall) => return RemovalBlock::NoAccess,
            _ => {}
        }
        let path = failure.path.clone();
        match self.on_disk(move |disk| disk.readlink(&path)).await {
            Err(error) if is_access_refusal(error.code()) => RemovalBlock::NoAccess,
            // It was about to go, and the program that held it let go.
            Err(error) if error.is("ENOENT") => RemovalBlock::Other,
            // `EINVAL` is an entry that can be read and is no link.
            Ok(_) | Err(_) => RemovalBlock::NoDelete,
        }
    }
}

/// For a git that did not start. What is known of that names no path.
fn block_without_a_path(code: Option<&str>) -> RemovalBlock {
    match code {
        Some("EBUSY") => RemovalBlock::Held,
        Some(code) if is_access_refusal(code) => RemovalBlock::NoDelete,
        _ => RemovalBlock::Other,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::disk::DiskError;
    use crate::removal::rm_with_retry::remove_until_deadline;
    use crate::test_support::{
        FakeWorktrees, FaultyDisk, TempFolder, fake_worktrees, system_error,
    };

    fn entry() -> (TempFolder, FaultyDisk, FakeWorktrees) {
        let folder = TempFolder::new();
        folder.write("cache/a.txt", "a");
        let disk = FaultyDisk::default();
        let fake = fake_worktrees(disk.clone());
        (folder, disk, fake)
    }

    fn failed(folder: &TempFolder, code: &str, syscall: &'static str) -> DiskError {
        DiskError::new(&system_error(code), syscall, &folder.at("cache"))
    }

    #[tokio::test]
    async fn a_refused_look_is_no_access_without_another_one() {
        let (folder, disk, fake) = entry();
        for code in ["EPERM", "EACCES"] {
            for syscall in ["readlink", "scandir", "opendir", "lstat", "stat"] {
                let error = failed(&folder, code, syscall).into();
                let block = fake.worktrees.removal_block_of(&error).await;
                assert_eq!(block, RemovalBlock::NoAccess, "{code} {syscall}");
            }
        }
        assert!(disk.calls("readlink").is_empty());
    }

    #[tokio::test]
    async fn a_refused_delete_is_told_apart_by_whether_the_entry_can_be_read() {
        for (answer, expected) in [
            (None, RemovalBlock::NoDelete),
            (Some("EPERM"), RemovalBlock::NoAccess),
            (Some("EACCES"), RemovalBlock::NoAccess),
            (Some("ENOENT"), RemovalBlock::Other),
            (Some("EISDIR"), RemovalBlock::NoDelete),
        ] {
            let (folder, disk, fake) = entry();
            if let Some(code) = answer {
                disk.fail_always("readlink", "cache", code);
            }
            let error = failed(&folder, "EPERM", "rmdir").into();
            let block = fake.worktrees.removal_block_of(&error).await;
            assert_eq!(block, expected, "{answer:?}");
            assert_eq!(disk.calls("readlink"), [folder.at("cache")]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_busy_entry_is_held_also_when_the_time_ran_out_over_it() {
        let (folder, disk, fake) = entry();
        let busy = failed(&folder, "EBUSY", "rmdir");
        let block = fake.worktrees.removal_block_of(&busy.clone().into()).await;
        assert_eq!(block, RemovalBlock::Held);
        let pass = || async { Err(busy.clone()) };
        let timeout = remove_until_deadline("a", &[Duration::ZERO], Duration::ZERO, pass, None);
        let timeout = timeout.await.unwrap_err();
        assert!(matches!(timeout, WorktreeError::RemovalTimeout(_)));
        let block = fake.worktrees.removal_block_of(&timeout).await;
        assert_eq!(block, RemovalBlock::Held);
        assert!(disk.calls("readlink").is_empty());
    }

    #[tokio::test]
    async fn anything_else_is_other() {
        let (folder, disk, fake) = entry();
        for error in [
            failed(&folder, "ENAMETOOLONG", "unlink").into(),
            WorktreeError::plain("no"),
        ] {
            let block = fake.worktrees.removal_block_of(&error).await;
            assert_eq!(block, RemovalBlock::Other, "{error}");
        }
        assert!(disk.calls("readlink").is_empty());
    }

    /// The prune after a delete starts a git too.
    #[test]
    fn a_git_that_does_not_start_names_no_path_to_look_at() {
        for (code, expected) in [
            (Some("EBUSY"), RemovalBlock::Held),
            (Some("EACCES"), RemovalBlock::NoDelete),
            (Some("ENOENT"), RemovalBlock::Other),
            (None, RemovalBlock::Other),
        ] {
            assert_eq!(block_without_a_path(code), expected, "{code:?}");
        }
    }

    #[test]
    fn each_block_has_its_word() {
        let words = [
            RemovalBlock::NoAccess,
            RemovalBlock::NoDelete,
            RemovalBlock::Held,
            RemovalBlock::Other,
        ]
        .map(RemovalBlock::as_str);
        assert_eq!(words, ["no_access", "no_delete", "held", "other"]);
    }
}
