//! The disk, behind a trait, and what an answer of it proves.
//!
//! The calls block, as the disk does. So does every function here that takes a [`Disk`] or [`Files`]: async code
//! runs it on tokio's threads for blocking work.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files, SystemFiles, is_not_found};
use kangentic_shared_types::SessionIdStoreEvidence;

use crate::js::Pattern;

/// A file open for reading. It stays the same file when another takes its place.
pub trait OpenFile: Send {
    /// How long it is now.
    ///
    /// # Errors
    /// When the system does not say.
    fn size(&self) -> io::Result<u64>;

    /// The `length` bytes from `position` on, or fewer only where the file ends.
    ///
    /// # Errors
    /// When they cannot be read.
    fn read_at(&self, position: u64, length: usize) -> io::Result<Vec<u8>>;
}

/// What this crate does with files beside what every adapter does.
pub trait Disk: Files {
    /// # Errors
    /// When the file cannot be opened for reading.
    fn open(&self, path: &str) -> io::Result<Box<dyn OpenFile>>;

    /// The names in a folder, each with what it is, in any order. A link is not followed.
    ///
    /// # Errors
    /// When the folder cannot be read.
    fn entries_in(&self, folder: &str) -> io::Result<Vec<(String, EntryKind)>>;

    /// Writes at the end of the file, which it makes when there is none.
    ///
    /// # Errors
    /// When the file cannot be written.
    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()>;
}

impl OpenFile for File {
    fn size(&self) -> io::Result<u64> {
        self.metadata().map(|metadata| metadata.len())
    }

    fn read_at(&self, position: u64, length: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; length];
        let mut filled = 0;
        while filled < length {
            let at = position + filled as u64;
            #[cfg(windows)]
            let read = std::os::windows::fs::FileExt::seek_read(self, &mut bytes[filled..], at);
            #[cfg(unix)]
            let read = std::os::unix::fs::FileExt::read_at(self, &mut bytes[filled..], at);
            match read {
                Ok(0) => break,
                Ok(count) => filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                // Windows has an error for a read at the end of a file.
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error),
            }
        }
        bytes.truncate(filled);
        Ok(bytes)
    }
}

impl Disk for SystemFiles {
    fn open(&self, path: &str) -> io::Result<Box<dyn OpenFile>> {
        Ok(Box::new(File::open(path)?))
    }

    fn entries_in(&self, folder: &str) -> io::Result<Vec<(String, EntryKind)>> {
        fs::read_dir(folder)?
            .map(|entry| {
                let entry = entry?;
                let file_type = entry.file_type()?;
                let kind = if file_type.is_symlink() {
                    EntryKind::Link
                } else if file_type.is_dir() {
                    EntryKind::Directory
                } else if file_type.is_file() {
                    EntryKind::File
                } else {
                    EntryKind::Other
                };
                Ok((entry.file_name().to_string_lossy().into_owned(), kind))
            })
            .collect()
    }

    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?
            .write_all(contents)
    }
}

/// `bytes.toString('utf-8')`
pub(crate) fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Does work that waits for the disk on a thread for that.
pub(crate) async fn blocking<Host, Answer>(
    host: &Arc<Host>,
    work: impl FnOnce(&Host) -> Answer + Send + 'static,
) -> Answer
where
    Host: Send + Sync + ?Sized + 'static,
    Answer: Send + 'static,
{
    let host = Arc::clone(host);
    match tokio::task::spawn_blocking(move || work(&host)).await {
        Ok(answer) => answer,
        // The runtime ends before the work began, and with it this wait.
        Err(failure) if failure.is_cancelled() => std::future::pending().await,
        Err(failure) => std::panic::resume_unwind(failure.into_panic()),
    }
}

/// Puts the names of a folder in the order `readdir` of Node has them: by their bytes on macOS and Linux, where
/// Rust leaves them as the disk has them. On Windows both leave them so.
fn in_node_order<Entry>(
    platform: Platform,
    mut entries: Vec<Entry>,
    name: impl Fn(&Entry) -> &str,
) -> Vec<Entry> {
    if !platform.is_windows() {
        entries.sort_by(|left, right| name(left).as_bytes().cmp(name(right).as_bytes()));
    }
    entries
}

