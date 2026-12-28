use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::sync::oneshot;

use crate::PaneError;

/// The answer to a call. The work is under way before this is returned, so dropping it cancels nothing.
///
/// When the pane or the window goes away first, it answers [`PaneError::Closed`]. It may never answer once
/// the window's thread has ended, so whoever waits for it while the app quits sets a time limit.
/// Never block on it on the window's thread, because that thread is the one that answers.
#[derive(Debug)]
pub struct Reply<T>(oneshot::Receiver<Result<T, PaneError>>);

/// The other end of a [`Reply`]. Dropped without an answer, it answers [`PaneError::Closed`].
#[derive(Debug)]
pub struct ReplyTo<T>(oneshot::Sender<Result<T, PaneError>>);

/// An answer to give later, and the promise of it. Public so a fake pane can answer too.
#[must_use]
pub fn reply<T>() -> (ReplyTo<T>, Reply<T>) {
    let (sender, receiver) = oneshot::channel();
    (ReplyTo(sender), Reply(receiver))
}

impl<T> Reply<T> {
    #[must_use]
    pub fn ready(answer: Result<T, PaneError>) -> Self {
        let (to, reply) = reply();
        to.send(answer);
        reply
    }
}

impl<T> ReplyTo<T> {
    /// Answer. A caller that no longer listens is not an error, and what it was sent is dropped.
    pub fn send(self, answer: Result<T, PaneError>) {
        let _ = self.0.send(answer);
    }
}

impl<T> Future for Reply<T> {
    type Output = Result<T, PaneError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(context)
            .map(|answer| answer.unwrap_or(Err(PaneError::Closed)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn answers_what_was_sent_and_closed_when_nobody_will() {
        assert_eq!(Reply::ready(Ok(7)).await, Ok(7));
        let (to, waiting) = reply::<()>();
        drop(to);
        assert_eq!(waiting.await, Err(PaneError::Closed));
    }
}
