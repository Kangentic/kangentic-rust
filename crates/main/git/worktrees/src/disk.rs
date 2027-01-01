//! `original-fs.ts`: the disk, and its errors as Node words them.
//!
//! The original takes Node's own `fs` in place of the one Electron changes, which reads an `.asar` file as a
//! folder. Rust has only the one.
//!
//! A [`WorktreeDisk`] answers with the system's error. The functions of `dyn WorktreeDisk` name the call that
//! failed and its path, because what a removal reports depends on both.

use std::borrow::Cow;
use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat, SystemFiles};
use kangentic_agent_common::process::NodeError;
use kangentic_agent_launch::disk::Disk;
#[cfg(windows)]
use kangentic_git_core::worktree::windows_error_codes::code_of_windows_error;
use kangentic_shared_domain::file_call::system_error;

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
        let code = if is_file_read_as_a_folder(error, syscall) {
            "ENOTDIR"
        } else {
            code_of(error)
        };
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
    ("EADDRINUSE", -4091, "address already in use"),
    ("EAGAIN", -4088, "resource temporarily unavailable"),
    ("EBADF", -4083, "bad file descriptor"),
    ("EBUSY", -4082, "resource busy or locked"),
    ("ECANCELED", -4081, "operation canceled"),
    ("ECHARSET", -4080, "invalid Unicode character"),
    ("ECONNABORTED", -4079, "software caused connection abort"),
    ("ECONNREFUSED", -4078, "connection refused"),
    ("ECONNRESET", -4077, "connection reset by peer"),
    ("EEXIST", -4075, "file already exists"),
    ("EFAULT", -4074, "bad address in system call argument"),
    ("EFTYPE", -4028, "inappropriate file type or format"),
    ("EHOSTUNREACH", -4073, "host is unreachable"),
    ("EINVAL", -4071, "invalid argument"),
    ("EIO", -4070, "i/o error"),
    ("EISDIR", -4068, "illegal operation on a directory"),
    ("ELOOP", -4067, "too many symbolic links encountered"),
    ("EMFILE", -4066, "too many open files"),
    ("ENAMETOOLONG", -4064, "name too long"),
    ("ENETUNREACH", -4062, "network is unreachable"),
    ("ENFILE", -4061, "file table overflow"),
    ("ENOENT", -4058, "no such file or directory"),
    ("ENOMEM", -4057, "not enough memory"),
    ("ENOSPC", -4055, "no space left on device"),
    ("ENOTCONN", -4053, "socket is not connected"),
    ("ENOTDIR", -4052, "not a directory"),
    ("ENOTEMPTY", -4051, "directory not empty"),
    ("ENOTSUP", -4049, "operation not supported on socket"),
    ("EOF", -4095, "end of file"),
    ("EPERM", -4048, "operation not permitted"),
    ("EPIPE", -4047, "broken pipe"),
    ("EROFS", -4043, "read-only file system"),
    ("ETIMEDOUT", -4039, "connection timed out"),
    ("ETXTBSY", -4038, "text file is busy"),
    ("EXDEV", -4037, "cross-device link not permitted"),
    ("EMLINK", -4032, "too many links"),
];

/// Windows has numbers of libuv's own. Elsewhere it is the system's, below zero.
fn errno_of(error: &io::Error, on_windows: i32) -> i32 {
    match system_error(error).raw_os_error() {
        Some(number) if cfg!(unix) => -number,
        _ => on_windows,
    }
}

/// `error.errno` of a program that did not start.
pub(crate) fn errno_of_start(code: &str) -> Option<i32> {
    #[cfg(unix)]
    let known = [
        ("E2BIG", -libc::E2BIG),
        ("EACCES", -libc::EACCES),
        ("EAGAIN", -libc::EAGAIN),
        ("EMFILE", -libc::EMFILE),
        ("ENOENT", -libc::ENOENT),
        ("ENOMEM", -libc::ENOMEM),
    ];
    #[cfg(windows)]
    let known = CODES.iter().map(|(code, errno, _)| (*code, *errno));
    known
        .into_iter()
        .find(|(known, _)| *known == code)
        .map(|(_, errno)| errno)
}

/// `uv_fs_scandir` tells a file from a folder that is not there. Every other call gives both the same number.
fn is_file_read_as_a_folder(error: &io::Error, syscall: &str) -> bool {
    const ERROR_DIRECTORY: i32 = 267;
    cfg!(windows) && syscall == "scandir" && error.raw_os_error() == Some(ERROR_DIRECTORY)
}

