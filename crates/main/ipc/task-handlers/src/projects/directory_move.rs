//! `directory-move.ts`: moves a folder to another place, on another disk too.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{BoxFuture, join};
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, FileStat, is_not_found};
use kangentic_git_worktrees::disk::{DiskError, LinkKind, WorktreeDisk};
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_git_worktrees::worktrees::DirectoryMoves;
use kangentic_git_worktrees::{WorktreeError, Worktrees};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// `TRANSIENT_HANDLE_CODES`: a program still holds something in the folder, and may let go of it soon.
const TRANSIENT_HANDLE_CODES: [&str; 4] = ["EBUSY", "EPERM", "EACCES", "ENOTEMPTY"];

const MAX_RENAME_ATTEMPTS: u32 = 5;

const COPY_PROGRESS_THROTTLE_MS: i64 = 100;

/// How far a copy is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyProgress {
    pub copied_entries: u64,
    pub total_entries: u64,
}

/// `MoveDirectoryResult`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovedBy {
    Rename,
    /// The folder is still at its old place, too.
    Copy {
        total_entries: u64,
    },
}

/// Why a folder was not moved.
#[derive(Debug, thiserror::Error)]
pub enum MoveError {
    #[error(transparent)]
    Disk(#[from] DiskError),
    /// What `fs.cp` of Node refuses to copy.
    #[error("{message}")]
    Refused { code: &'static str, message: String },
}

impl MoveError {
    /// `error.code`
    #[must_use]
    pub fn code(&self) -> &str {
        match self {
            Self::Disk(error) => error.code(),
            Self::Refused { code, .. } => code,
        }
    }
}

/// `renameWithRetry`, as the worktrees use it too.
#[derive(Clone)]
pub struct FolderRenames {
    pub disk: Arc<dyn WorktreeDisk>,
}

impl DirectoryMoves for FolderRenames {
    fn rename_with_retry<'a>(
        &'a self,
        from: &'a str,
        to: &'a str,
    ) -> BoxFuture<'a, Result<(), DiskError>> {
        Box::pin(async move {
            let mut attempt = 0;
            loop {
                let disk = Arc::clone(&self.disk);
                let (source, target) = (from.to_owned(), to.to_owned());
                let renamed = blocking(move || disk.rename_path(&source, &target)).await;
                attempt += 1;
                match renamed {
                    Err(error)
                        if self.is_transient(error.code()) && attempt < MAX_RENAME_ATTEMPTS =>
                    {
                        tokio::time::sleep(Duration::from_millis(100 << (attempt - 1))).await;
                    }
                    ended => return ended,
                }
            }
        })
    }

    fn is_transient(&self, code: &str) -> bool {
        TRANSIENT_HANDLE_CODES.contains(&code)
    }
}

impl fmt::Debug for FolderRenames {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FolderRenames")
            .finish_non_exhaustive()
    }
}

/// Moves and removes whole folders.
#[derive(Clone)]
pub struct DirectoryMover {
    pub renames: FolderRenames,
    /// What removes a folder.
    pub worktrees: Worktrees,
    pub clock: Arc<dyn Clock>,
}

