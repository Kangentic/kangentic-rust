//! An operating system error with the code and the words Node gives it.
//!
//! The other side of the link tells these errors apart by code (`ENOENT`, `ENOTDIR`), and people read the
//! words, so both stay as the original sends them.

use std::io;

use kangentic_shared_domain::file_call::system_error;
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_types::Number;

use crate::error::RemoteError;

/// Node's code and words for a system error.
const TEXTS: &[(&str, &str)] = &[
    ("E2BIG", "argument list too long"),
    ("EACCES", "permission denied"),
    ("EADDRINUSE", "address already in use"),
    ("EADDRNOTAVAIL", "address not available"),
    ("EAFNOSUPPORT", "address family not supported"),
    ("EAGAIN", "resource temporarily unavailable"),
    ("EALREADY", "connection already in progress"),
    ("EBADF", "bad file descriptor"),
    ("EBUSY", "resource busy or locked"),
    ("ECANCELED", "operation canceled"),
    ("ECONNABORTED", "software caused connection abort"),
    ("ECONNREFUSED", "connection refused"),
    ("ECONNRESET", "connection reset by peer"),
    ("EDESTADDRREQ", "destination address required"),
    ("EEXIST", "file already exists"),
    ("EFAULT", "bad address in system call argument"),
    ("EFBIG", "file too large"),
    ("EHOSTDOWN", "host is down"),
    ("EHOSTUNREACH", "host is unreachable"),
    ("EILSEQ", "illegal byte sequence"),
    ("EINTR", "interrupted system call"),
    ("EINVAL", "invalid argument"),
    ("EIO", "i/o error"),
    ("EISCONN", "socket is already connected"),
    ("EISDIR", "illegal operation on a directory"),
    ("ELOOP", "too many symbolic links encountered"),
    ("EMFILE", "too many open files"),
    ("EMLINK", "too many links"),
    ("EMSGSIZE", "message too long"),
    ("ENAMETOOLONG", "name too long"),
    ("ENETDOWN", "network is down"),
    ("ENETUNREACH", "network is unreachable"),
    ("ENFILE", "file table overflow"),
    ("ENOBUFS", "no buffer space available"),
    ("ENODATA", "no data available"),
    ("ENODEV", "no such device"),
    ("ENOENT", "no such file or directory"),
    ("ENOEXEC", "exec format error"),
    ("ENOMEM", "not enough memory"),
    ("ENONET", "machine is not on the network"),
    ("ENOPROTOOPT", "protocol not available"),
    ("ENOSPC", "no space left on device"),
    ("ENOSYS", "function not implemented"),
    ("ENOTCONN", "socket is not connected"),
    ("ENOTDIR", "not a directory"),
    ("ENOTEMPTY", "directory not empty"),
    ("ENOTSOCK", "socket operation on non-socket"),
    ("ENOTSUP", "operation not supported on socket"),
    ("ENOTTY", "inappropriate ioctl for device"),
    ("ENXIO", "no such device or address"),
    ("EOVERFLOW", "value too large for defined data type"),
    ("EPERM", "operation not permitted"),
    ("EPIPE", "broken pipe"),
    ("EPROTO", "protocol error"),
    ("EPROTONOSUPPORT", "protocol not supported"),
    ("EPROTOTYPE", "protocol wrong type for socket"),
    ("ERANGE", "result too large"),
    ("EREMOTEIO", "remote I/O error"),
    ("EROFS", "read-only file system"),
    ("ESHUTDOWN", "cannot send after transport endpoint shutdown"),
    ("ESOCKTNOSUPPORT", "socket type not supported"),
    ("ESPIPE", "invalid seek"),
    ("ESRCH", "no such process"),
    ("ETIMEDOUT", "connection timed out"),
    ("ETXTBSY", "text file is busy"),
    ("EUNATCH", "protocol driver not attached"),
    ("EXDEV", "cross-device link not permitted"),
];

/// Node's words for a code it knows.
#[must_use]
pub fn text_of(code: &str) -> Option<&'static str> {
    TEXTS
        .iter()
        .find(|(known, _)| *known == code)
        .map(|(_, text)| *text)
}

/// `ENOENT: no such file or directory, open '/x'`
#[must_use]
pub fn file_error(error: &io::Error, call: &str, path: Option<&str>) -> RemoteError {
    let place = path.map_or_else(String::new, |path| format!(" '{path}'"));
    call_error(error, &format!("{call}{place}"))
}

