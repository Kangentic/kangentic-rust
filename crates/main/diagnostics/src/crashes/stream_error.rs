//! The write errors of a closed or full console, which are no defect.

use std::io;

/// Whether an error of a write to the console or a pipe only says that nobody reads it: `EAGAIN` or `EPIPE`.
/// The caller knows that it was a write, which the original reads from `syscall`.
#[must_use]
pub fn is_benign_stream_write_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::BrokenPipe
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_reader_that_is_gone_or_slow_is_benign() {
        assert!(is_benign_stream_write_error(
            &io::ErrorKind::WouldBlock.into()
        ));
        assert!(is_benign_stream_write_error(
            &io::ErrorKind::BrokenPipe.into()
        ));
        assert!(!is_benign_stream_write_error(
            &io::ErrorKind::StorageFull.into()
        ));
        assert!(!is_benign_stream_write_error(
            &io::ErrorKind::PermissionDenied.into()
        ));
        assert!(!is_benign_stream_write_error(&io::Error::other("plain")));
    }
}