impl DirectoryMover {
    /// `moveDirectory`. After a copy the folder is still at its old place, for the caller to remove.
    ///
    /// # Errors
    /// With the system's reason. What was copied by then is taken away again.
    pub async fn move_directory(
        &self,
        from: &str,
        to: &str,
        mut on_copy_progress: impl FnMut(CopyProgress),
    ) -> Result<MovedBy, MoveError> {
        match self.renames.rename_with_retry(from, to).await {
            Ok(()) => return Ok(MovedBy::Rename),
            Err(error) if error.code() == "EXDEV" => {}
            Err(error) => return Err(error.into()),
        }
        let (progress, mut heard) = unbounded_channel();
        let copy = Copy {
            disk: Arc::clone(&self.renames.disk),
            clock: Arc::clone(&self.clock),
            platform: Platform::current(),
            progress,
            copied_entries: 0,
            total_entries: 0,
            last_told_ms: 0,
        };
        let (source, target) = (from.to_owned(), to.to_owned());
        let copying = blocking(move || copy.run(&source, &target));
        let telling = async {
            // It ends when the copy lets go of its end.
            while let Some(progress) = heard.recv().await {
                on_copy_progress(progress);
            }
        };
        let (copied, ()) = join(copying, telling).await;
        match copied {
            Ok(total_entries) => Ok(MovedBy::Copy { total_entries }),
            Err(CopyFailure::Counting(error)) => Err(error),
            Err(CopyFailure::Copying(error)) => {
                // Kept from the original: this takes away a folder that was at the new place before, too. When it fails, a
                // part of the copy stays there. The caller hears why the copy failed.
                let _ = self.remove_directory_tree(to).await;
                Err(error)
            }
        }
    }

    /// `removeDirectoryTree`
    ///
    /// # Errors
    /// With the system's reason, after a few tries.
    pub async fn remove_directory_tree(&self, folder: &str) -> Result<(), WorktreeError> {
        let options = RemoveWithRetryOptions {
            delays: vec![Duration::ZERO],
            inner_max_retries: 3,
            inner_retry_delay: Duration::from_millis(200),
            budget: None,
        };
        self.worktrees.remove_with_retry(folder, &options).await
    }
}

impl fmt::Debug for DirectoryMover {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DirectoryMover")
            .finish_non_exhaustive()
    }
}

/// Only a failure while something is copied leaves something to take away.
enum CopyFailure {
    Counting(MoveError),
    Copying(MoveError),
}

/// A path as errors name it, and as the disk is asked for it.
#[derive(Clone)]
struct Place {
    shown: String,
    exact: String,
}

impl Place {
    fn of(platform: Platform, path: &str) -> Self {
        let resolved = platform.resolve(&[path]);
        Self {
            shown: path.to_owned(),
            exact: exact(platform, resolved),
        }
    }

    fn child(&self, platform: Platform, name: &str) -> Self {
        Self {
            shown: platform.join(&[&self.shown, name]),
            exact: format!(
                "{}{}{name}",
                self.exact.trim_end_matches(platform.separator()),
                platform.separator()
            ),
        }
    }
}

/// What the disk of this computer is asked for, for a path.
pub(crate) fn exact_here(path: &str) -> String {
    Place::of(Platform::current(), path).exact
}

/// The path as Node gives it to Windows, which otherwise takes a dot or a space off the end of a name.
fn exact(platform: Platform, resolved: String) -> String {
    if !platform.is_windows() || resolved.starts_with(r"\\?\") || resolved.starts_with(r"\\.\") {
        return resolved;
    }
    match resolved.strip_prefix(r"\\") {
        Some(share) => format!(r"\\?\UNC\{share}"),
        None => format!(r"\\?\{resolved}"),
    }
}

/// `fs.promises.cp` with the options the original gives it, on a thread for work that blocks.
struct Copy {
    disk: Arc<dyn WorktreeDisk>,
    clock: Arc<dyn Clock>,
    platform: Platform,
    progress: UnboundedSender<CopyProgress>,
    copied_entries: u64,
    total_entries: u64,
    last_told_ms: i64,
}

impl Copy {
    fn run(mut self, from: &str, to: &str) -> Result<u64, CopyFailure> {
        let (source, target) = (Place::of(self.platform, from), Place::of(self.platform, to));
        self.total_entries = self.count(&source).map_err(CopyFailure::Counting)?;
        self.tell(true);
        self.copy(&source, &target).map_err(CopyFailure::Copying)?;
        self.tell(true);
        Ok(self.total_entries)
    }

