//! What kept a file or a folder on the disk, as a fixed word for a report.
//!
//! Windows answers every call the same for a folder whose rights deny this user and for one that is about to go
//! while a program still has it open. So no word here means that an entry will never go.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::path_containment::relative_stays_inside;

use crate::error::WorktreeError;
use crate::worktrees::Worktrees;

/// `RemovalBlock`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalBlock {
    /// It cannot even be read.
    NoAccess,
    /// It can be read and not deleted: its rights say so, or a program runs from it.
    NoDelete,
    /// The same, after the access rules of macOS were taken off. Three kinds of rule stay: one on a file with a second
    /// name elsewhere, one on a link itself, and one on the folder around the copy.
    NoDeleteCleared,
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
            Self::NoDeleteCleared => "no_delete_cleared",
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

/// The entry inside `folder` that a removal stopped at, for a message that names it. `None` when the error names none, or
/// the folder itself.
#[must_use]
pub fn blocked_path_inside(
    folder: &str,
    error: &WorktreeError,
    platform: Platform,
) -> Option<String> {
    let failed = &error.disk_error()?.path;
    let relative = platform.relative(&platform.resolve(&[folder]), &platform.resolve(&[failed]));
    (!relative.is_empty() && relative_stays_inside(&relative, platform)).then(|| failed.clone())
}

impl Worktrees {
    /// `removalBlockOf(error)`, for the error a removal ended with. Never for the first one, because a hold that is
    /// about to end can look the same. It reads the path, so the error has to be about this computer.
    pub async fn removal_block_of(&self, error: &WorktreeError) -> RemovalBlock {
        let Some(failure) = error.disk_error() else {
            return RemovalBlock::Other;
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
            _ if failure.is_after_rules_cleared => RemovalBlock::NoDeleteCleared,
            // `EINVAL` is an entry that can be read and is no link.
            Ok(_) | Err(_) => RemovalBlock::NoDelete,
        }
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

    #[test]
    fn each_block_has_its_word() {
        let words = [
            RemovalBlock::NoAccess,
            RemovalBlock::NoDelete,
            RemovalBlock::NoDeleteCleared,
            RemovalBlock::Held,
            RemovalBlock::Other,
        ]
        .map(RemovalBlock::as_str);
        let expected = [
            "no_access",
            "no_delete",
            "no_delete_cleared",
            "held",
            "other",
        ];
        assert_eq!(words, expected);
    }

    #[tokio::test]
    async fn only_a_refused_delete_says_that_the_rules_were_cleared() {
        let (folder, _disk, fake) = entry();
        for (code, syscall, expected) in [
            ("EACCES", "rmdir", RemovalBlock::NoDeleteCleared),
            ("EACCES", "scandir", RemovalBlock::NoAccess),
            ("EBUSY", "rmdir", RemovalBlock::Held),
        ] {
            let mut error = failed(&folder, code, syscall);
            error.is_after_rules_cleared = true;
            let block = fake.worktrees.removal_block_of(&error.into()).await;
            assert_eq!(block, expected, "{code} {syscall}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn names_only_an_entry_below_the_folder() {
        for (platform, folder, inside, outside) in [
            (
                Platform::Linux,
                "/work/project/.kangentic",
                ["/worktrees/42/cache", "/..cache"],
                ["/work/project", "/work/project/.kangentic-other"],
            ),
            (
                Platform::Windows,
                r"C:\work\project\.kangentic",
                [r"\worktrees\42\cache", r"\..cache"],
                [r"C:\work\project", r"D:\work\project\.kangentic\a"],
            ),
        ] {
            let refused = |path: &str| DiskError::new(&system_error("EPERM"), "rmdir", path);
            let named = |error: &WorktreeError| blocked_path_inside(folder, error, platform);
            for entry in inside {
                let path = format!("{folder}{entry}");
                let error = refused(&path);
                assert_eq!(named(&error.clone().into()), Some(path.clone()));
                // The time ran out over it.
                let pass = || async { Err(error.clone()) };
                let timeout =
                    remove_until_deadline("a", &[Duration::ZERO], Duration::ZERO, pass, None);
                assert_eq!(named(&timeout.await.unwrap_err()), Some(path));
            }
            for path in [folder, outside[0], outside[1]] {
                assert_eq!(named(&refused(path).into()), None, "{path}");
            }
            assert_eq!(named(&WorktreeError::plain("no")), None);
        }
    }
}
