//! The disk, and its errors in the words and codes Node gives them, which the app shows and reports.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use kangentic_shared_domain::file_call::system_error;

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
    /// When the disk refuses. It says whether the file could not be opened, or not be filled.
    fn write(&self, path: &Path, content: &[u8]) -> Result<(), DiskError>;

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
            // Windows calls a file on the way "not found" or "already exists". Node looks, and says what it is.
            let is_unclear = matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::AlreadyExists
            );
            if is_unclear && path.ancestors().skip(1).any(Path::is_file) {
                return io::ErrorKind::NotADirectory.into();
            }
            error
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path).map_err(|error| or_a_folder(error, path))
    }

    fn write(&self, path: &Path, content: &[u8]) -> Result<(), DiskError> {
        let failed = |syscall, source| DiskError {
            syscall,
            path: path.to_path_buf(),
            target: None,
            source,
        };
        let mut file =
            File::create(path).map_err(|error| failed(Syscall::Open, or_a_folder(error, path)))?;
        file.write_all(content)
            .map_err(|error| failed(Syscall::Write, error))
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

/// Windows refuses a folder in a file's place like one it may not touch. Node looks, and says what it is.
fn or_a_folder(error: io::Error, path: &Path) -> io::Error {
    if error.kind() == io::ErrorKind::PermissionDenied && path.is_dir() {
        return io::ErrorKind::IsADirectory.into();
    }
    error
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
        write!(
            formatter,
            "{code}: {}, {}",
            errno_text(code),
            self.syscall.name()
        )?;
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

/// Keeps the kind, for callers that know only the standard library's error.
impl From<DiskError> for io::Error {
    fn from(error: DiskError) -> Self {
        Self::new(error.source.kind(), error)
    }
}

/// The error's text as Node writes it. `call` is Node's name for what was asked of the disk, with its paths.
#[must_use]
pub fn node_message(source: io::Error, call: &str) -> String {
    let error = DiskError {
        syscall: Syscall::Write,
        path: PathBuf::new(),
        target: None,
        source,
    };
    let text = error.to_string();
    let reason = text.strip_suffix("write").unwrap_or(&text);
    format!("{reason}{call}")
}

/// The name Node gives a system error.
#[must_use]
pub fn errno_name(error: &io::Error) -> &'static str {
    let error = system_error(error);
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
        23
        | 31
        | 110
        | 156
        | 205
        | 1101..=1104
        | 1106
        | 1111
        | 1117
        | 1129
        | 1165
        | 1166
        | 1393 => "EIO",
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

/// The numbers Linux and macOS share, and those of each that no kind of error names. The others go by their kind.
fn unix_errno(code: i32) -> Option<&'static str> {
    let (try_again, too_many_links) = if cfg!(target_os = "macos") {
        (35, 62)
    } else {
        (11, 40)
    };
    Some(match code {
        _ if code == try_again => "EAGAIN",
        _ if code == too_many_links => "ELOOP",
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
        23 => "ENFILE",
        24 => "EMFILE",
        26 => "ETXTBSY",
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
        "EAGAIN" => "resource temporarily unavailable",
        "EBADF" => "bad file descriptor",
        "EBUSY" => "resource busy or locked",
        "EEXIST" => "file already exists",
        "EINVAL" => "invalid argument",
        "EIO" => "i/o error",
        "EISDIR" => "illegal operation on a directory",
        "ELOOP" => "too many symbolic links encountered",
        "EMFILE" => "too many open files",
        "ENAMETOOLONG" => "name too long",
        "ENFILE" => "file table overflow",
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
        "ETXTBSY" => "text file is busy",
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

    /// Every code that is sorted here, so that a change of one shows. The list is that of the code itself, not yet
    /// held against libuv's. The numbers are those of Windows, and the look at them runs everywhere.
    #[test]
    fn every_windows_code_for_a_file_has_the_name_libuv_gives_it() {
        let names: [(&str, &[i32]); 22] = [
            ("EISDIR", &[1]),
            ("ENOENT", &[2, 3, 15, 123, 126, 161, 203, 267, 4392]),
            ("EMFILE", &[4]),
            ("EPERM", &[5, 1314]),
            ("EBADF", &[6, 1004]),
            ("ENOMEM", &[8, 14]),
            ("EINVAL", &[13, 87, 122, 1464]),
            ("EXDEV", &[17]),
            ("EROFS", &[19]),
            (
                "EIO",
                &[
                    23, 31, 110, 156, 205, 1101, 1102, 1103, 1104, 1106, 1111, 1117, 1129, 1165,
                    1166, 1393,
                ],
            ),
            ("EBUSY", &[32, 33, 231]),
            ("ENOSPC", &[39, 82, 112, 277, 1100]),
            ("ENOTSUP", &[50]),
            ("EEXIST", &[80, 183]),
            ("ETIMEDOUT", &[121]),
            ("ENOTEMPTY", &[145]),
            ("ENAMETOOLONG", &[206]),
            ("EACCES", &[740, 1920]),
            ("ELOOP", &[1921]),
            ("UNKNOWN", &[0]),
            ("UNKNOWN", &[53]),
            ("UNKNOWN", &[9999]),
        ];
        for (name, codes) in names {
            for code in codes {
                assert_eq!(windows_errno(*code), name, "{code}");
            }
        }
    }

    #[test]
    fn every_unix_code_for_a_file_has_its_name() {
        let (try_again, too_many_links) = if cfg!(target_os = "macos") {
            (35, 62)
        } else {
            (11, 40)
        };
        for (code, name) in [
            (try_again, "EAGAIN"),
            (too_many_links, "ELOOP"),
            (1, "EPERM"),
            (2, "ENOENT"),
            (5, "EIO"),
            (6, "ENXIO"),
            (9, "EBADF"),
            (12, "ENOMEM"),
            (13, "EACCES"),
            (16, "EBUSY"),
            (17, "EEXIST"),
            (18, "EXDEV"),
            (19, "ENODEV"),
            (20, "ENOTDIR"),
            (21, "EISDIR"),
            (22, "EINVAL"),
            (23, "ENFILE"),
            (24, "EMFILE"),
            (26, "ETXTBSY"),
            (28, "ENOSPC"),
            (30, "EROFS"),
        ] {
            assert_eq!(unix_errno(code), Some(name), "{code}");
        }
        assert_eq!(unix_errno(9999), None);
    }

    /// An error that came with no number of the system is named by its kind, and keeps its kind for a caller that
    /// knows only the standard library.
    #[test]
    fn an_error_without_a_number_is_named_by_what_happened() {
        use io::ErrorKind as Kind;
        for (kind, name) in [
            (Kind::NotFound, "ENOENT"),
            (Kind::PermissionDenied, "EACCES"),
            (Kind::AlreadyExists, "EEXIST"),
            (Kind::NotADirectory, "ENOTDIR"),
            (Kind::IsADirectory, "EISDIR"),
            (Kind::DirectoryNotEmpty, "ENOTEMPTY"),
            (Kind::ReadOnlyFilesystem, "EROFS"),
            (Kind::StorageFull, "ENOSPC"),
            (Kind::ResourceBusy, "EBUSY"),
            (Kind::CrossesDevices, "EXDEV"),
            (Kind::InvalidInput, "EINVAL"),
            (Kind::InvalidFilename, "ENAMETOOLONG"),
            (Kind::TimedOut, "ETIMEDOUT"),
            (Kind::OutOfMemory, "ENOMEM"),
            (Kind::BrokenPipe, "UNKNOWN"),
        ] {
            assert_eq!(errno_name(&kind.into()), name, "{kind:?}");
        }
        let failed = DiskError {
            syscall: Syscall::Mkdir,
            path: PathBuf::from("/data/a"),
            target: None,
            source: Kind::PermissionDenied.into(),
        };
        let plain = io::Error::from(failed);
        assert_eq!(plain.kind(), Kind::PermissionDenied);
        assert_eq!(
            plain.to_string(),
            "EACCES: permission denied, mkdir '/data/a'"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_codes_no_kind_names_are_told_apart() {
        let (try_again, too_many_links) = if cfg!(target_os = "macos") {
            (35, 62)
        } else {
            (11, 40)
        };
        for (code, name) in [
            (try_again, "EAGAIN"),
            (too_many_links, "ELOOP"),
            (23, "ENFILE"),
            (26, "ETXTBSY"),
        ] {
            assert_eq!(errno_name(&io::Error::from_raw_os_error(code)), name);
        }
    }

    /// The codes Node 24 gives on Windows and on Linux alike.
    #[test]
    fn what_is_in_the_way_is_named_as_node_does() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, "").unwrap();
        let code = |path: &Path| errno_name(&LocalDisk.create_folder(path).unwrap_err());
        assert_eq!(code(&file), "EEXIST");
        assert_eq!(code(&file.join("a")), "ENOTDIR");
        assert_eq!(code(&file.join("a").join("b")), "ENOTDIR");

        let read = LocalDisk.read(folder.path()).unwrap_err();
        assert_eq!(errno_name(&read), "EISDIR");
        let write = LocalDisk.write(folder.path(), b"").unwrap_err();
        assert_eq!((write.syscall, write.code()), (Syscall::Open, "EISDIR"));
    }
}