/// The path as Node gives it to Windows, which otherwise takes a dot or a space off the end of a name and may
/// read `nul` as a device. Only a path with such a name changes.
#[cfg(windows)]
fn exact(path: &str) -> Cow<'_, str> {
    let platform = Platform::Windows;
    if !platform.is_absolute(path) || path.starts_with(r"\\?\") || path.starts_with(r"\\.\") {
        return Cow::Borrowed(path);
    }
    let resolved = platform.resolve(&[path]);
    if std::path::absolute(&resolved).is_ok_and(|seen| seen.as_os_str() == resolved.as_str()) {
        return Cow::Borrowed(path);
    }
    Cow::Owned(match resolved.strip_prefix(r"\\") {
        Some(share) => format!(r"\\?\UNC\{share}"),
        None => format!(r"\\?\{resolved}"),
    })
}

#[cfg(not(windows))]
const fn exact(path: &str) -> Cow<'_, str> {
    Cow::Borrowed(path)
}

/// `error.code`
#[cfg(windows)]
fn code_of(error: &io::Error) -> &'static str {
    /// Libuv's `readlink` gives it for an ordinary folder.
    const ERROR_NOT_A_REPARSE_POINT: i32 = 4390;
    match system_error(error).raw_os_error() {
        Some(ERROR_NOT_A_REPARSE_POINT) => "EINVAL",
        Some(number) => code_of_windows_error(number).unwrap_or("UNKNOWN"),
        None => code_of_kind(error.kind()),
    }
}

#[cfg(unix)]
fn code_of(error: &io::Error) -> &'static str {
    match system_error(error).raw_os_error() {
        Some(libc::E2BIG) => "E2BIG",
        Some(libc::EACCES) => "EACCES",
        Some(libc::EAGAIN) => "EAGAIN",
        Some(libc::EBADF) => "EBADF",
        Some(libc::EBUSY) => "EBUSY",
        // What a folder of the network or of another program says when its other end is gone.
        Some(libc::ECONNABORTED) => "ECONNABORTED",
        Some(libc::ECONNREFUSED) => "ECONNREFUSED",
        Some(libc::ECONNRESET) => "ECONNRESET",
        Some(libc::EEXIST) => "EEXIST",
        Some(libc::EHOSTUNREACH) => "EHOSTUNREACH",
        Some(libc::EINVAL) => "EINVAL",
        Some(libc::EIO) => "EIO",
        Some(libc::EISDIR) => "EISDIR",
        Some(libc::ELOOP) => "ELOOP",
        Some(libc::EMFILE) => "EMFILE",
        Some(libc::EMLINK) => "EMLINK",
        Some(libc::ENAMETOOLONG) => "ENAMETOOLONG",
        Some(libc::ENETUNREACH) => "ENETUNREACH",
        Some(libc::ENFILE) => "ENFILE",
        Some(libc::ENOENT) => "ENOENT",
        Some(libc::ENOMEM) => "ENOMEM",
        Some(libc::ENOSPC) => "ENOSPC",
        Some(libc::ENOTCONN) => "ENOTCONN",
        Some(libc::ENOTDIR) => "ENOTDIR",
        Some(libc::ENOTEMPTY) => "ENOTEMPTY",
        Some(libc::ENOTSUP) => "ENOTSUP",
        Some(libc::EPERM) => "EPERM",
        Some(libc::EPIPE) => "EPIPE",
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

    /// When the file was read last, in nanoseconds since 1970.
    ///
    /// # Errors
    /// When the path cannot be looked at.
    fn accessed_ns(&self, path: &str) -> io::Result<i128>;

    /// `utimes`: when the contents changed, and when they were read, in nanoseconds since 1970. Without the
    /// second, that time stays.
    ///
    /// # Errors
    /// When the system refuses.
    fn set_times(&self, path: &str, modified_ns: i128, accessed_ns: Option<i128>)
    -> io::Result<()>;

    /// `mkdir` of one folder, in a folder that is there.
    ///
    /// # Errors
    /// When something is there already, or the folder above is not.
    fn make_directory(&self, path: &str) -> io::Result<()>;
}

fn time_at(nanoseconds: i128) -> SystemTime {
    let apart = u64::try_from(nanoseconds.unsigned_abs()).unwrap_or(u64::MAX);
    let apart = Duration::from_nanos(apart);
    if nanoseconds < 0 {
        UNIX_EPOCH - apart
    } else {
        UNIX_EPOCH + apart
    }
}

