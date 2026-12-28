//! A host's answer to a request was too large to carry back, even in parts.

use crate::error::RemoteError;

pub const HOST_REPLY_TOO_LARGE_ERROR_NAME: &str = "HostReplyTooLargeError";
pub const HOST_REPLY_TOO_LARGE_CODE: &str = "HOST_REPLY_TOO_LARGE";

/// `new HostReplyTooLargeError(method, byteCount)`. `method` is the request's name, a fixed word from the
/// protocol, never anything a user wrote.
#[must_use]
pub fn host_reply_too_large_error(method: &str, byte_count: u64) -> RemoteError {
    RemoteError::named(
        HOST_REPLY_TOO_LARGE_ERROR_NAME,
        format!("The host's answer to {method} is too large to send back ({byte_count} bytes)."),
    )
    .with_code(HOST_REPLY_TOO_LARGE_CODE)
}
