//! A request the host never answered: the drop of a link, which is expected, and never a defect.

use crate::error::{RemoteError, YesNo};

pub const HOST_REQUEST_UNANSWERED_ERROR_NAME: &str = "HostRequestUnansweredError";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnansweredReason {
    /// The app ended the link.
    LinkStopped,
    /// There is no connection, so the request was not sent.
    LinkDown,
    /// It was sent, and no answer came in time.
    NoAnswer,
    /// The host answered, and a drop lost the answer.
    ReplyLost,
}

impl UnansweredReason {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::LinkStopped => "HOST_LINK_STOPPED",
            Self::LinkDown => "HOST_LINK_DOWN",
            Self::NoAnswer => "HOST_NO_ANSWER",
            Self::ReplyLost => "HOST_REPLY_LOST",
        }
    }
}

/// `new HostRequestUnansweredError(message, reason)`
#[must_use]
pub fn host_request_unanswered_error(
    message: impl Into<String>,
    reason: UnansweredReason,
) -> RemoteError {
    RemoteError::named(HOST_REQUEST_UNANSWERED_ERROR_NAME, message).with_code(reason.code())
}

#[must_use]
pub fn is_host_link_stopped_error(error: &RemoteError) -> bool {
    has_reason(error, UnansweredReason::LinkStopped)
}

#[must_use]
pub fn is_host_link_down_error(error: &RemoteError) -> bool {
    has_reason(error, UnansweredReason::LinkDown)
}

/// Whether the error, or the one it was made from, says that no answer came.
#[must_use]
pub fn is_host_no_answer_error(error: &RemoteError) -> bool {
    error_or_cause_has(error, UnansweredReason::NoAnswer)
}

/// Whether the error, or the one it was made from, says that the answer was lost.
#[must_use]
pub fn is_host_reply_lost_error(error: &RemoteError) -> bool {
    error_or_cause_has(error, UnansweredReason::ReplyLost)
}

fn error_or_cause_has(error: &RemoteError, reason: UnansweredReason) -> bool {
    has_reason(error, reason)
        || error
            .cause
            .as_deref()
            .is_some_and(|cause| has_reason(cause, reason))
}

fn has_reason(error: &RemoteError, reason: UnansweredReason) -> bool {
    error.name == HOST_REQUEST_UNANSWERED_ERROR_NAME && error.has_code(reason.code())
}

/// How the link was when the wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostRequestLinkState {
    Connected,
    /// Up now, and it was down while the request waited.
    Dropped,
    Down,
    Unknown,
}

impl HostRequestLinkState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Dropped => "dropped",
            Self::Down => "down",
            Self::Unknown => "unknown",
        }
    }
}

/// What an error report says of a request's wait.
#[derive(Debug, Clone, PartialEq)]
pub struct HostRequestWait {
    pub method: String,
    pub waited_ms: f64,
    pub link_state: Option<HostRequestLinkState>,
    pub host_gap: Option<YesNo>,
    pub host_took_request: Option<YesNo>,
}

/// Note the wait on an unanswered request's error. What the link itself noted on the error wins. Any other
/// error stays as it is.
pub fn note_host_request_wait(error: &mut RemoteError, mut wait: HostRequestWait) {
    if error.name != HOST_REQUEST_UNANSWERED_ERROR_NAME {
        return;
    }
    wait.host_gap = error.host_gap.or(wait.host_gap);
    wait.host_took_request = error.host_took_request.or(wait.host_took_request);
    error.wait = Some(Box::new(wait));
}

/// The wait noted on the error, or on the one it was made from.
#[must_use]
pub fn host_request_wait_of(error: &RemoteError) -> Option<&HostRequestWait> {
    let of_cause = || error.cause.as_deref()?.wait.as_deref();
    error.wait.as_deref().or_else(of_cause)
}
