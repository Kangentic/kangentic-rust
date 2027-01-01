//! `uv_translate_sys_error` of libuv: the code Node gives an error of Windows.

/// `error.code` for this number of `GetLastError`. `None` is Node's `UNKNOWN`.
#[must_use]
pub const fn code_of_windows_error(number: i32) -> Option<&'static str> {
    Some(match number {
        2 | 3 | 15 | 123 | 126 | 161 | 203 | 267 | 4392 => "ENOENT",
        5 | 1314 => "EPERM",
        32 | 33 | 231 => "EBUSY",
        80 | 183 => "EEXIST",
        145 => "ENOTEMPTY",
        740 | 1920 => "EACCES",
        13 | 87 | 122 | 1464 => "EINVAL",
        111 | 206 => "ENAMETOOLONG",
        39 | 82 | 112 | 277 | 1100 => "ENOSPC",
        1 => "EISDIR",
        4 => "EMFILE",
        6 | 1004 => "EBADF",
        8 | 14 => "ENOMEM",
        17 => "EXDEV",
        19 => "EROFS",
        50 => "ENOTSUP",
        121 => "ETIMEDOUT",
        208 => "E2BIG",
        1921 => "ELOOP",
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
        // What a disk of the network says.
        64 => "ECONNRESET",
        109 => "EOF",
        193 => "EFTYPE",
        230 | 233 => "EPIPE",
        232 => "EAGAIN",
        995 => "ECANCELED",
        998 => "EFAULT",
        1113 => "ECHARSET",
        1225 => "ECONNREFUSED",
        1227 => "EADDRINUSE",
        1231 => "ENETUNREACH",
        1232 => "EHOSTUNREACH",
        1236 => "ECONNABORTED",
        2250 => "ENOTCONN",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `src/win/error.c` of libuv 1.51.0, which Node 24 has, with the numbers of `winerror.h`. The errors of sockets are
    /// left out, because no disk gives one.
    const LIBUV: &[(&str, &[i32])] = &[
        ("E2BIG", &[208]),
        ("EACCES", &[740, 1920]),
        ("EADDRINUSE", &[1227]),
        ("EAGAIN", &[232]),
        ("EBADF", &[6, 1004]),
        ("EBUSY", &[32, 33, 231]),
        ("ECANCELED", &[995]),
        ("ECHARSET", &[1113]),
        ("ECONNABORTED", &[1236]),
        ("ECONNREFUSED", &[1225]),
        ("ECONNRESET", &[64]),
        ("EEXIST", &[80, 183]),
        ("EFAULT", &[998]),
        ("EFTYPE", &[193]),
        ("EHOSTUNREACH", &[1232]),
        ("EINVAL", &[13, 87, 122, 1464]),
        (
            "EIO",
            &[
                23, 31, 110, 156, 205, 1101, 1102, 1103, 1104, 1106, 1111, 1117, 1129, 1165, 1166,
                1393,
            ],
        ),
        ("EISDIR", &[1]),
        ("ELOOP", &[1921]),
        ("EMFILE", &[4]),
        ("ENAMETOOLONG", &[111, 206]),
        ("ENETUNREACH", &[1231]),
        ("ENOENT", &[2, 3, 15, 123, 126, 161, 203, 267, 4392]),
        ("ENOMEM", &[8, 14]),
        ("ENOSPC", &[39, 82, 112, 277, 1100]),
        ("ENOTCONN", &[2250]),
        ("ENOTEMPTY", &[145]),
        ("ENOTSUP", &[50]),
        ("EOF", &[109]),
        ("EPERM", &[5, 1314]),
        ("EPIPE", &[230, 233]),
        ("EROFS", &[19]),
        ("ETIMEDOUT", &[121]),
        ("EXDEV", &[17]),
    ];

    #[test]
    fn says_what_libuv_says_of_every_number() {
        for number in -1..=16_000 {
            let expected = LIBUV.iter().find(|(_, numbers)| numbers.contains(&number));
            assert_eq!(
                code_of_windows_error(number),
                expected.map(|(code, _)| *code),
                "{number}"
            );
        }
    }
}
