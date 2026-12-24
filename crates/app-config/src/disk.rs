//! The disk, and its errors in the words and codes Node gives them, which the app shows and reports.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The files and folders this crate reads and writes.
pub trait Disk: Send + Sync {
    /// Whether something is there. It follows links, so a link whose target is gone is not there.
    fn exists(&self, path: &Path) -> bool;

    /// Whether the path itself is a link. A Windows junction is one.
    fn is_link(&self, path: &Path) -> bool;

    /// Makes a folder and those above it. One that is there already is no error.
    ///
    /// # Errors
    /// When the disk refuses.
    fn create_folder(&self, path: &Path) -> io::Result<()>;

    /// # Errors
    /// When the disk refuses.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// Writes over the file as it stands, without a second file.
    ///
    /// # Errors
    /// When the disk refuses.
    fn write(&self, path: &Path, content: &[u8]) -> io::Result<()>;

    /// Puts a file in the place of another.
    ///
    /// # Errors
    /// When the disk refuses.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// # Errors
    /// When the disk refuses.
    fn stamp(&self, path: &Path) -> io::Result<FileStamp>;
}

/// What tells that a file changed, without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub modified: SystemTime,
    pub size: u64,
}

/// This computer's disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalDisk;

impl Disk for LocalDisk {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_link(&self, path: &Path) -> bool {
        path.symlink_metadata()
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path).map_err(|error| {
            // Windows calls a file on the way "not found". Node looks, and says what it is.
            if error.kind() == io::ErrorKind::NotFound && path.ancestors().any(Path::is_file) {
                return io::ErrorKind::NotADirectory.into();
            }
            error
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn write(&self, path: &Path, content: &[u8]) -> io::Result<()> {
        fs::write(path, content)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn stamp(&self, path: &Path) -> io::Result<FileStamp> {
        let metadata = fs::metadata(path)?;
        Ok(FileStamp {
            modified: metadata.modified()?,
            size: metadata.len(),
        })
    }
}

/// What was asked of the disk, by the name Node gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syscall {
    Mkdir,
    Open,
    Rename,
    Write,
}

impl Syscall {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Mkdir => "mkdir",
            Self::Open => "open",
            Self::Rename => "rename",
            Self::Write => "write",
        }
    }
}

/// A failed call. Its text is Node's: `ENOENT: no such file or directory, mkdir 'Z:\data'`.
#[derive(Debug, thiserror::Error)]
pub struct DiskError {
    pub syscall: Syscall,
    pub path: PathBuf,
    /// Where a rename was going.
    pub target: Option<PathBuf>,
    pub source: io::Error,
}

impl DiskError {
    /// The error's code, such as `ENOENT`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        errno_name(&self.source)
    }
}

impl fmt::Display for DiskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = self.code();
        write!(formatter, "{code}: {}, {}", errno_text(code), self.syscall.name())?;
        // Node names no path for a write to a file that is open already.
        if self.syscall != Syscall::Write {
            write!(formatter, " '{}'", self.path.display())?;
        }
        if let Some(target) = &self.target {
            write!(formatter, " -> '{}'", target.display())?;
        }
        Ok(())
    }
}

/// The name Node gives a system error.
#[must_use]
pub fn errno_name(error: &io::Error) -> &'static str {
    let named = if cfg!(windows) {
        error.raw_os_error().map(windows_errno)
    } else {
        error.raw_os_error().and_then(unix_errno)
    };
    named.unwrap_or_else(|| kind_errno(error.kind()))
}

/// `uv_translate_sys_error` of libuv, for the codes a file or a folder can fail with.
fn windows_errno(code: i32) -> &'static str {
    match code {
        1 => "EISDIR",
        2 | 3 | 15 | 123 | 126 | 161 | 203 | 267 | 4392 => "ENOENT",
        4 => "EMFILE",
        5 | 1314 => "EPERM",
        6 | 1004 => "EBADF",
        8 | 14 => "ENOMEM",
        13 | 87 | 122 | 1464 => "EINVAL",
        17 => "EXDEV",
        19 => "EROFS",
        23 | 31 | 110 | 156 | 205 | 1101..=1104 | 1106 | 1111 | 1117 | 1129 | 1165 | 1166 | 1393 => "EIO",
        32 | 33 | 231 => "EBUSY",
        39 | 82 | 112 | 277 | 1100 => "ENOSPC",
        50 => "ENOTSUP",
        80 | 183 => "EEXIST",
        121 => "ETIMEDOUT",
        145 => "ENOTEMPTY",
        206 => "ENAMETOOLONG",
        740 | 1920 => "EACCES",
        1921 => "ELOOP",
        _ => "UNKNOWN",
    }
}

