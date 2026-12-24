//! This computer's end of the link.

use std::time::Duration;

pub mod host_request_unanswered;
pub mod host_unreachable;
pub mod repeat_safe_request;

/// How long the link waits for the answer to a request.
pub const LINK_REQUEST_TIMEOUT: Duration = Duration::from_millis(30_000);