/// The same for a call with two paths: `link '/a' -> '/b'`.
#[must_use]
pub fn two_file_error(error: &io::Error, call: &str, from: &str, to: &str) -> RemoteError {
    call_error(error, &format!("{call} '{from}' -> '{to}'"))
}

fn call_error(error: &io::Error, what: &str) -> RemoteError {
    let code = code_of(error);
    let text = text_of(&code).unwrap_or(&code);
    with_number(
        RemoteError::new(format!("{code}: {text}, {what}")).with_code(code.as_str()),
        error,
    )
}

/// `spawn ssh ENOENT`. Node names the program only for the errors a missing or refused one gives.
#[must_use]
pub fn start_error(error: &io::Error, program: &str) -> RemoteError {
    let code = code_of(error);
    let names_program = matches!(
        code.as_str(),
        "EACCES" | "EAGAIN" | "EMFILE" | "ENFILE" | "ENOENT"
    );
    let message = if names_program {
        format!("spawn {program} {code}")
    } else {
        format!("spawn {code}")
    };
    with_number(RemoteError::new(message).with_code(code.as_str()), error)
}

/// `read ECONNRESET`, as a socket or a pipe fails.
#[must_use]
pub fn stream_error(error: &io::Error, call: &str) -> RemoteError {
    let code = code_of(error);
    with_number(
        RemoteError::new(format!("{call} {code}")).with_code(code.as_str()),
        error,
    )
}

/// `connect ENOENT s`, as a connection to a named socket fails.
#[must_use]
pub fn connect_error(error: &io::Error, name: &str) -> RemoteError {
    let code = code_of(error);
    with_number(
        RemoteError::new(format!("connect {code} {name}")).with_code(code.as_str()),
        error,
    )
}

/// `listen EADDRINUSE: address already in use s`
#[must_use]
pub fn listen_error(error: &io::Error, name: &str) -> RemoteError {
    let code = code_of(error);
    let text = text_of(&code).unwrap_or(&code);
    with_number(
        RemoteError::new(format!("listen {code}: {text} {name}")).with_code(code.as_str()),
        error,
    )
}

/// Node writes a system's error number negative. On Windows its numbers are libuv's own, so none is given.
fn with_number(mut error: RemoteError, source: &io::Error) -> RemoteError {
    if cfg!(unix) {
        error.errno = system_error(source)
            .raw_os_error()
            .map(|number| Number::new(-f64::from(number)));
    }
    error
}

/// `error.code`
#[must_use]
pub fn code_of(error: &io::Error) -> String {
    let error = system_error(error);
    if let Some(code) = exact_code(error).or_else(|| code_of_kind(error)) {
        return code.to_owned();
    }
    match error.raw_os_error() {
        Some(number) => format!("Unknown system error -{number}"),
        None => "UNKNOWN".to_owned(),
    }
}