    fn tell(&mut self, is_forced: bool) {
        let now = self.clock.now_ms();
        if !is_forced && now - self.last_told_ms < COPY_PROGRESS_THROTTLE_MS {
            return;
        }
        self.last_told_ms = now;
        // Nobody listens once the move was given up.
        let _ = self.progress.send(CopyProgress {
            copied_entries: self.copied_entries,
            total_entries: self.total_entries,
        });
    }

    /// `countEntries`
    fn count(&self, folder: &Place) -> Result<u64, MoveError> {
        let mut total = 0;
        for (name, kind) in self.entries(folder, "scandir")? {
            total += 1;
            if kind == EntryKind::Directory {
                total += self.count(&folder.child(self.platform, &name))?;
            }
        }
        Ok(total)
    }

    fn entries(
        &self,
        folder: &Place,
        call: &'static str,
    ) -> Result<Vec<(String, EntryKind)>, MoveError> {
        let entries = self.disk.entries_in(&folder.exact);
        Ok(entries.map_err(|error| DiskError::new(&error, call, &folder.shown))?)
    }

    fn stat(&self, place: &Place) -> Result<FileStat, MoveError> {
        let stat = self.disk.link_stat(&place.exact);
        Ok(stat.map_err(|error| DiskError::new(&error, "lstat", &place.shown))?)
    }

    /// The first call of `cp`. Node also refuses to copy a folder onto itself and into itself through a link,
    /// which two disks rule out.
    fn copy(&mut self, source: &Place, target: &Place) -> Result<(), MoveError> {
        let stat = self.stat(source)?;
        self.check_target(stat, source, target)?;
        let parent = Place::of(self.platform, &self.platform.dirname(&target.shown));
        match self.disk.stat(&parent.exact) {
            Ok(_) => {}
            Err(error) if is_not_found(&error) => {
                let made = self.disk.create_directories(&parent.exact);
                made.map_err(|error| DiskError::new(&error, "mkdir", &parent.shown))?;
            }
            Err(error) => return Err(DiskError::new(&error, "stat", &parent.shown).into()),
        }
        self.copy_entry(stat, source, target)
    }

    /// `checkPaths`, and that nothing is at the target, which `errorOnExist` refuses for each kind of entry.
    fn check_target(
        &self,
        stat: FileStat,
        source: &Place,
        target: &Place,
    ) -> Result<(), MoveError> {
        let is_folder = stat.kind == EntryKind::Directory;
        match self.disk.link_stat(&target.exact) {
            Err(error) if is_not_found(&error) => {}
            Err(error) => return Err(DiskError::new(&error, "lstat", &target.shown).into()),
            Ok(there) if is_folder && there.kind != EntryKind::Directory => {
                let what = format!(
                    "cannot overwrite non-directory {} with directory {}",
                    target.shown, source.shown
                );
                return Err(refusal(Refusal::FolderOverFile, &what, target));
            }
            Ok(there) if !is_folder && there.kind == EntryKind::Directory => {
                let what = format!(
                    "cannot overwrite directory {} with non-directory {}",
                    target.shown, source.shown
                );
                return Err(refusal(Refusal::FileOverFolder, &what, target));
            }
            Ok(_) => {
                let what = format!("{} already exists", target.shown);
                return Err(refusal(Refusal::Exists, &what, target));
            }
        }
        if is_folder && self.is_inside(&source.shown, &target.shown) {
            let what = format!(
                "cannot copy {} to a subdirectory of self {}",
                source.shown, target.shown
            );
            return Err(refusal(Refusal::Invalid, &what, target));
        }
        Ok(())
    }

    /// `isSrcSubdir`
    fn is_inside(&self, folder: &str, path: &str) -> bool {
        let (folder, path) = (
            self.platform.resolve(&[folder]),
            self.platform.resolve(&[path]),
        );
        let parts = |path: &str| -> Vec<String> {
            let parts = path
                .split(self.platform.separator())
                .filter(|part| !part.is_empty());
            parts.map(str::to_owned).collect()
        };
        parts(&path).starts_with(&parts(&folder))
    }

