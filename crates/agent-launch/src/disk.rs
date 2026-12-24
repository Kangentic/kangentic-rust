//! The disk, behind a trait.
//!
//! The calls block, as the disk does. So does every function here that takes a [`Disk`]: async code runs it on
//! tokio's threads for blocking work.

use std::io;

/// What a path leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    File,
    Directory,
    /// Only [`Disk::entries_in`] answers this: a link is not followed there.
    Link,
    /// A socket, a pipe or a device.
    Other,
}

/// What the disk says about the file or folder at the end of every link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStat {
    pub kind: EntryKind,
    pub size: u64,
    /// When the contents changed last, in nanoseconds since 1970: `mtimeNs`.
    pub modified_ns: i128,
    /// The file's number on its disk, or 0 when the system does not tell: `ino`.
    pub inode: u64,
}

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

/// What this crate does with files.
pub trait Disk: Send + Sync {
    /// Follows links.
    ///
    /// # Errors
    /// When nothing is there, or the system does not say.
    fn stat(&self, path: &str) -> io::Result<FileStat>;

    /// # Errors
    /// When the file cannot be opened for reading.
    fn open(&self, path: &str) -> io::Result<Box<dyn OpenFile>>;

    /// # Errors
    /// When the file cannot be read.
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;

    /// The names in a folder, each with what it is.
    ///
    /// # Errors
    /// When the folder cannot be read.
    fn entries_in(&self, folder: &str) -> io::Result<Vec<(String, EntryKind)>>;

    /// The whole file. Bad bytes become U+FFFD.
    ///
    /// # Errors
    /// When the file cannot be read.
    fn read_text(&self, path: &str) -> io::Result<String> {
        self.read(path).map(|bytes| text_of(&bytes))
    }

    /// `fs.existsSync(path)`
    fn exists(&self, path: &str) -> bool {
        self.stat(path).is_ok()
    }
}

/// `bytes.toString('utf-8')`
pub(crate) fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