/// `readdirSync(folder)`
pub(crate) fn names_in_order(
    files: &(impl Files + ?Sized),
    platform: Platform,
    folder: &str,
) -> io::Result<Vec<String>> {
    let names = files.names_in(folder)?;
    Ok(in_node_order(platform, names, String::as_str))
}

/// `readdirSync(folder, { withFileTypes: true })`
pub(crate) fn entries_in_order(
    disk: &(impl Disk + ?Sized),
    platform: Platform,
    folder: &str,
) -> io::Result<Vec<(String, EntryKind)>> {
    let entries = disk.entries_in(folder)?;
    Ok(in_node_order(platform, entries, |(name, _)| name))
}

/// What an answer of the disk proves about a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    Present,
    /// Nothing is there, and nothing else went wrong.
    Missing,
    /// It could not be asked: a locked file, or a folder this user may not read.
    Unknown,
}

pub fn file_state_of(files: &(impl Files + ?Sized), path: &str) -> FileState {
    match files.stat(path) {
        Ok(_) => FileState::Present,
        Err(error) if is_not_found(&error) => FileState::Missing,
        Err(_) => FileState::Unknown,
    }
}

/// Whether the path is proven to lead nowhere. A resume gives a conversation up on nothing less.
pub fn is_confirmed_missing(files: &(impl Files + ?Sized), path: &str) -> bool {
    file_state_of(files, path) == FileState::Missing
}

/// Whether an absolute path is one of this computer. On Windows a Linux path is not: it would be read as a
/// folder of the current drive.
#[must_use]
pub fn names_a_file_here(absolute_path: &str, platform: Platform) -> bool {
    // A drive, or a server and its share.
    static ROOT: Pattern = Pattern::new(r"^(?:[A-Za-z]:|[\\/]{2}[^\\/]+[\\/]+[^\\/])");
    !platform.is_windows() || ROOT.matches(absolute_path)
}

/// Whether an agent keeps its conversations at this path, which is a file or a folder.
pub fn path_store_evidence(
    files: &(impl Files + ?Sized),
    path: &str,
    kind: EntryKind,
) -> SessionIdStoreEvidence {
    match files.stat(path) {
        Ok(stat) if stat.kind == kind => SessionIdStoreEvidence::Present,
        Ok(_) => SessionIdStoreEvidence::Absent,
        Err(error) if is_not_found(&error) => SessionIdStoreEvidence::Absent,
        Err(_) => SessionIdStoreEvidence::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read of the disk that breaks is a fault of the app, and is heard as one.
    #[tokio::test]
    #[should_panic(expected = "the read broke")]
    async fn hands_on_what_broke_the_work_it_waits_for() {
        blocking(&Arc::new(()), |()| std::panic::panic_any("the read broke")).await
    }

    #[cfg(unix)]
    #[test]
    fn calls_what_is_no_file_and_no_folder_another_thing() {
        let folder = tempfile::tempdir().unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(folder.path().join("s")).unwrap();
        let entries = SystemFiles
            .entries_in(&folder.path().to_string_lossy())
            .unwrap();
        assert_eq!(entries, [("s".to_owned(), EntryKind::Other)]);
    }

    #[test]
    fn reads_a_real_file_in_parts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a").to_string_lossy().into_owned();
        SystemFiles.append(&path, b"one").unwrap();
        SystemFiles.append(&path, b" two").unwrap();
        let file = SystemFiles.open(&path).unwrap();
        assert_eq!(file.size().unwrap(), 7);
        assert_eq!(file.read_at(2, 3).unwrap(), b"e t");
        assert_eq!(file.read_at(5, 9).unwrap(), b"wo");
        assert_eq!(file.read_at(7, 9).unwrap(), b"");
        fs::create_dir(folder.path().join("b")).unwrap();
        let mut entries = SystemFiles
            .entries_in(&folder.path().to_string_lossy())
            .unwrap();
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        let expected = [
            ("a".to_owned(), EntryKind::File),
            ("b".to_owned(), EntryKind::Directory),
        ];
        assert_eq!(entries, expected);
    }
}
