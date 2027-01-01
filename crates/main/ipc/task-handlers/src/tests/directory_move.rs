//! `tests/unit/directory-move.test.ts`, on a temp folder of the real disk. The recorder has no disk that can copy a
//! tree, so the errors, times and links of a copy are what `fs.promises.cp` of Node 24.15 gave for the same folders.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_git_worktrees::disk::{LinkKind, WorktreeDisk};
use kangentic_git_worktrees::worktrees::DirectoryMoves;
use tokio::time::Instant;

use super::folders::{FaultyDisk, TempFolder, TokioClock, worktrees_on};
use crate::projects::directory_move::{
    CopyProgress, DirectoryMover, FolderRenames, MoveError, MovedBy,
};

struct Moves {
    folder: TempFolder,
    disk: FaultyDisk,
    mover: DirectoryMover,
}

/// A project of three entries at `old`.
fn moves() -> Moves {
    let folder = TempFolder::new();
    folder.write("old/deep/x.txt", "x");
    folder.write("old/y.txt", "y");
    let disk = FaultyDisk::default();
    let mover = DirectoryMover {
        renames: FolderRenames {
            disk: Arc::new(disk.clone()),
        },
        worktrees: worktrees_on(&disk),
        clock: Arc::new(TokioClock::new()),
    };
    Moves {
        folder,
        disk,
        mover,
    }
}

impl Moves {
    /// Moves `old`, and gives the progress it told.
    async fn to(&self, name: &str) -> (Result<MovedBy, MoveError>, Vec<(u64, u64)>) {
        let mut told = Vec::new();
        let hear =
            |progress: CopyProgress| told.push((progress.copied_entries, progress.total_entries));
        let (from, to) = (self.folder.at("old"), self.folder.at(name));
        let moved = self.mover.move_directory(&from, &to, hear).await;
        (moved, told)
    }

    /// Moves `old` as to another disk, which has to fail.
    async fn refused(&self, name: &str) -> (String, String) {
        self.disk.heal();
        self.disk.fail_always("rename", "old", "EXDEV");
        let error = self.to(name).await.0.unwrap_err();
        (error.code().to_owned(), error.to_string())
    }
}

#[tokio::test(start_paused = true)]
async fn renames_and_tries_again_while_a_program_holds_the_folder() {
    for (code, times, waits) in [
        ("", 0, 0),
        ("EBUSY", 2, 300),
        ("EACCES", 2, 300),
        ("ENOTEMPTY", 1, 100),
        ("EPERM", 4, 1500),
    ] {
        let moves = moves();
        moves.disk.fail_times("rename", "old", code, times);
        let started = Instant::now();
        let (moved, told) = moves.to("new").await;
        assert_eq!((moved.unwrap(), told), (MovedBy::Rename, Vec::new()));
        assert_eq!(moves.disk.count("rename"), times + 1);
        assert_eq!(started.elapsed(), Duration::from_millis(waits), "{code}");
        assert!(moves.folder.exists("new/deep/x.txt") && !moves.folder.exists("old"));
    }
}

#[tokio::test(start_paused = true)]
async fn gives_up_after_five_tries_and_at_once_on_another_error() {
    for (code, tries) in [("EPERM", 5), ("ENOENT", 1)] {
        let moves = moves();
        moves.disk.fail_always("rename", "old", code);
        let error = moves.to("new").await.0.unwrap_err();
        assert_eq!((error.code(), moves.disk.count("rename")), (code, tries));
        assert!(moves.folder.exists("old/y.txt") && moves.disk.count("scandir") == 0);
    }
    let renames = moves().mover.renames;
    for code in ["EBUSY", "EPERM", "EACCES", "ENOTEMPTY"] {
        assert!(renames.is_transient(code));
    }
    assert!(!renames.is_transient("EXDEV"));
}

#[tokio::test]
async fn copies_to_another_disk_and_leaves_the_folder() {
    let moves = moves();
    moves.folder.set_read_only("old/y.txt");
    let (from, times) = (
        moves.folder.at("old/deep/x.txt"),
        (1_700_000_001_987_600_000, 1_700_000_000_123_400_000),
    );
    SystemFiles
        .set_times(&from, times.0, Some(times.1))
        .unwrap();
    moves.disk.fail_always("rename", "old", "EXDEV");
    let (moved, told) = moves.to("made/first/new").await;
    assert_eq!(moved.unwrap(), MovedBy::Copy { total_entries: 3 });
    assert_eq!((told.first(), told.last()), (Some(&(0, 3)), Some(&(3, 3))));
    assert!(told.is_sorted());
    let copied = moves.folder.at("made/first/new/deep/x.txt");
    assert_eq!(SystemFiles.read(&copied).unwrap(), b"x");
    // A `Date` holds whole milliseconds.
    assert_eq!(
        SystemFiles.stat(&copied).unwrap().modified_ns,
        1_700_000_001_988_000_000
    );
    assert!(
        SystemFiles
            .is_read_only(&moves.folder.at("made/first/new/y.txt"))
            .unwrap()
    );
    assert!(moves.folder.exists("old/deep/x.txt") && moves.folder.exists("old/y.txt"));
    moves
        .mover
        .remove_directory_tree(&moves.folder.at("old"))
        .await
        .unwrap();
    assert!(!moves.folder.exists("old"));
}