    fn copy_entry(
        &mut self,
        stat: FileStat,
        source: &Place,
        target: &Place,
    ) -> Result<(), MoveError> {
        match stat.kind {
            EntryKind::Directory => self.copy_folder(stat, source, target),
            EntryKind::File => self.copy_file(stat, source, target),
            EntryKind::Link => self.copy_link(source, target),
            EntryKind::Other => {
                const KIND_BITS: u32 = 0o170_000;
                match stat.mode.map(|mode| mode & KIND_BITS) {
                    // A device, which is read like a file.
                    Some(0o020_000 | 0o060_000) => self.copy_file(stat, source, target),
                    Some(0o140_000) => {
                        let what = format!("cannot copy a socket file: {}", target.shown);
                        Err(refusal(Refusal::Socket, &what, target))
                    }
                    Some(0o010_000) => {
                        let what = format!("cannot copy a FIFO pipe: {}", target.shown);
                        Err(refusal(Refusal::Pipe, &what, target))
                    }
                    _ => {
                        let what = format!("cannot copy an unknown file type: {}", target.shown);
                        Err(refusal(Refusal::Unknown, &what, target))
                    }
                }
            }
        }
    }

    fn copy_folder(
        &mut self,
        stat: FileStat,
        source: &Place,
        target: &Place,
    ) -> Result<(), MoveError> {
        let made = self.disk.make_directory(&target.exact);
        made.map_err(|error| DiskError::new(&error, "mkdir", &target.shown))?;
        for (name, _) in self.entries(source, "opendir")? {
            let source = source.child(self.platform, &name);
            let target = target.child(self.platform, &name);
            self.copied_entries += 1;
            self.tell(false);
            let stat = self.stat(&source)?;
            self.check_target(stat, &source, &target)?;
            self.copy_entry(stat, &source, &target)?;
        }
        self.set_mode(target, self.mode_of(stat, source)?)
    }

    /// `stats.mode`. Windows knows only whether a file may be written.
    fn mode_of(&self, stat: FileStat, place: &Place) -> Result<u32, MoveError> {
        if let Some(mode) = stat.mode {
            return Ok(mode);
        }
        let read_only = self.disk.is_read_only(&place.exact);
        let read_only = read_only.map_err(|error| DiskError::new(&error, "lstat", &place.shown))?;
        Ok(if read_only { 0o444 } else { 0o666 })
    }

    fn set_mode(&self, place: &Place, mode: u32) -> Result<(), MoveError> {
        let set = self.disk.set_mode(&place.exact, mode);
        Ok(set.map_err(|error| DiskError::new(&error, "chmod", &place.shown))?)
    }

    fn copy_file(&self, stat: FileStat, source: &Place, target: &Place) -> Result<(), MoveError> {
        let mode = self.mode_of(stat, source)?;
        let copied = self.disk.copy(&source.exact, &target.exact);
        copied.map_err(|error| {
            DiskError::between(&error, "copyfile", &source.shown, Some(&target.shown))
        })?;
        if mode & 0o200 == 0 {
            // Else its times cannot be set.
            self.set_mode(target, mode | 0o200)?;
        }
        // Asked again, because the copy has read the file.
        let about = |error: io::Error| DiskError::new(&error, "stat", &source.shown);
        let modified = self.disk.stat(&source.exact).map_err(about)?.modified_ns;
        let accessed = self.disk.accessed_ns(&source.exact).map_err(about)?;
        let set = self
            .disk
            .set_times(&target.exact, as_date(modified), Some(as_date(accessed)));
        set.map_err(|error| DiskError::new(&error, "utime", &target.shown))?;
        self.set_mode(target, mode)
    }

