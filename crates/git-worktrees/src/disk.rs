//! `original-fs.ts`: the disk, and its errors as Node words them.
//!
//! The original takes Node's own `fs` in place of the one Electron changes, which reads an `.asar` file as a
//! folder. Rust has only the one.
//!
//! A [`WorktreeDisk`] answers with the system's error. The functions of `dyn WorktreeDisk` name the call that
//! failed and its path, because what a removal reports depends on both.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat, SystemFiles};
use kangentic_agent_common::process::NodeError;
use kangentic_agent_launch::disk::Disk;

/// An error of the disk's.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{}", node.message)]
pub struct DiskError {
    /// `error.message` and `error.code`. Reports read an error of this type.
    pub node: NodeError,
    /// `error.errno`
    pub errno: i32,
    /// `error.syscall`
    pub syscall: &'static str,
    /// `error.path`
    pub path: String,
}

pub(crate) type DiskResult<T> = Result<T, DiskError>;

impl DiskError {
    /// The system's error for this call on this path.
    #[must_use]
    pub fn new(error: &io::Error, syscall: &'static str, path: &str) -> Self {
        Self::between(error, syscall, path, None)
    }

    /// [`DiskError::new`] for a call with two paths, such as `rename`.
    #[must_use]
    pub fn between(error: &io::Error, syscall: &'static str, path: &str, to: Option<&str>) -> Self {
        let code = code_of(error);
        let (errno, text) = CODES
            .iter()
            .find(|(known, ..)| *known == code)
            .map_or((-4094, "unknown error"), |(_, errno, text)| (*errno, *text));
        let to = to.map_or_else(String::new, |to| format!(" -> '{to}'"));
        Self {
            node: NodeError {
                message: format!("{code}: {text}, {syscall} '{path}'{to}"),
                code: Some(code.to_owned()),
            },
            errno: errno_of(error, errno),
            syscall,
            path: path.to_owned(),
        }
    }

    /// `error.code`
    #[must_use]
    pub fn code(&self) -> &str {
        self.node.code.as_deref().unwrap_or_default()
    }

    pub(crate) fn is(&self, code: &str) -> bool {
        self.code() == code
    }
}

/// Each code with the number and the words of `util.getSystemErrorMap()`.
const CODES: &[(&str, i32, &str)] = &[
    ("E2BIG", -4093, "argument list too long"),
    ("EACCES", -4092, "permission denied"),
    ("EBADF", -4083, "bad file descriptor"),
    ("EBUSY", -4082, "resource busy or locked"),
    ("EEXIST", -4075, "file already exists"),
    ("EINVAL", -4071, "invalid argument"),
    ("EIO", -4070, "i/o error"),
    ("EISDIR", -4068, "illegal operation on a directory"),
    ("ELOOP", -4067, "too many symbolic links encountered"),
    ("EMFILE", -4066, "too many open files"),
    ("ENAMETOOLONG", -4064, "name too long"),
    ("ENFILE", -4061, "file table overflow"),
    ("ENOENT", -4058, "no such file or directory"),
    ("ENOMEM", -4057, "not enough memory"),
    ("ENOSPC", -4055, "no space left on device"),
    ("ENOTDIR", -4052, "not a directory"),
    ("ENOTEMPTY", -4051, "directory not empty"),
    ("ENOTSUP", -4049, "operation not supported on socket"),
    ("EPERM", -4048, "operation not permitted"),
    ("EROFS", -4043, "read-only file system"),
    ("ETIMEDOUT", -4039, "connection timed out"),
    ("ETXTBSY", -4038, "text file is busy"),
    ("EXDEV", -4037, "cross-device link not permitted"),
    ("EMLINK", -4032, "too many links"),
];

/// Windows has numbers of libuv's own. Elsewhere it is the system's, below zero.
fn errno_of(error: &io::Error, on_windows: i32) -> i32 {
    match error.raw_os_error() {
        Some(number) if cfg!(unix) => -number,
        _ => on_windows,
    }
}

/// `uv_translate_sys_error`
#[cfg(windows)]
fn code_of(error: &io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(2 | 3 | 15 | 123 | 126 | 161 | 203 | 267 | 4392) => "ENOENT",
        Some(1) => "EISDIR",
        Some(4) => "EMFILE",
        Some(5 | 1314) => "EPERM",
        Some(740 | 998 | 1920) => "EACCES",
        Some(6 | 1004) => "EBADF",
        Some(32 | 33 | 231) => "EBUSY",
        Some(80 | 183) => "EEXIST",
        Some(145) => "ENOTEMPTY",
        Some(39 | 82 | 112 | 277 | 1100) => "ENOSPC",
        Some(19) => "EROFS",
        Some(17) => "EXDEV",
        Some(206) => "ENAMETOOLONG",
        Some(208) => "E2BIG",
        Some(1921) => "ELOOP",
        // 4390 is "not a reparse point", which `readlink` gives for an ordinary folder.
        Some(13 | 87 | 122 | 1464 | 4390) => "EINVAL",
        Some(8 | 14) => "ENOMEM",
        Some(50) => "ENOTSUP",
        Some(121) => "ETIMEDOUT",
        Some(23 | 1101..=1106 | 1111 | 1117 | 1129 | 1393) => "EIO",
        Some(_) => "UNKNOWN",
        None => code_of_kind(error.kind()),
    }
}

