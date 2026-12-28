//! The disk, behind a trait: what the original does through `node:fs`.
//!
//! The calls block, as the disk does. Async code makes them on tokio's threads for blocking work.

use std::io;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

mod system;
pub use system::SystemFiles;

#[cfg(test)]
mod memory;
#[cfg(test)]
pub use memory::MemoryFiles;

/// What a path leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    File,
    Directory,
    /// Only [`Files::link_stat`] answers this.
    Link,
    /// A socket, a pipe or a device.
    Other,
}

/// What the disk says about a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStat {
    pub kind: EntryKind,
    pub size: u64,
    /// When the contents changed last, in nanoseconds since 1970: `mtimeNs`.
    pub modified_ns: i128,
    /// The file's number on its disk, or 0 when the system does not tell: `ino`.
    pub inode: u64,
    /// The number of the user who owns it. Windows has none.
    pub owner: Option<u32>,
    /// Who may do what with it: `mode`. Windows has none.
    pub mode: Option<u32>,
}

/// `process.getuid()`: the user this process runs as. Windows has none.
#[must_use]
pub fn current_user_id() -> Option<u32> {
    #[cfg(unix)]
    let user = Some(unix::user());
    #[cfg(not(unix))]
    let user = None;
    user
}

/// What tells a file from another that takes its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIdentity {
    /// The path with every link resolved.
    pub real_path: String,
    /// The number of its disk: `dev`.
    pub device: u64,
    /// Its number on that disk: `ino`.
    pub inode: u64,
    pub size: u64,
    /// `mtimeNs`
    pub modified_ns: i128,
}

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

/// Whether Node calls the error `ELOOP`: links that lead to each other.
#[must_use]
pub fn is_link_loop(error: &io::Error) -> bool {
    #[cfg(unix)]
    let code = libc::ELOOP;
    // ERROR_CANT_RESOLVE_FILENAME
    #[cfg(not(unix))]
    let code = 1921;
    error.raw_os_error() == Some(code)
}

/// The disk.
pub trait Files: Send + Sync {
    /// Follows links.
    fn stat(&self, path: &str) -> io::Result<FileStat>;
    /// About a link itself, not what it leads to.
    fn link_stat(&self, path: &str) -> io::Result<FileStat>;
    /// The path with every link resolved.
    fn real_path(&self, path: &str) -> io::Result<String>;
    /// About the file at the end of every link.
    fn identity(&self, path: &str) -> io::Result<FileIdentity>;
    /// Whether it is a file, and its mode lets this user start it. Windows has no mode.
    fn is_executable(&self, path: &str) -> bool;
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;
    /// The first `length` bytes, or all of a shorter file.
    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>>;
    /// The names in a folder.
    fn names_in(&self, directory: &str) -> io::Result<Vec<String>>;
    /// The names in a folder, each with what it is, a link as a link.
    fn kinds_in(&self, directory: &str) -> io::Result<Vec<(String, EntryKind)>> {
        let kind_of = |name: String| {
            let stat = self.link_stat(&format!("{directory}/{name}"));
            (name, stat.map_or(EntryKind::Other, |stat| stat.kind))
        };
        Ok(self.names_in(directory)?.into_iter().map(kind_of).collect())
    }
    /// Replaces the file when it is there.
    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()>;
    fn copy(&self, from: &str, to: &str) -> io::Result<()>;
    /// Replaces `to` when it is there.
    fn rename(&self, from: &str, to: &str) -> io::Result<()>;
    fn remove_file(&self, path: &str) -> io::Result<()>;
    /// Only an empty folder.
    fn remove_directory(&self, path: &str) -> io::Result<()>;
    /// A folder and all in it. One that is not there is fine.
    fn remove_tree(&self, path: &str) -> io::Result<()>;
    /// With the folders above it. One that is there is fine.
    fn create_directories(&self, path: &str) -> io::Result<()>;
    /// One folder that only this user can open. One that is there already is an error.
    fn create_private_directory(&self, path: &str) -> io::Result<()>;
    /// Lets only this user open the folder. Windows has no such setting.
    fn make_private(&self, directory: &str) -> io::Result<()>;
    /// A new folder whose name starts with `prefix`, which is a whole path.
    fn create_temp_directory(&self, prefix: &str) -> io::Result<String>;

    /// Bad bytes become U+FFFD.
    fn read_text(&self, path: &str) -> io::Result<String> {
        self.read(path)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// `fs.existsSync(path)`
    fn exists(&self, path: &str) -> bool {
        self.stat(path).is_ok()
    }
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