    /// Kept from the original, which leaves `verbatimSymlinks` off: a relative link becomes an absolute one to
    /// the OLD place. The app then removes that place, and the link leads nowhere.
    fn copy_link(&self, source: &Place, target: &Place) -> Result<(), MoveError> {
        let link = self.disk.read_link(&source.exact);
        let mut link = link.map_err(|error| DiskError::new(&error, "readlink", &source.shown))?;
        if !self.platform.is_absolute(&link) {
            link = self
                .platform
                .resolve(&[&self.platform.dirname(&source.shown), &link]);
        }
        // Without a kind Node looks at what the link leads to.
        let leads_to = self.disk.stat(&link).map(|stat| stat.kind);
        let kind = if matches!(leads_to, Ok(EntryKind::Directory)) {
            LinkKind::Directory
        } else {
            LinkKind::File
        };
        let made = self.disk.make_link(&link, &target.exact, kind);
        Ok(made
            .map_err(|error| DiskError::between(&error, "symlink", &link, Some(&target.shown)))?)
    }
}

/// The time a `Date` keeps of it, which has whole milliseconds.
const fn as_date(nanoseconds: i128) -> i128 {
    (nanoseconds + 500_000).div_euclid(1_000_000) * 1_000_000
}

/// The errors of `fs.cp`.
#[derive(Clone, Copy)]
enum Refusal {
    Exists,
    FolderOverFile,
    FileOverFolder,
    Invalid,
    Socket,
    Pipe,
    Unknown,
}

fn refusal(refusal: Refusal, what: &str, target: &Place) -> MoveError {
    let (code, text, system_code) = match refusal {
        Refusal::Exists => ("ERR_FS_CP_EEXIST", "Target already exists", "EEXIST"),
        Refusal::FolderOverFile => (
            "ERR_FS_CP_DIR_TO_NON_DIR",
            "Cannot overwrite non-directory with directory",
            "EISDIR",
        ),
        Refusal::FileOverFolder => (
            "ERR_FS_CP_NON_DIR_TO_DIR",
            "Cannot overwrite directory with non-directory",
            "ENOTDIR",
        ),
        Refusal::Invalid => ("ERR_FS_CP_EINVAL", "Invalid src or dest", "EINVAL"),
        Refusal::Socket => ("ERR_FS_CP_SOCKET", "Cannot copy a socket file", "EINVAL"),
        Refusal::Pipe => ("ERR_FS_CP_FIFO_PIPE", "Cannot copy a FIFO pipe", "EINVAL"),
        Refusal::Unknown => (
            "ERR_FS_CP_UNKNOWN",
            "Cannot copy an unknown file type",
            "EINVAL",
        ),
    };
    MoveError::Refused {
        code,
        message: format!(
            "{text}: cp returned {system_code} ({what}) {}",
            target.shown
        ),
    }
}

/// Runs work that waits for the disk on a thread for that.
pub(crate) async fn blocking<Answer: Send + 'static>(
    work: impl FnOnce() -> Answer + Send + 'static,
) -> Answer {
    match tokio::task::spawn_blocking(work).await {
        Ok(answer) => answer,
        // The runtime ends, and with it this wait.
        Err(error) if error.is_cancelled() => std::future::pending().await,
        Err(error) => std::panic::resume_unwind(error.into_panic()),
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::Platform;

    use super::{blocking, exact};

    /// `path.toNamespacedPath` of Node, for a share of the network and for a drive.
    #[test]
    fn a_folder_of_a_network_share_is_asked_for_as_a_share() {
        for (path, asked) in [
            (r"\\server\share\project", r"\\?\UNC\server\share\project"),
            (r"C:\Users\dev\project.", r"\\?\C:\Users\dev\project."),
            (r"\\?\C:\Users\dev", r"\\?\C:\Users\dev"),
        ] {
            assert_eq!(exact(Platform::Windows, path.to_owned()), asked);
        }
    }

    #[tokio::test]
    #[should_panic(expected = "the disk thread broke")]
    async fn a_panic_of_work_on_another_thread_is_not_swallowed() {
        blocking::<()>(|| panic!("the disk thread broke")).await;
    }
}