#[cfg(unix)]
fn code_of(error: &io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(libc::E2BIG) => "E2BIG",
        Some(libc::EACCES) => "EACCES",
        Some(libc::EBADF) => "EBADF",
        Some(libc::EBUSY) => "EBUSY",
        Some(libc::EEXIST) => "EEXIST",
        Some(libc::EINVAL) => "EINVAL",
        Some(libc::EIO) => "EIO",
        Some(libc::EISDIR) => "EISDIR",
        Some(libc::ELOOP) => "ELOOP",
        Some(libc::EMFILE) => "EMFILE",
        Some(libc::EMLINK) => "EMLINK",
        Some(libc::ENAMETOOLONG) => "ENAMETOOLONG",
        Some(libc::ENFILE) => "ENFILE",
        Some(libc::ENOENT) => "ENOENT",
        Some(libc::ENOMEM) => "ENOMEM",
        Some(libc::ENOSPC) => "ENOSPC",
        Some(libc::ENOTDIR) => "ENOTDIR",
        Some(libc::ENOTEMPTY) => "ENOTEMPTY",
        Some(libc::ENOTSUP) => "ENOTSUP",
        Some(libc::EPERM) => "EPERM",
        Some(libc::EROFS) => "EROFS",
        Some(libc::ETIMEDOUT) => "ETIMEDOUT",
        Some(libc::ETXTBSY) => "ETXTBSY",
        Some(libc::EXDEV) => "EXDEV",
        Some(_) => "UNKNOWN",
        None => code_of_kind(error.kind()),
    }
}

/// For an error no system call made. Rust refuses to read a reparse point that is no link by itself, where
/// Node says `EINVAL`.
fn code_of_kind(kind: io::ErrorKind) -> &'static str {
    match kind {
        io::ErrorKind::NotFound => "ENOENT",
        io::ErrorKind::PermissionDenied => "EACCES",
        io::ErrorKind::AlreadyExists => "EEXIST",
        io::ErrorKind::NotADirectory => "ENOTDIR",
        io::ErrorKind::IsADirectory => "EISDIR",
        io::ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        io::ErrorKind::ResourceBusy => "EBUSY",
        io::ErrorKind::CrossesDevices => "EXDEV",
        io::ErrorKind::WriteZero | io::ErrorKind::UnexpectedEof => "EIO",
        _ => "EINVAL",
    }
}

/// What kind of link to make, which only Windows tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// To a file.
    File,
    /// To a folder.
    Directory,
    /// To a folder of this computer, which needs no privilege. Elsewhere it is a link like any other.
    Junction,
}

/// What worktrees need of the disk beside what the rest of the app does. Each call blocks.
pub trait WorktreeDisk: Disk {
    /// `readlink`
    ///
    /// # Errors
    /// When the path is no link, or cannot be read.
    fn read_link(&self, path: &str) -> io::Result<String>;

    /// `symlink(target, link, kind)`
    ///
    /// # Errors
    /// When something is there already, or the system refuses.
    fn make_link(&self, target: &str, link: &str, kind: LinkKind) -> io::Result<()>;

    /// `unlink`, which on Windows takes a link to a folder away too.
    ///
    /// # Errors
    /// When the path is a folder, or the system refuses.
    fn unlink(&self, path: &str) -> io::Result<()>;

    /// `chmod`. Windows knows only whether a file may be written.
    ///
    /// # Errors
    /// When the system refuses.
    fn set_mode(&self, path: &str, mode: u32) -> io::Result<()>;

    /// Whether the owner may not write the file: `!(stats.mode & 0o200)`.
    ///
    /// # Errors
    /// When the path cannot be looked at.
    fn is_read_only(&self, path: &str) -> io::Result<bool>;

    /// `utimes`: the contents changed at this time, in nanoseconds since 1970, and were read when those of
    /// `source` were.
    ///
    /// # Errors
    /// When the system refuses.
    fn set_times(&self, path: &str, modified_ns: i128, source: &str) -> io::Result<()>;
}