#[cfg(unix)]
fn exact_code(error: &io::Error) -> Option<&'static str> {
    use rustix::io::Errno;
    let code = match Errno::from_raw_os_error(error.raw_os_error()?) {
        Errno::TOOBIG => "E2BIG",
        Errno::ACCESS => "EACCES",
        Errno::ADDRINUSE => "EADDRINUSE",
        Errno::ADDRNOTAVAIL => "EADDRNOTAVAIL",
        Errno::AFNOSUPPORT => "EAFNOSUPPORT",
        Errno::AGAIN => "EAGAIN",
        Errno::ALREADY => "EALREADY",
        Errno::BADF => "EBADF",
        Errno::BUSY => "EBUSY",
        Errno::CANCELED => "ECANCELED",
        Errno::CONNABORTED => "ECONNABORTED",
        Errno::CONNREFUSED => "ECONNREFUSED",
        Errno::CONNRESET => "ECONNRESET",
        Errno::DESTADDRREQ => "EDESTADDRREQ",
        Errno::EXIST => "EEXIST",
        Errno::FAULT => "EFAULT",
        Errno::FBIG => "EFBIG",
        Errno::HOSTDOWN => "EHOSTDOWN",
        Errno::HOSTUNREACH => "EHOSTUNREACH",
        Errno::ILSEQ => "EILSEQ",
        Errno::INTR => "EINTR",
        Errno::INVAL => "EINVAL",
        Errno::IO => "EIO",
        Errno::ISCONN => "EISCONN",
        Errno::ISDIR => "EISDIR",
        Errno::LOOP => "ELOOP",
        Errno::MFILE => "EMFILE",
        Errno::MLINK => "EMLINK",
        Errno::MSGSIZE => "EMSGSIZE",
        Errno::NAMETOOLONG => "ENAMETOOLONG",
        Errno::NETDOWN => "ENETDOWN",
        Errno::NETUNREACH => "ENETUNREACH",
        Errno::NFILE => "ENFILE",
        Errno::NOBUFS => "ENOBUFS",
        Errno::NODATA => "ENODATA",
        Errno::NODEV => "ENODEV",
        Errno::NOENT => "ENOENT",
        Errno::NOEXEC => "ENOEXEC",
        Errno::NOMEM => "ENOMEM",
        #[cfg(target_os = "linux")]
        Errno::NONET => "ENONET",
        Errno::NOPROTOOPT => "ENOPROTOOPT",
        Errno::NOSPC => "ENOSPC",
        Errno::NOSYS => "ENOSYS",
        Errno::NOTCONN => "ENOTCONN",
        Errno::NOTDIR => "ENOTDIR",
        Errno::NOTEMPTY => "ENOTEMPTY",
        Errno::NOTSOCK => "ENOTSOCK",
        Errno::NOTSUP => "ENOTSUP",
        Errno::NOTTY => "ENOTTY",
        Errno::NXIO => "ENXIO",
        Errno::OVERFLOW => "EOVERFLOW",
        Errno::PERM => "EPERM",
        Errno::PIPE => "EPIPE",
        Errno::PROTO => "EPROTO",
        Errno::PROTONOSUPPORT => "EPROTONOSUPPORT",
        Errno::PROTOTYPE => "EPROTOTYPE",
        Errno::RANGE => "ERANGE",
        #[cfg(target_os = "linux")]
        Errno::REMOTEIO => "EREMOTEIO",
        Errno::ROFS => "EROFS",
        Errno::SHUTDOWN => "ESHUTDOWN",
        Errno::SOCKTNOSUPPORT => "ESOCKTNOSUPPORT",
        Errno::SPIPE => "ESPIPE",
        Errno::SRCH => "ESRCH",
        Errno::TIMEDOUT => "ETIMEDOUT",
        Errno::TXTBSY => "ETXTBSY",
        #[cfg(target_os = "linux")]
        Errno::UNATCH => "EUNATCH",
        Errno::XDEV => "EXDEV",
        _ => return None,
    };
    Some(code)
}

#[cfg(not(unix))]
const fn exact_code(_error: &io::Error) -> Option<&'static str> {
    None
}