/// Each look at it is 50 ms after the one before.
#[derive(Default)]
struct SteppingClock(AtomicI64);

impl Clock for SteppingClock {
    fn now_ms(&self) -> i64 {
        self.0.fetch_add(50, Ordering::Relaxed)
    }
}

/// The start and the end are always told, and what lies between them each 100 ms.
#[tokio::test]
async fn a_copy_tells_how_far_it_is_ten_times_a_second() {
    let mut moves = moves();
    moves.mover.clock = Arc::new(SteppingClock::default());
    moves.disk.fail_always("rename", "old", "EXDEV");
    let (moved, told) = moves.to("new").await;
    assert_eq!(moved.unwrap(), MovedBy::Copy { total_entries: 3 });
    assert_eq!(told, [(0, 3), (2, 3), (3, 3)]);
}

#[tokio::test]
async fn refuses_what_is_at_the_new_place() {
    let moves = moves();
    let at = |name: &str| moves.folder.at(name);
    let (old, there, file, inside) = (at("old"), at("there"), at("file"), at("old/deep/new"));
    moves.folder.write("there/kept.txt", "k");
    moves.folder.write("file", "f");
    let told = |code: &str, message: String| (code.to_owned(), message);
    let exists =
        format!("Target already exists: cp returned EEXIST ({there} already exists) {there}");
    assert_eq!(
        moves.refused("there").await,
        told("ERR_FS_CP_EEXIST", exists)
    );
    // Kept from the original: what was there is taken away all the same.
    assert!(!moves.folder.exists("there"));
    let over_file = format!(
        "Cannot overwrite non-directory with directory: cp returned EISDIR \
         (cannot overwrite non-directory {file} with directory {old}) {file}"
    );
    assert_eq!(
        moves.refused("file").await,
        told("ERR_FS_CP_DIR_TO_NON_DIR", over_file)
    );
    let into_itself = format!(
        "Invalid src or dest: cp returned EINVAL (cannot copy {old} to a subdirectory of self {inside}) {inside}"
    );
    assert_eq!(
        moves.refused("old/deep/new").await,
        told("ERR_FS_CP_EINVAL", into_itself)
    );
    assert!(moves.folder.exists("old/deep/x.txt"));
}

#[tokio::test(start_paused = true)]
async fn takes_a_copy_that_failed_away_and_says_why_it_failed() {
    let moves = moves();
    moves.disk.fail_always("copyfile", "y.txt", "ENOSPC");
    moves.disk.fail_always("rename", "old", "EXDEV");
    assert_eq!(moves.to("new").await.0.unwrap_err().code(), "ENOSPC");
    assert!(!moves.folder.exists("new") && moves.folder.exists("old/deep/x.txt"));
    // The rest that cannot be removed is not what is told.
    moves.disk.fail_always("unlink", "x.txt", "EBUSY");
    assert_eq!(moves.to("new").await.0.unwrap_err().code(), "ENOSPC");
    assert!(moves.folder.exists("new/deep/x.txt"));
    // What cannot be counted is not copied, so nothing is taken away.
    moves.disk.heal();
    moves.disk.fail_always("rename", "old", "EXDEV");
    moves.disk.fail_always("scandir", "deep", "EACCES");
    assert_eq!(moves.to("new").await.0.unwrap_err().code(), "EACCES");
    assert!(moves.folder.exists("new/deep/x.txt"));
}