impl WorktreeDisk for SystemFiles {
    #[cfg(windows)]
    fn is_read_only(&self, path: &str) -> io::Result<bool> {
        std::fs::symlink_metadata(path).map(|found| found.permissions().readonly())
    }

    #[cfg(unix)]
    fn is_read_only(&self, path: &str) -> io::Result<bool> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(path).map(|found| found.permissions().mode() & 0o200 == 0)
    }

    fn set_times(&self, path: &str, modified_ns: i128, source: &str) -> io::Result<()> {
        let since_1970 = |nanoseconds: i128| {
            let nanoseconds = u64::try_from(nanoseconds.unsigned_abs()).unwrap_or(u64::MAX);
            std::time::Duration::from_nanos(nanoseconds)
        };
        let modified = if modified_ns < 0 {
            std::time::UNIX_EPOCH - since_1970(modified_ns)
        } else {
            std::time::UNIX_EPOCH + since_1970(modified_ns)
        };
        let read = std::fs::metadata(source)?.accessed()?;
        let times = std::fs::FileTimes::new()
            .set_modified(modified)
            .set_accessed(read);
        let mut options = std::fs::OpenOptions::new();
        // Enough for the times, and allowed on a file nobody may write.
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::access_mode(&mut options, FILE_WRITE_ATTRIBUTES);
        #[cfg(unix)]
        options.read(true);
        options.open(path)?.set_times(times)
    }

    fn read_link(&self, path: &str) -> io::Result<String> {
        std::fs::read_link(path).map(|target| target.to_string_lossy().into_owned())
    }

    #[cfg(windows)]
    fn make_link(&self, target: &str, link: &str, kind: LinkKind) -> io::Result<()> {
        match kind {
            LinkKind::File => std::os::windows::fs::symlink_file(target, link),
            LinkKind::Directory => std::os::windows::fs::symlink_dir(target, link),
            LinkKind::Junction => junction::create(target, link),
        }
    }

    #[cfg(unix)]
    fn make_link(&self, target: &str, link: &str, _kind: LinkKind) -> io::Result<()> {
        std::os::unix::fs::symlink(target, link)
    }

    #[cfg(windows)]
    fn unlink(&self, path: &str) -> io::Result<()> {
        use std::os::windows::fs::FileTypeExt;
        let is_folder_link = std::fs::symlink_metadata(path)?.file_type().is_symlink_dir();
        if is_folder_link {
            std::fs::remove_dir(path)
        } else {
            std::fs::remove_file(path)
        }
    }

    #[cfg(unix)]
    fn unlink(&self, path: &str) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    #[cfg(windows)]
    fn set_mode(&self, path: &str, mode: u32) -> io::Result<()> {
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_readonly(mode & 0o200 == 0);
        std::fs::set_permissions(path, permissions)
    }

    #[cfg(unix)]
    fn set_mode(&self, path: &str, mode: u32) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
}

#[cfg(windows)]
const FILE_WRITE_ATTRIBUTES: u32 = 0x100;

