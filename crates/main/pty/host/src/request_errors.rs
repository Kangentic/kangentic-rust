//! `pty-host-request-errors.ts`: a request the host did not answer.

use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{BoxFuture, Shared};
use kangentic_remote_link::error::RemoteError;

use crate::words::words;

/// `HOST_STDERR_SETTLE_MS`: how long the host's own lines about a stall may take to arrive after it runs again.
pub const HOST_STDERR_SETTLE: Duration = Duration::from_millis(1_000);

words! {
    /// `PtyHostRequestCause`
    pub enum RequestCause {
        HostTimeout = "host_timeout",
        HostExited = "host_exited",
    }
}

words! {
    /// What became of a request after its time ran out.
    pub enum LateOutcome {
        Late = "late",
        LateError = "late_error",
        HostExited = "host_exited",
        None = "none",
    }
}

/// `PtyHostLateAnswer`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LateAnswer {
    pub outcome: LateOutcome,
    pub answered_after_ms: Option<i64>,
}

/// How many programs waited for the host to run them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecQueue {
    pub at_send: usize,
    pub at_timeout: usize,
}

/// `PtyHostTimeoutFacts`: what is known of a request whose time ran out.
#[derive(Clone)]
pub struct TimeoutFacts {
    pub method: String,
    /// How late the timer itself fired.
    pub timer_late_ms: i64,
    /// Whether the host said that it was held up meanwhile. `None` when that cannot be known.
    pub host_held: Arc<dyn Fn() -> Option<bool> + Send + Sync>,
    /// `None` when no answer is waited for.
    pub late_answer: Option<Shared<BoxFuture<'static, LateAnswer>>>,
    /// Only for a request to run a program.
    pub exec_queue: Option<ExecQueue>,
}

impl fmt::Debug for TimeoutFacts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TimeoutFacts")
            .field("method", &self.method)
            .field("timer_late_ms", &self.timer_late_ms)
            .field("exec_queue", &self.exec_queue)
            .finish_non_exhaustive()
    }
}

/// Why a request has no result.
#[derive(Debug, Clone, thiserror::Error)]
pub enum HostRequestError {
    /// `PtyHostTimeoutError`
    #[error("The pty host did not answer {method} in time")]
    Timeout {
        method: String,
        facts: Option<Arc<TimeoutFacts>>,
    },
    /// `PtyHostExitedError`
    #[error("{0}")]
    Exited(String),
    /// The host answered with an error.
    #[error(transparent)]
    Refused(RemoteError),
}

impl HostRequestError {
    #[must_use]
    pub fn timeout(method: impl Into<String>) -> Self {
        Self::Timeout {
            method: method.into(),
            facts: None,
        }
    }

    /// `new PtyHostExitedError()`
    #[must_use]
    pub fn exited() -> Self {
        Self::Exited("The pty host exited".to_owned())
    }

    /// The class of the error, by which callers in another process tell it apart.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Timeout { .. } => "PtyHostTimeoutError",
            Self::Exited(_) => "PtyHostExitedError",
            Self::Refused(error) => &error.name,
        }
    }

    #[must_use]
    pub const fn cause(&self) -> Option<RequestCause> {
        match self {
            Self::Timeout { .. } => Some(RequestCause::HostTimeout),
            Self::Exited(_) => Some(RequestCause::HostExited),
            Self::Refused(_) => None,
        }
    }

    const fn facts(&self) -> Option<&Arc<TimeoutFacts>> {
        match self {
            Self::Timeout { facts, .. } => facts.as_ref(),
            _ => None,
        }
    }
}

impl From<RemoteError> for HostRequestError {
    fn from(error: RemoteError) -> Self {
        Self::Refused(error)
    }
}

/// Without the facts of a timeout, which never leave the process.
impl From<&HostRequestError> for RemoteError {
    fn from(error: &HostRequestError) -> Self {
        match error {
            HostRequestError::Refused(error) => error.clone(),
            _ => Self::named(error.name(), error.to_string()),
        }
    }
}

/// The error, then the one it was made from. Nothing further down counts.
fn itself_and_source<'error>(
    error: &'error (dyn Error + 'static),
) -> impl Iterator<Item = &'error HostRequestError> {
    [Some(error), error.source()]
        .into_iter()
        .flatten()
        .filter_map(|candidate| candidate.downcast_ref())
}

/// `hostRequestCauseOf(error)`: whether the host itself did not answer. It goes by the type and never by the
/// text, so an error the host passed on is none.
#[must_use]
pub fn host_request_cause_of(error: &(dyn Error + 'static)) -> Option<RequestCause> {
    itself_and_source(error).find_map(HostRequestError::cause)
}

/// `ptyHostTimeoutFactsOf(error)`
#[must_use]
pub fn timeout_facts_of<'error>(
    error: &'error (dyn Error + 'static),
) -> Option<&'error Arc<TimeoutFacts>> {
    itself_and_source(error).find_map(HostRequestError::facts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("x")]
    struct Wrapped(#[source] Box<dyn Error>);

    fn wrapped(error: impl Error + 'static) -> Wrapped {
        Wrapped(Box::new(error))
    }

    #[test]
    fn an_error_that_is_no_timeout_has_no_facts_of_one() {
        assert!(timeout_facts_of(&HostRequestError::exited()).is_none());
        let refused = HostRequestError::Refused(RemoteError::new("no"));
        assert!(timeout_facts_of(&wrapped(refused)).is_none());
    }

    #[test]
    fn the_cause_is_read_one_level_down_and_by_type() {
        let timeout = || HostRequestError::timeout("exec");
        let plain = RemoteError::new("The pty host did not answer exec in time");

        assert_eq!(
            host_request_cause_of(&timeout()),
            Some(RequestCause::HostTimeout)
        );
        assert_eq!(
            host_request_cause_of(&HostRequestError::exited()),
            Some(RequestCause::HostExited)
        );
        assert_eq!(
            host_request_cause_of(&HostRequestError::Refused(plain.clone())),
            None
        );
        assert_eq!(host_request_cause_of(&plain), None);
        assert_eq!(
            host_request_cause_of(&wrapped(timeout())),
            Some(RequestCause::HostTimeout)
        );
        let exited = wrapped(HostRequestError::exited());
        assert_eq!(
            host_request_cause_of(&exited),
            Some(RequestCause::HostExited)
        );
        assert_eq!(host_request_cause_of(&wrapped(wrapped(timeout()))), None);
    }

    #[test]
    fn the_errors_say_what_the_original_says() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "request-errors") {
            let error = match case.argument::<Option<String>>(0) {
                Some(method) => HostRequestError::timeout(method),
                None => HostRequestError::exited(),
            };
            case.assert_returns(&RemoteError::from(&error).to_wire());
        }
    }

    #[test]
    fn the_facts_of_a_timeout_are_found_through_what_wraps_it() {
        let facts = Arc::new(TimeoutFacts {
            method: "exec".to_owned(),
            timer_late_ms: 3,
            host_held: Arc::new(|| None),
            late_answer: None,
            exec_queue: None,
        });
        let noted = HostRequestError::Timeout {
            method: "exec".to_owned(),
            facts: Some(Arc::clone(&facts)),
        };
        assert!(timeout_facts_of(&HostRequestError::timeout("exec")).is_none());
        assert!(Arc::ptr_eq(timeout_facts_of(&noted).unwrap(), &facts));
        assert!(Arc::ptr_eq(
            timeout_facts_of(&wrapped(noted)).unwrap(),
            &facts
        ));
    }
}