fn code_of_kind(error: &io::Error) -> Option<&'static str> {
    use io::ErrorKind;
    Some(match error.kind() {
        ErrorKind::NotFound if is_not_found(error) => "ENOENT",
        ErrorKind::PermissionDenied => "EACCES",
        ErrorKind::ConnectionRefused => "ECONNREFUSED",
        ErrorKind::ConnectionReset => "ECONNRESET",
        ErrorKind::ConnectionAborted => "ECONNABORTED",
        ErrorKind::HostUnreachable => "EHOSTUNREACH",
        ErrorKind::NetworkUnreachable => "ENETUNREACH",
        ErrorKind::NotConnected => "ENOTCONN",
        ErrorKind::AddrInUse => "EADDRINUSE",
        ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL",
        ErrorKind::BrokenPipe => "EPIPE",
        ErrorKind::AlreadyExists => "EEXIST",
        ErrorKind::WouldBlock => "EAGAIN",
        ErrorKind::NotADirectory => "ENOTDIR",
        ErrorKind::IsADirectory => "EISDIR",
        ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        ErrorKind::ReadOnlyFilesystem => "EROFS",
        ErrorKind::InvalidInput => "EINVAL",
        ErrorKind::TimedOut => "ETIMEDOUT",
        ErrorKind::StorageFull => "ENOSPC",
        ErrorKind::FileTooLarge => "EFBIG",
        ErrorKind::ResourceBusy => "EBUSY",
        ErrorKind::ExecutableFileBusy => "ETXTBSY",
        ErrorKind::CrossesDevices => "EXDEV",
        ErrorKind::TooManyLinks => "EMLINK",
        ErrorKind::ArgumentListTooLong => "E2BIG",
        ErrorKind::Interrupted => "EINTR",
        ErrorKind::OutOfMemory => "ENOMEM",
        ErrorKind::Unsupported => "ENOTSUP",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every number of a Linux host with the code Node gives it. The helper runs on Linux only.
    #[cfg(target_os = "linux")]
    #[test]
    fn names_each_error_of_the_host_by_the_code_and_words_node_has() {
        const HOST: &[(i32, &str, &str)] = &[
            (7, "E2BIG", "argument list too long"),
            (13, "EACCES", "permission denied"),
            (98, "EADDRINUSE", "address already in use"),
            (99, "EADDRNOTAVAIL", "address not available"),
            (97, "EAFNOSUPPORT", "address family not supported"),
            (11, "EAGAIN", "resource temporarily unavailable"),
            (114, "EALREADY", "connection already in progress"),
            (9, "EBADF", "bad file descriptor"),
            (16, "EBUSY", "resource busy or locked"),
            (125, "ECANCELED", "operation canceled"),
            (103, "ECONNABORTED", "software caused connection abort"),
            (111, "ECONNREFUSED", "connection refused"),
            (104, "ECONNRESET", "connection reset by peer"),
            (89, "EDESTADDRREQ", "destination address required"),
            (17, "EEXIST", "file already exists"),
            (14, "EFAULT", "bad address in system call argument"),
            (27, "EFBIG", "file too large"),
            (112, "EHOSTDOWN", "host is down"),
            (113, "EHOSTUNREACH", "host is unreachable"),
            (84, "EILSEQ", "illegal byte sequence"),
            (4, "EINTR", "interrupted system call"),
            (22, "EINVAL", "invalid argument"),
            (5, "EIO", "i/o error"),
            (106, "EISCONN", "socket is already connected"),
            (21, "EISDIR", "illegal operation on a directory"),
            (40, "ELOOP", "too many symbolic links encountered"),
            (24, "EMFILE", "too many open files"),
            (31, "EMLINK", "too many links"),
            (90, "EMSGSIZE", "message too long"),
            (36, "ENAMETOOLONG", "name too long"),
            (100, "ENETDOWN", "network is down"),
            (101, "ENETUNREACH", "network is unreachable"),
            (23, "ENFILE", "file table overflow"),
            (105, "ENOBUFS", "no buffer space available"),
            (61, "ENODATA", "no data available"),
            (19, "ENODEV", "no such device"),
            (2, "ENOENT", "no such file or directory"),
            (8, "ENOEXEC", "exec format error"),
            (12, "ENOMEM", "not enough memory"),
            (64, "ENONET", "machine is not on the network"),
            (92, "ENOPROTOOPT", "protocol not available"),
            (28, "ENOSPC", "no space left on device"),
            (38, "ENOSYS", "function not implemented"),
            (107, "ENOTCONN", "socket is not connected"),
            (20, "ENOTDIR", "not a directory"),
            (39, "ENOTEMPTY", "directory not empty"),
            (88, "ENOTSOCK", "socket operation on non-socket"),
            (95, "ENOTSUP", "operation not supported on socket"),
            (25, "ENOTTY", "inappropriate ioctl for device"),
            (6, "ENXIO", "no such device or address"),
            (75, "EOVERFLOW", "value too large for defined data type"),
            (1, "EPERM", "operation not permitted"),
            (32, "EPIPE", "broken pipe"),
            (71, "EPROTO", "protocol error"),
            (93, "EPROTONOSUPPORT", "protocol not supported"),
            (91, "EPROTOTYPE", "protocol wrong type for socket"),
            (34, "ERANGE", "result too large"),
            (121, "EREMOTEIO", "remote I/O error"),
            (30, "EROFS", "read-only file system"),
            (
                108,
                "ESHUTDOWN",
                "cannot send after transport endpoint shutdown",
            ),
            (94, "ESOCKTNOSUPPORT", "socket type not supported"),
            (29, "ESPIPE", "invalid seek"),
            (3, "ESRCH", "no such process"),
            (110, "ETIMEDOUT", "connection timed out"),
            (26, "ETXTBSY", "text file is busy"),
            (49, "EUNATCH", "protocol driver not attached"),
            (18, "EXDEV", "cross-device link not permitted"),
        ];
        for &(number, code, words) in HOST {
            let error = file_error(&io::Error::from_raw_os_error(number), "open", Some("/a"));
            assert_eq!(error.message, format!("{code}: {words}, open '/a'"));
            assert_eq!(error.code.as_deref(), Some(code));
            assert_eq!(error.errno, Some(Number::new(-f64::from(number))));
        }
        // A number Node has no name for.
        assert_eq!(
            code_of(&io::Error::from_raw_os_error(116)),
            "Unknown system error -116"
        );
    }

    /// An error that the program made itself has a kind and no number of the system.
    #[test]
    fn names_an_error_without_a_number_by_its_kind() {
        use io::ErrorKind;
        for (kind, code) in [
            (ErrorKind::NotFound, "ENOENT"),
            (ErrorKind::PermissionDenied, "EACCES"),
            (ErrorKind::ConnectionRefused, "ECONNREFUSED"),
            (ErrorKind::ConnectionReset, "ECONNRESET"),
            (ErrorKind::ConnectionAborted, "ECONNABORTED"),
            (ErrorKind::HostUnreachable, "EHOSTUNREACH"),
            (ErrorKind::NetworkUnreachable, "ENETUNREACH"),
            (ErrorKind::NotConnected, "ENOTCONN"),
            (ErrorKind::AddrInUse, "EADDRINUSE"),
            (ErrorKind::AddrNotAvailable, "EADDRNOTAVAIL"),
            (ErrorKind::BrokenPipe, "EPIPE"),
            (ErrorKind::AlreadyExists, "EEXIST"),
            (ErrorKind::WouldBlock, "EAGAIN"),
            (ErrorKind::NotADirectory, "ENOTDIR"),
            (ErrorKind::IsADirectory, "EISDIR"),
            (ErrorKind::DirectoryNotEmpty, "ENOTEMPTY"),
            (ErrorKind::ReadOnlyFilesystem, "EROFS"),
            (ErrorKind::InvalidInput, "EINVAL"),
            (ErrorKind::TimedOut, "ETIMEDOUT"),
            (ErrorKind::StorageFull, "ENOSPC"),
            (ErrorKind::FileTooLarge, "EFBIG"),
            (ErrorKind::ResourceBusy, "EBUSY"),
            (ErrorKind::ExecutableFileBusy, "ETXTBSY"),
            (ErrorKind::CrossesDevices, "EXDEV"),
            (ErrorKind::TooManyLinks, "EMLINK"),
            (ErrorKind::ArgumentListTooLong, "E2BIG"),
            (ErrorKind::Interrupted, "EINTR"),
            (ErrorKind::OutOfMemory, "ENOMEM"),
            (ErrorKind::Unsupported, "ENOTSUP"),
            (ErrorKind::Other, "UNKNOWN"),
        ] {
            assert_eq!(code_of(&io::Error::from(kind)), code, "{kind:?}");
        }
    }

    #[test]
    fn names_an_error_as_node_does() {
        let missing = io::Error::from(io::ErrorKind::NotFound);
        let error = file_error(&missing, "open", Some("/home/dev/a.json"));
        assert_eq!(
            error.message,
            "ENOENT: no such file or directory, open '/home/dev/a.json'"
        );
        assert_eq!(error.code.as_deref(), Some("ENOENT"));
        assert_eq!(
            start_error(&missing, "/usr/bin/ssh").message,
            "spawn /usr/bin/ssh ENOENT"
        );
        assert_eq!(
            start_error(&io::Error::from(io::ErrorKind::InvalidInput), "ssh").message,
            "spawn EINVAL"
        );
        let reset = io::Error::from(io::ErrorKind::ConnectionReset);
        assert_eq!(stream_error(&reset, "read").message, "read ECONNRESET");
        assert_eq!(connect_error(&missing, "s").message, "connect ENOENT s");
        let taken = io::Error::from(io::ErrorKind::AddrInUse);
        assert_eq!(
            listen_error(&taken, "s").message,
            "listen EADDRINUSE: address already in use s"
        );
        assert_eq!(
            two_file_error(&reset, "link", "/a", "/b").message,
            "ECONNRESET: connection reset by peer, link '/a' -> '/b'"
        );
    }
}