/// The numbers Linux and macOS share. The others go by their kind.
fn unix_errno(code: i32) -> Option<&'static str> {
    Some(match code {
        1 => "EPERM",
        2 => "ENOENT",
        5 => "EIO",
        6 => "ENXIO",
        9 => "EBADF",
        12 => "ENOMEM",
        13 => "EACCES",
        16 => "EBUSY",
        17 => "EEXIST",
        18 => "EXDEV",
        19 => "ENODEV",
        20 => "ENOTDIR",
        21 => "EISDIR",
        22 => "EINVAL",
        24 => "EMFILE",
        28 => "ENOSPC",
        30 => "EROFS",
        _ => return None,
    })
}

fn kind_errno(kind: io::ErrorKind) -> &'static str {
    match kind {
        io::ErrorKind::NotFound => "ENOENT",
        io::ErrorKind::PermissionDenied => "EACCES",
        io::ErrorKind::AlreadyExists => "EEXIST",
        io::ErrorKind::NotADirectory => "ENOTDIR",
        io::ErrorKind::IsADirectory => "EISDIR",
        io::ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        io::ErrorKind::ReadOnlyFilesystem => "EROFS",
        io::ErrorKind::StorageFull => "ENOSPC",
        io::ErrorKind::ResourceBusy => "EBUSY",
        io::ErrorKind::CrossesDevices => "EXDEV",
        io::ErrorKind::InvalidInput => "EINVAL",
        io::ErrorKind::InvalidFilename => "ENAMETOOLONG",
        io::ErrorKind::TimedOut => "ETIMEDOUT",
        io::ErrorKind::OutOfMemory => "ENOMEM",
        _ => "UNKNOWN",
    }
}

/// `uv_strerror`.
fn errno_text(code: &str) -> &'static str {
    match code {
        "EACCES" => "permission denied",
        "EBADF" => "bad file descriptor",
        "EBUSY" => "resource busy or locked",
        "EEXIST" => "file already exists",
        "EINVAL" => "invalid argument",
        "EIO" => "i/o error",
        "EISDIR" => "illegal operation on a directory",
        "ELOOP" => "too many symbolic links encountered",
        "EMFILE" => "too many open files",
        "ENAMETOOLONG" => "name too long",
        "ENODEV" => "no such device",
        "ENOENT" => "no such file or directory",
        "ENOMEM" => "not enough memory",
        "ENOSPC" => "no space left on device",
        "ENOTDIR" => "not a directory",
        "ENOTEMPTY" => "directory not empty",
        "ENOTSUP" => "operation not supported on socket",
        "ENXIO" => "no such device or address",
        "EPERM" => "operation not permitted",
        "EROFS" => "read-only file system",
        "ETIMEDOUT" => "connection timed out",
        "EXDEV" => "cross-device link not permitted",
        _ => "unknown error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn a_code_has_the_words_node_gives_it() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "errno-text") {
            case.assert_returns(&errno_text(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn an_error_reads_as_node_writes_it() {
        let error = |syscall, target: Option<&str>| DiskError {
            syscall,
            path: PathBuf::from("/data/a"),
            target: target.map(PathBuf::from),
            source: io::ErrorKind::NotFound.into(),
        };
        for (error, text) in [
            (
                error(Syscall::Mkdir, None),
                "ENOENT: no such file or directory, mkdir '/data/a'",
            ),
            (
                error(Syscall::Rename, Some("/data/b")),
                "ENOENT: no such file or directory, rename '/data/a' -> '/data/b'",
            ),
            (
                error(Syscall::Write, None),
                "ENOENT: no such file or directory, write",
            ),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn windows_codes_are_sorted_as_libuv_does() {
        for (code, name) in [
            (5, "EPERM"),
            (32, "EBUSY"),
            (53, "UNKNOWN"),
            (112, "ENOSPC"),
            (183, "EEXIST"),
        ] {
            assert_eq!(windows_errno(code), name, "{code}");
        }
    }
}