/// Windows makes these links for a user in its Developer Mode.
#[tokio::test]
async fn a_link_leads_to_the_old_place() {
    let moves = moves();
    let sep = Platform::current().separator();
    let links = [
        (
            "file",
            format!("deep{sep}x.txt"),
            LinkKind::File,
            "old/deep/x.txt",
        ),
        ("folder", "deep".to_owned(), LinkKind::Directory, "old/deep"),
        ("nowhere", "gone".to_owned(), LinkKind::File, "old/gone"),
        (
            "elsewhere",
            moves.folder.at("other"),
            LinkKind::File,
            "other",
        ),
    ];
    for (name, target, kind, _) in &links {
        let link = moves.folder.at(&format!("old/{name}"));
        SystemFiles.make_link(target, &link, *kind).unwrap();
    }
    moves.disk.fail_always("rename", "old", "EXDEV");
    assert_eq!(
        moves.to("new").await.0.unwrap(),
        MovedBy::Copy { total_entries: 7 }
    );
    for (name, _, _, leads_to) in &links {
        let link = SystemFiles
            .read_link(&moves.folder.at(&format!("new/{name}")))
            .unwrap();
        assert_eq!(link, moves.folder.at(leads_to), "{name}");
    }
    assert_eq!(
        SystemFiles
            .read(&moves.folder.at("new/folder/x.txt"))
            .unwrap(),
        b"x"
    );
}

/// What cannot be asked about the new place is not taken for a free one, and the folder stays.
#[tokio::test]
async fn keeps_the_folder_when_the_new_place_cannot_be_asked_about() {
    for (call, path, target) in [("lstat", "new", "new"), ("stat", "made", "made/new")] {
        let moves = moves();
        moves.disk.fail_always("rename", "old", "EXDEV");
        moves.disk.fail_always(call, path, "EACCES");
        let error = moves.to(target).await.0.unwrap_err();
        assert_eq!(error.code(), "EACCES", "{call}");
        assert!(moves.folder.exists("old/deep/x.txt") && moves.folder.exists("old/y.txt"));
        assert!(!moves.folder.exists(target), "{call}");
    }
}

/// `fs.cp` of Node copies nothing that is not a file, a folder or a link.
#[tokio::test]
async fn refuses_a_project_that_holds_something_of_an_unknown_kind() {
    let moves = moves();
    moves.disk.make_unknown("y.txt");
    moves.disk.fail_always("rename", "old", "EXDEV");
    let error = moves.to("new").await.0.unwrap_err();
    assert_eq!(error.code(), "ERR_FS_CP_UNKNOWN");
    assert!(
        error
            .to_string()
            .contains("cannot copy an unknown file type"),
        "{error}"
    );
    assert!(moves.folder.exists("old/y.txt") && !moves.folder.exists("new"));
}

/// A project that is a link to a folder is copied as a link, which `fs.cp` puts over no folder.
#[cfg(unix)]
#[tokio::test]
async fn a_linked_project_is_not_copied_over_a_folder() {
    let moves = moves();
    let (linked, there) = (moves.folder.at("linked"), moves.folder.at("there"));
    std::os::unix::fs::symlink(moves.folder.at("old"), &linked).unwrap();
    moves.folder.write("there/kept.txt", "k");
    moves.disk.fail_always("rename", "linked", "EXDEV");
    let moved = moves.mover.move_directory(&linked, &there, |_| {}).await;
    let error = moved.unwrap_err();
    assert_eq!(error.code(), "ERR_FS_CP_NON_DIR_TO_DIR");
    assert_eq!(
        error.to_string(),
        format!(
            "Cannot overwrite directory with non-directory: cp returned ENOTDIR \
             (cannot overwrite directory {there} with non-directory {linked}) {there}"
        )
    );
    assert!(moves.folder.exists("old/deep/x.txt") && moves.folder.exists("linked"));
}

/// `fs.cp` of Node copies no socket and no pipe.
#[cfg(unix)]
#[tokio::test]
async fn refuses_a_project_that_holds_a_socket_or_a_pipe() {
    use std::os::unix::ffi::OsStrExt;

    for (name, code, said) in [
        ("socket", "ERR_FS_CP_SOCKET", "cannot copy a socket file"),
        ("pipe", "ERR_FS_CP_FIFO_PIPE", "cannot copy a FIFO pipe"),
    ] {
        let moves = moves();
        let path = moves.folder.at(&format!("old/{name}"));
        let _socket = if name == "socket" {
            Some(std::os::unix::net::UnixListener::bind(&path).unwrap())
        } else {
            let path = std::ffi::CString::new(std::ffi::OsStr::new(&path).as_bytes()).unwrap();
            // SAFETY: the path ends with a zero and lives through the call.
            assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
            None
        };
        moves.disk.fail_always("rename", "old", "EXDEV");
        let error = moves.to("new").await.0.unwrap_err();
        assert_eq!(error.code(), code);
        assert!(error.to_string().contains(said), "{error}");
        assert!(moves.folder.exists("old/deep/x.txt") && !moves.folder.exists("new"));
    }
}
