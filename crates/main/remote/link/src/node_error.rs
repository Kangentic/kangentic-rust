//! An operating system error with the code and the words Node gives it.
//!
//! The other side of the link tells these errors apart by code (`ENOENT`, `ENOTDIR`), and people read the
//! words, so both stay as the original sends them.

use std::io;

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
    ("EROFS", "read-only file system"),
    ("ESHUTDOWN", "cannot send after transport endpoint shutdown"),
    ("ESOCKTNOSUPPORT", "socket type not supported"),
    ("ESPIPE", "invalid seek"),
    ("ESRCH", "no such process"),
    ("ETIMEDOUT", "connection timed out"),
    ("ETXTBSY", "text file is busy"),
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
        error.errno = source
            .raw_os_error()
            .map(|number| Number::new(-f64::from(number)));
    }
    error
}

/// `error.code`
#[must_use]
pub fn code_of(error: &io::Error) -> String {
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
        Errno::ROFS => "EROFS",
        Errno::SHUTDOWN => "ESHUTDOWN",
        Errno::SOCKTNOSUPPORT => "ESOCKTNOSUPPORT",
        Errno::SPIPE => "ESPIPE",
        Errno::SRCH => "ESRCH",
        Errno::TIMEDOUT => "ETIMEDOUT",
        Errno::TXTBSY => "ETXTBSY",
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