/// Each call by the name Node gives it in an error.
impl dyn WorktreeDisk + '_ {
    pub(crate) fn lstat(&self, path: &str) -> DiskResult<FileStat> {
        self.link_stat(path)
            .map_err(|error| DiskError::new(&error, "lstat", path))
    }

    pub(crate) fn stat_path(&self, path: &str) -> DiskResult<FileStat> {
        self.stat(path)
            .map_err(|error| DiskError::new(&error, "stat", path))
    }

    pub(crate) fn readlink(&self, path: &str) -> DiskResult<String> {
        self.read_link(path)
            .map_err(|error| DiskError::new(&error, "readlink", path))
    }

    pub(crate) fn realpath(&self, path: &str) -> DiskResult<String> {
        self.real_path(path)
            .map_err(|error| DiskError::new(&error, "realpath", path))
    }

    pub(crate) fn symlink(&self, target: &str, link: &str, kind: LinkKind) -> DiskResult<()> {
        self.make_link(target, link, kind)
            .map_err(|error| DiskError::between(&error, "symlink", target, Some(link)))
    }

    pub(crate) fn unlink_path(&self, path: &str) -> DiskResult<()> {
        self.unlink(path)
            .map_err(|error| DiskError::new(&error, "unlink", path))
    }

    pub(crate) fn rmdir(&self, path: &str) -> DiskResult<()> {
        self.remove_directory(path)
            .map_err(|error| DiskError::new(&error, "rmdir", path))
    }

    pub(crate) fn chmod(&self, path: &str, mode: u32) -> DiskResult<()> {
        self.set_mode(path, mode)
            .map_err(|error| DiskError::new(&error, "chmod", path))
    }

    /// `mkdir(path, { recursive: true })`
    pub(crate) fn mkdir_all(&self, path: &str) -> DiskResult<()> {
        self.create_directories(path)
            .map_err(|error| DiskError::new(&error, "mkdir", path))
    }

    /// The names in a folder, on macOS and Linux in the order of their bytes, as `readdir` of Node has them.
    pub(crate) fn readdir(&self, path: &str, platform: Platform) -> DiskResult<Vec<String>> {
        let mut names = self
            .names_in(path)
            .map_err(|error| DiskError::new(&error, "scandir", path))?;
        if !platform.is_windows() {
            names.sort_unstable();
        }
        Ok(names)
    }

    /// `readFile(path, 'utf8')`. A folder fails with `EISDIR`, which Windows does not say.
    pub(crate) fn read_utf8(&self, path: &str) -> DiskResult<String> {
        match self.read_text(path) {
            Ok(text) => Ok(text),
            Err(_)
                if self
                    .stat(path)
                    .is_ok_and(|found| found.kind == EntryKind::Directory) =>
            {
                let error = io::Error::from(io::ErrorKind::IsADirectory);
                let mut error = DiskError::new(&error, "read", path);
                error.node.message = "EISDIR: illegal operation on a directory, read".to_owned();
                Err(error)
            }
            Err(error) => Err(DiskError::new(&error, "open", path)),
        }
    }

    pub(crate) fn write_file(&self, path: &str, contents: &[u8]) -> DiskResult<()> {
        self.write(path, contents)
            .map_err(|error| DiskError::new(&error, "open", path))
    }

    pub(crate) fn copy_file(&self, from: &str, to: &str) -> DiskResult<()> {
        self.copy(from, to)
            .map_err(|error| DiskError::between(&error, "copyfile", from, Some(to)))
    }

    pub(crate) fn utimes(&self, path: &str, modified_ns: i128, source: &str) -> DiskResult<()> {
        self.set_times(path, modified_ns, source)
            .map_err(|error| DiskError::new(&error, "utime", path))
    }

    /// `fs.renameSync(from, to)`
    ///
    /// # Errors
    /// With the system's reason.
    pub fn rename_path(&self, from: &str, to: &str) -> DiskResult<()> {
        self.rename(from, to)
            .map_err(|error| DiskError::between(&error, "rename", from, Some(to)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk() -> &'static dyn WorktreeDisk {
        &SystemFiles
    }

    #[test]
    fn says_what_failed_and_where() {
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join("gone").to_str().unwrap().to_owned();
        let error = disk().lstat(&missing).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("ENOENT: no such file or directory, lstat '{missing}'")
        );
        assert_eq!(
            (error.code(), error.syscall, &error.path),
            ("ENOENT", "lstat", &missing)
        );
        assert_eq!(error.errno, if cfg!(windows) { -4058 } else { -2 });
        let error = disk().rename_path(&missing, "b").unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("ENOENT: no such file or directory, rename '{missing}' -> 'b'")
        );
    }

    /// Whether an ordinary folder counts as a link hangs on this code.
    #[test]
    fn a_folder_and_a_file_are_no_links() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_str().unwrap();
        assert_eq!(disk().readlink(path).unwrap_err().code(), "EINVAL");
        let file = format!("{path}/a.txt");
        disk().write_file(&file, b"a").unwrap();
        assert_eq!(disk().readlink(&file).unwrap_err().code(), "EINVAL");
        // What Rust says of a reparse point that is no link.
        assert_eq!(
            code_of(&io::Error::other("Unsupported reparse point type")),
            "EINVAL"
        );
    }

    #[test]
    fn takes_a_link_away_and_leaves_what_it_points_at() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
        disk().mkdir_all(&at("real")).unwrap();
        disk().write_file(&at("real/kept"), b"kept").unwrap();
        disk()
            .symlink(&at("real"), &at("link"), LinkKind::Junction)
            .unwrap();
        assert_eq!(disk().lstat(&at("link")).unwrap().kind, EntryKind::Link);
        assert_eq!(disk().readlink(&at("link")).unwrap(), at("real"));
        disk().unlink_path(&at("link")).unwrap();
        assert_eq!(disk().lstat(&at("link")).unwrap_err().code(), "ENOENT");
        assert_eq!(disk().read_utf8(&at("real/kept")).unwrap(), "kept");
        assert!(["EPERM", "EISDIR"].contains(&disk().unlink_path(&at("real")).unwrap_err().code()));
        assert_eq!(disk().rmdir(&at("real")).unwrap_err().code(), "ENOTEMPTY");
        assert_eq!(disk().read_utf8(&at("real")).unwrap_err().code(), "EISDIR");
    }
}
