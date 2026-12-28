//! Why the terminal host did not start a terminal.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::protocol::messages::SPAWN_REFUSED_LIVE_CODE;

/// An error of the terminal host or of an SSH host, with what the code that waited for it knows of it.
///
/// The original looks each of these up by the error object. Here they travel with the error.
#[derive(Clone)]
pub struct StartError {
    pub error: RemoteError,
    /// `hostRequestCauseOf(error)`: set when the terminal host itself did not answer, also when only the error
    /// this one was made from says so.
    pub host_request: Option<HostRequestCause>,
    /// `liveRefusalOf(error)`
    pub live_refusal: Option<LiveRefusal>,
}

impl From<RemoteError> for StartError {
    fn from(error: RemoteError) -> Self {
        Self {
            error,
            host_request: None,
            live_refusal: None,
        }
    }
}

impl StartError {
    /// `isLiveSpawnRefusal(error)`: the host has a live terminal of this task.
    #[must_use]
    pub fn is_live_refusal(&self) -> bool {
        self.error.has_code(SPAWN_REFUSED_LIVE_CODE)
    }
}

impl fmt::Debug for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.error, formatter)
    }
}

/// `HostRequestCause`
#[derive(Clone)]
pub enum HostRequestCause {
    /// No answer came in time, with what was noted of the wait.
    Timeout(Option<Rc<dyn TimeoutFacts>>),
    /// The terminal host exited first.
    Exited,
}

impl HostRequestCause {
    pub(super) const fn as_str(&self) -> &'static str {
        match self {
            Self::Timeout(_) => "host_timeout",
            Self::Exited => "host_exited",
        }
    }
}

/// What the terminal host's client notes of a request that ran out of time.
pub trait TimeoutFacts {
    /// `ptyHostRequestTags(error)`: what is known at the timeout.
    fn request_tags(&self) -> Tags;

    /// `settledPtyHostTimeoutTags(error)`: what a late answer adds. `None` when nothing more will be known.
    fn settled_tags(&self) -> Option<LocalBoxFuture<'static, Tags>>;
}

/// `LiveRefusalSettlement`: what came of a refusal beside a live terminal of the same task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRefusal {
    pub outcome: LiveRefusalOutcome,
    pub ran_for_ms: i64,
    /// The task's terminals the host still had when it was last asked. `None` when it never answered.
    pub live_session_ids: Option<Vec<String>>,
}

/// `LiveRefusalOutcome`
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveRefusalOutcome {
    Cleared,
    ClearedByWait,
    EndedUnowned,
    PendingTakeBack,
    StillLive,
    HangupFailed,
    CouldNotAsk,
    RetryRefused,
    RetrySkipped,
    NotSettled,
}

impl LiveRefusalOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cleared => "cleared",
            Self::ClearedByWait => "cleared_by_wait",
            Self::EndedUnowned => "ended_unowned",
            Self::PendingTakeBack => "pending_take_back",
            Self::StillLive => "still_live",
            Self::HangupFailed => "hangup_failed",
            Self::CouldNotAsk => "could_not_ask",
            Self::RetryRefused => "retry_refused",
            Self::RetrySkipped => "retry_skipped",
            Self::NotSettled => "not_settled",
        }
    }

    /// `isClearedRefusal(outcome)`: the terminal in the way is gone, so the start is worth another try.
    #[must_use]
    pub const fn is_cleared(self) -> bool {
        matches!(
            self,
            Self::Cleared | Self::ClearedByWait | Self::EndedUnowned
        )
    }
}

/// A start that failed.
#[derive(Clone)]
pub struct SpawnFailure {
    pub error: StartError,
    /// What the terminal the new one was to follow had printed.
    pub previous_scrollback: String,
}
