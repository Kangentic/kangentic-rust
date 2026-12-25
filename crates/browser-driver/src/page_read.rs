//! The limit on what a screenshot reads from the page before it captures.
//!
//! A page busy in its own code answers nothing until that code ends, and a read has no limit of its own.
//! On a page that blocked its main thread for 15 s the screenshot sat in its first read for 13 s, so the
//! capture's own limit never started.

use std::time::Duration;

use tokio::time::{Instant, sleep_until};

use crate::started::Started;

/// How long the page gets to answer one round of reads before the call gives up.
pub const PAGE_READ_TIMEOUT: Duration = Duration::from_millis(5000);

/// The agent's next step when the page itself is why there is no image.
pub const WAIT_THEN_RETRY: &str =
    "Use kangentic_browser_wait for an element the finished page shows, then take the screenshot again.";

/// The page did not answer a read in time, so there is no image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "The page did not answer within {}s, so its own code is probably still running and no screenshot was taken. {WAIT_THEN_RETRY}",
    PAGE_READ_TIMEOUT.as_secs()
)]
pub struct PageNotAnsweringError;

/// The moment one round of reads must have answered by.
///
/// The original adds to the wall clock. This one uses the clock that is never set back, so the limit is
/// the same length when the computer's time changes under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReadDeadline(Instant);

impl ReadDeadline {
    /// The deadline of a round that starts now.
    #[must_use]
    pub fn from_now() -> Self {
        Self(Instant::now() + PAGE_READ_TIMEOUT)
    }
}

/// The answer to `read`, or `None` at the deadline. The read is left running and its late answer is
/// lost, because the protocol has no way to call one off. That is why this takes work already started.
pub async fn answer_or_none_before<Answer: Send + 'static>(
    deadline: ReadDeadline,
    read: Started<Answer>,
) -> Option<Answer> {
    // A deadline already past still gives an answer in hand its chance.
    let at_least = Instant::now() + Duration::from_millis(1);
    tokio::select! {
        // An answer that comes in the same moment as the limit is late: in the recorded screenshot whose page
        // answers after exactly 5 s, the original gives up. `timeout_at` looks at the answer first.
        biased;
        () = sleep_until(deadline.0.max(at_least)) => None,
        answer = read => Some(answer),
    }
}

/// The answer to `read`, or an error at the deadline.
///
/// # Errors
/// When the page did not answer in time.
pub async fn answered_before<Answer: Send + 'static>(
    deadline: ReadDeadline,
    read: Started<Answer>,
) -> Result<Answer, PageNotAnsweringError> {
    answer_or_none_before(deadline, read)
        .await
        .ok_or(PageNotAnsweringError)
}
