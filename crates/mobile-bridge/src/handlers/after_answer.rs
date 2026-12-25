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