fn nanoseconds_at(time: SystemTime) -> i128 {
    let count = |apart: Duration| i128::try_from(apart.as_nanos()).unwrap_or(i128::MAX);
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => count(after),
        Err(before) => -count(before.duration()),
    }
}

/// The time a `Date` keeps of it, which has whole milliseconds.
const fn as_date(nanoseconds: i128) -> i128 {
    (nanoseconds + 500_000).div_euclid(1_000_000) * 1_000_000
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

    fn accessed_ns(&self, path: &str) -> io::Result<i128> {
        std::fs::metadata(path)?.accessed().map(nanoseconds_at)
    }

    fn make_directory(&self, path: &str) -> io::Result<()> {
        std::fs::create_dir(path)
    }

    fn set_times(
        &self,
        path: &str,
        modified_ns: i128,
        accessed_ns: Option<i128>,
    ) -> io::Result<()> {
        let mut times = std::fs::FileTimes::new().set_modified(time_at(modified_ns));
        if let Some(accessed_ns) = accessed_ns {
            times = times.set_accessed(time_at(accessed_ns));
        }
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
        // Windows follows no relative link with a `/` in it, so Node writes the other one.
        let is_relative = !Platform::Windows.is_absolute(target);
        let target = &*if is_relative {
            Cow::Owned(target.replace('/', r"\"))
        } else {
            Cow::Borrowed(target)
        };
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
        let is_folder_link = std::fs::symlink_metadata(path)?
            .file_type()
            .is_symlink_dir();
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
        self.link_stat(&exact(path))
            .map_err(|error| DiskError::new(&error, "lstat", path))
    }

    pub(crate) fn stat_path(&self, path: &str) -> DiskResult<FileStat> {
        self.stat(&exact(path))
            .map_err(|error| DiskError::new(&error, "stat", path))
    }

    pub(crate) fn readlink(&self, path: &str) -> DiskResult<String> {
        self.read_link(&exact(path))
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
        self.unlink(&exact(path))
            .map_err(|error| DiskError::new(&error, "unlink", path))
    }

    pub(crate) fn rmdir(&self, path: &str) -> DiskResult<()> {
        self.remove_directory(&exact(path))
            .map_err(|error| DiskError::new(&error, "rmdir", path))
    }

    pub(crate) fn chmod(&self, path: &str, mode: u32) -> DiskResult<()> {
        self.set_mode(&exact(path), mode)
            .map_err(|error| DiskError::new(&error, "chmod", path))
    }

    /// `mkdir(path, { recursive: true })`
    pub(crate) fn mkdir_all(&self, path: &str) -> DiskResult<()> {
        self.create_directories(&exact(path)).map_err(|error| {
            let known = DiskError::new(&error, "mkdir", path);
            // Rust's error is about the file in the way, further up.
            if known.is("EEXIST") && self.link_stat(&exact(path)).is_err() {
                return DiskError::new(&io::ErrorKind::NotADirectory.into(), "mkdir", path);
            }
            known
        })
    }

    /// `mkdir(path)`
    pub(crate) fn mkdir(&self, path: &str) -> DiskResult<()> {
        self.make_directory(&exact(path))
            .map_err(|error| DiskError::new(&error, "mkdir", path))
    }

    /// `!(stats.mode & 0o200)`
    pub(crate) fn may_not_be_written(&self, path: &str) -> DiskResult<bool> {
        self.is_read_only(&exact(path))
            .map_err(|error| DiskError::new(&error, "lstat", path))
    }

    /// `stats.atime`, when the system tells.
    pub(crate) fn last_read(&self, path: &str) -> Option<i128> {
        self.accessed_ns(&exact(path)).ok()
    }

    /// The names in a folder, on macOS and Linux in the order of their bytes, as `readdir` of Node has them.
    pub(crate) fn readdir(&self, path: &str, platform: Platform) -> DiskResult<Vec<String>> {
        let mut names = self
            .names_in(&exact(path))
            .map_err(|error| DiskError::new(&error, "scandir", path))?;
        if !platform.is_windows() {
            names.sort_unstable();
        }
        Ok(names)
    }

    /// `readFile(path, 'utf8')`. A folder fails with `EISDIR`, which Windows does not say.
    pub(crate) fn read_utf8(&self, path: &str) -> DiskResult<String> {
        match self.read_text(&exact(path)) {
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
        self.write(&exact(path), contents)
            .map_err(|error| DiskError::new(&error, "open", path))
    }

    pub(crate) fn copy_file(&self, from: &str, to: &str) -> DiskResult<()> {
        self.copy(&exact(from), &exact(to))
            .map_err(|error| DiskError::between(&error, "copyfile", from, Some(to)))
    }

    /// `utimes(path, atime, mtime)`
    pub(crate) fn utimes(
        &self,
        path: &str,
        accessed_ns: Option<i128>,
        modified_ns: i128,
    ) -> DiskResult<()> {
        self.set_times(&exact(path), as_date(modified_ns), accessed_ns.map(as_date))
            .map_err(|error| DiskError::new(&error, "utime", path))
    }

    /// `fs.renameSync(from, to)`
    ///
    /// # Errors
    /// With the system's reason.
    pub fn rename_path(&self, from: &str, to: &str) -> DiskResult<()> {
        self.rename(&exact(from), &exact(to))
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
        // In the same folder, because the working folder may be on another disk, which is another error.
        let target = folder.path().join("b").to_str().unwrap().to_owned();
        let error = disk().rename_path(&missing, &target).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("ENOENT: no such file or directory, rename '{missing}' -> '{target}'")
        );
    }

    /// Numbers and words are what `util.getSystemErrorMap()` of Node 24 lists on Windows.
    #[cfg(windows)]
    #[test]
    fn words_each_error_as_node_does() {
        for (system, errno, words) in [
            (208, -4093, "E2BIG: argument list too long"),
            (1920, -4092, "EACCES: permission denied"),
            (1227, -4091, "EADDRINUSE: address already in use"),
            (232, -4088, "EAGAIN: resource temporarily unavailable"),
            (6, -4083, "EBADF: bad file descriptor"),
            (32, -4082, "EBUSY: resource busy or locked"),
            (995, -4081, "ECANCELED: operation canceled"),
            (1113, -4080, "ECHARSET: invalid Unicode character"),
            (
                1236,
                -4079,
                "ECONNABORTED: software caused connection abort",
            ),
            (1225, -4078, "ECONNREFUSED: connection refused"),
            (64, -4077, "ECONNRESET: connection reset by peer"),
            (183, -4075, "EEXIST: file already exists"),
            (998, -4074, "EFAULT: bad address in system call argument"),
            (193, -4028, "EFTYPE: inappropriate file type or format"),
            (1232, -4073, "EHOSTUNREACH: host is unreachable"),
            (4390, -4071, "EINVAL: invalid argument"),
            (31, -4070, "EIO: i/o error"),
            (1, -4068, "EISDIR: illegal operation on a directory"),
            (1921, -4067, "ELOOP: too many symbolic links encountered"),
            (4, -4066, "EMFILE: too many open files"),
            (206, -4064, "ENAMETOOLONG: name too long"),
            (1231, -4062, "ENETUNREACH: network is unreachable"),
            (2, -4058, "ENOENT: no such file or directory"),
            (8, -4057, "ENOMEM: not enough memory"),
            (112, -4055, "ENOSPC: no space left on device"),
            (2250, -4053, "ENOTCONN: socket is not connected"),
            (145, -4051, "ENOTEMPTY: directory not empty"),
            (50, -4049, "ENOTSUP: operation not supported on socket"),
            (109, -4095, "EOF: end of file"),
            (5, -4048, "EPERM: operation not permitted"),
            (233, -4047, "EPIPE: broken pipe"),
            (19, -4043, "EROFS: read-only file system"),
            (121, -4039, "ETIMEDOUT: connection timed out"),
            (17, -4037, "EXDEV: cross-device link not permitted"),
            (1105, -4094, "UNKNOWN: unknown error"),
        ] {
            let error = DiskError::new(&io::Error::from_raw_os_error(system), "open", "a");
            assert_eq!(error.to_string(), format!("{words}, open 'a'"));
            assert_eq!(error.errno, errno, "{words}");
        }
    }

    /// The words are the same on every system, and the number is the system's own below zero.
    #[cfg(unix)]
    #[test]
    fn words_each_error_as_node_does() {
        for (system, words) in [
            (libc::E2BIG, "E2BIG: argument list too long"),
            (libc::EACCES, "EACCES: permission denied"),
            (libc::EAGAIN, "EAGAIN: resource temporarily unavailable"),
            (libc::EBADF, "EBADF: bad file descriptor"),
            (libc::EBUSY, "EBUSY: resource busy or locked"),
            (
                libc::ECONNABORTED,
                "ECONNABORTED: software caused connection abort",
            ),
            (libc::ECONNREFUSED, "ECONNREFUSED: connection refused"),
            (libc::ECONNRESET, "ECONNRESET: connection reset by peer"),
            (libc::EEXIST, "EEXIST: file already exists"),
            (libc::EHOSTUNREACH, "EHOSTUNREACH: host is unreachable"),
            (libc::EINVAL, "EINVAL: invalid argument"),
            (libc::EIO, "EIO: i/o error"),
            (libc::EISDIR, "EISDIR: illegal operation on a directory"),
            (libc::ELOOP, "ELOOP: too many symbolic links encountered"),
            (libc::EMFILE, "EMFILE: too many open files"),
            (libc::EMLINK, "EMLINK: too many links"),
            (libc::ENAMETOOLONG, "ENAMETOOLONG: name too long"),
            (libc::ENETUNREACH, "ENETUNREACH: network is unreachable"),
            (libc::ENFILE, "ENFILE: file table overflow"),
            (libc::ENOENT, "ENOENT: no such file or directory"),
            (libc::ENOMEM, "ENOMEM: not enough memory"),
            (libc::ENOSPC, "ENOSPC: no space left on device"),
            (libc::ENOTCONN, "ENOTCONN: socket is not connected"),
            (libc::ENOTDIR, "ENOTDIR: not a directory"),
            (libc::ENOTEMPTY, "ENOTEMPTY: directory not empty"),
            (libc::ENOTSUP, "ENOTSUP: operation not supported on socket"),
            (libc::EPERM, "EPERM: operation not permitted"),
            (libc::EPIPE, "EPIPE: broken pipe"),
            (libc::EROFS, "EROFS: read-only file system"),
            (libc::ETIMEDOUT, "ETIMEDOUT: connection timed out"),
            (libc::ETXTBSY, "ETXTBSY: text file is busy"),
            (libc::EXDEV, "EXDEV: cross-device link not permitted"),
            (4095, "UNKNOWN: unknown error"),
        ] {
            let error = DiskError::new(&io::Error::from_raw_os_error(system), "open", "a");
            assert_eq!(error.to_string(), format!("{words}, open 'a'"));
            assert_eq!(error.errno, -system, "{words}");
        }
    }

    /// Rust makes some errors itself, and a disk in a test does too.
    #[test]
    fn an_error_without_a_number_has_a_code_too() {
        use io::ErrorKind;
        for (kind, code) in [
            (ErrorKind::NotFound, "ENOENT"),
            (ErrorKind::PermissionDenied, "EACCES"),
            (ErrorKind::AlreadyExists, "EEXIST"),
            (ErrorKind::NotADirectory, "ENOTDIR"),
            (ErrorKind::IsADirectory, "EISDIR"),
            (ErrorKind::DirectoryNotEmpty, "ENOTEMPTY"),
            (ErrorKind::ResourceBusy, "EBUSY"),
            (ErrorKind::CrossesDevices, "EXDEV"),
            (ErrorKind::WriteZero, "EIO"),
            (ErrorKind::UnexpectedEof, "EIO"),
            (ErrorKind::InvalidData, "EINVAL"),
            // `read_link` on Windows, for a folder with a mark that is no link, such as one a cloud drive sets. Node
            // gives the same code, and by it the folder counts as no link.
            (ErrorKind::Other, "EINVAL"),
        ] {
            assert_eq!(DiskError::new(&kind.into(), "read", "a").code(), code);
        }
    }

    /// A copy into a worktree keeps both times, whole milliseconds as a `Date` has them, also from before 1970.
    #[test]
    fn a_file_keeps_the_times_it_is_given() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.txt").to_str().unwrap().to_owned();
        disk().write_file(&file, b"a").unwrap();
        let day = 86_400_000_000_000_i128;
        for (read, changed) in [(3 * day, 2 * day), (-day, -2 * day), (0, 0)] {
            disk().utimes(&file, Some(read + 400_000), changed).unwrap();
            assert_eq!(disk().last_read(&file), Some(read));
            let seen = std::fs::metadata(&file).unwrap().modified().unwrap();
            assert_eq!(nanoseconds_at(seen), changed);
        }
        // Without the first, that time stays.
        disk().utimes(&file, Some(5 * day), 0).unwrap();
        disk().utimes(&file, None, day).unwrap();
        assert_eq!(disk().last_read(&file), Some(5 * day));
        let gone = format!("{file}.gone");
        assert_eq!(disk().last_read(&gone), None);
        assert_eq!(disk().utimes(&gone, None, 0).unwrap_err().syscall, "utime");
    }

    /// The removal of a worktree hangs on it, because Windows deletes no file with that mark.
    #[test]
    fn a_file_can_be_kept_from_being_written() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.txt").to_str().unwrap().to_owned();
        disk().write_file(&file, b"a").unwrap();
        assert!(!disk().may_not_be_written(&file).unwrap());
        disk().chmod(&file, 0o444).unwrap();
        assert!(disk().may_not_be_written(&file).unwrap());
        disk().chmod(&file, 0o666).unwrap();
        assert!(!disk().may_not_be_written(&file).unwrap());
        let gone = format!("{file}.gone");
        let error = disk().may_not_be_written(&gone).unwrap_err();
        assert_eq!((error.code(), error.syscall), ("ENOENT", "lstat"));
        let error = disk().chmod(&gone, 0o666).unwrap_err();
        assert_eq!((error.code(), error.syscall), ("ENOENT", "chmod"));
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

    /// The codes are Node's on both kinds of system.
    #[test]
    fn a_file_in_the_place_of_a_folder_is_not_a_missing_one() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| Platform::current().join(&[folder.path().to_str().unwrap(), name]);
        disk().write_file(&at("file"), b"a").unwrap();
        let read = |name: &str| disk().readdir(&at(name), Platform::current()).unwrap_err();
        assert_eq!(read("file").code(), "ENOTDIR");
        assert_eq!(read("none").code(), "ENOENT");
        assert_eq!(disk().mkdir_all(&at("file")).unwrap_err().code(), "EEXIST");
        assert_eq!(
            disk().mkdir_all(&at("file/a/b")).unwrap_err().code(),
            "ENOTDIR"
        );
        assert_eq!(disk().mkdir(&at("none/a")).unwrap_err().code(), "ENOENT");
        assert_eq!(disk().mkdir(&at("file")).unwrap_err().code(), "EEXIST");
    }

    /// The disk words its errors, and the code and the number stay those Node gives the system's.
    #[test]
    fn an_error_with_other_words_has_the_code_of_the_system() {
        let refused = io::Error::from_raw_os_error(5);
        let refused = kangentic_shared_domain::file_call::with_text(refused, "w".to_owned());
        let error = DiskError::new(&refused, "copyfile", "a");
        let expected = if cfg!(windows) {
            ("EPERM", -4048)
        } else {
            ("EIO", -5)
        };
        assert_eq!((error.code(), error.errno), expected);
    }

    /// Git Bash and WSL make such names, and `foo.` is not `foo`.
    #[cfg(windows)]
    #[test]
    fn takes_a_name_as_it_is() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_str().unwrap().to_owned();
        let at = |name: &str| format!(r"{root}\{name}");
        for name in ["foo", "foo.", "foo ", "nul"] {
            std::fs::write(format!(r"\\?\{}", at(name)), name).unwrap();
        }
        assert_eq!(exact(&at("foo")), at("foo"));
        for name in ["foo.", "foo ", "nul"] {
            assert_eq!(disk().read_utf8(&at(name)).unwrap(), name);
            disk().unlink_path(&at(name)).unwrap();
            assert_eq!(disk().lstat(&at(name)).unwrap_err().path, at(name));
        }
        assert_eq!(disk().readdir(&root, Platform::Windows).unwrap(), ["foo"]);
        assert_eq!(exact(r"\\server\share\a."), r"\\?\UNC\server\share\a.");
        // Node changes neither a path that starts nowhere nor one that is for Windows already.
        for path in ["a.", r"\\?\C:\a.", r"\\.\C:\a."] {
            assert_eq!(exact(path), path);
        }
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
        let error = disk().read_utf8(&at("real")).unwrap_err();
        assert_eq!((error.code(), error.syscall), ("EISDIR", "read"));
        // Node knows no path there, because the file is open by then.
        assert_eq!(
            error.to_string(),
            "EISDIR: illegal operation on a directory, read"
        );
    }
}
