//! Work that goes on once the phone has its answer.

use futures_util::FutureExt;
use futures_util::future::{Either, select};
use tokio::sync::oneshot;

use crate::app::{Asked, PhoneApp};
use crate::phone_tasks::Work;

/// What such work is called, in the log and in a report.
pub(super) struct Named {
    pub(super) stage: &'static str,
    /// `move-task 1a2b3c4d`
    pub(super) request: String,
    /// What the phone was told: `commit`, or `accept`.
    pub(super) after: &'static str,
}

impl Named {
    fn check<T>(&self, app: &PhoneApp, ended: Asked<T>) {
        if let Err(error) = ended {
            app.reports.failed(&*error, &[("stage", self.stage)]);
            let Self { request, after, .. } = self;
            tracing::error!("[mobile-bridge] {request} failed after {after}: {error}");
        }
    }

    /// Lets the work go on with nobody waiting for it. A failure is reported.
    pub(super) fn leave<T: 'static>(self, app: &PhoneApp, work: Work<T>) {
        let own_app = app.clone();
        app.background
            .spawn(async move { self.check(&own_app, work.await) }.boxed_local());
    }

    /// Waits until the work is certain or over, whichever is first. `None` once it is certain: the rest goes on
    /// without the phone.
    pub(super) async fn until_certain<T: 'static>(
        self,
        app: &PhoneApp,
        mut certain: oneshot::Receiver<()>,
        work: Work<T>,
    ) -> Asked<Option<T>> {
        match select(&mut certain, work).await {
            Either::Left((Ok(()), mut work)) => {
                // It may have ended in the same moment, and that report comes before the answer.
                match (&mut work).now_or_never() {
                    Some(ended) => self.check(app, ended),
                    None => self.leave(app, work),
                }
                Ok(None)
            }
            // It dropped the callback, so only its end says how it went.
            Either::Left((Err(_), work)) => work.await.map(Some),
            Either::Right((ended, _)) => {
                if certain.try_recv().is_ok() {
                    self.check(app, ended);
                    return Ok(None);
                }
                ended.map(Some)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Poll, Waker};

    use futures_util::FutureExt;
    use kangentic_analytics::analytics::caught::Caught;
    use serde_json::json;
    use tokio::sync::oneshot;

    use super::Named;
    use crate::phone_tasks::Work;
    use crate::tests::plain_app;

    fn named() -> Named {
        Named {
            stage: "pause_after_accept",
            request: "pause-session 1a2b3c4d".to_owned(),
            after: "accept",
        }
    }

    #[test]
    fn work_that_drops_its_signal_is_answered_when_it_ends() {
        let (app, _background, log) = plain_app();
        let (certain, signal) = oneshot::channel::<()>();
        drop(certain);
        let work: Work<u8> = async { Ok(7) }.boxed_local();
        let waited = named().until_certain(&app, signal, work).now_or_never();
        assert!(matches!(waited, Some(Ok(Some(7)))));
        assert!(log.entries().is_empty());
    }

    /// The phone is told it was accepted, so the failure goes to the report and not to the answer.
    #[test]
    fn work_that_fails_right_after_its_signal_is_reported_and_not_answered() {
        let (app, _background, log) = plain_app();
        let (certain, signal) = oneshot::channel::<()>();
        let work: Work<u8> = async move {
            certain.send(()).unwrap();
            Err(Caught::named("TypeError", "it broke").into())
        }
        .boxed_local();
        let mut waiting = named().until_certain(&app, signal, work).boxed_local();
        let waited = waiting.poll_unpin(&mut Context::from_waker(Waker::noop()));
        assert!(matches!(waited, Poll::Ready(Ok(None))));
        assert_eq!(
            log.entries(),
            [json!({ "at": 0, "report": "TypeError", "tags": { "stage": "pause_after_accept" } })]
        );
    }
}
