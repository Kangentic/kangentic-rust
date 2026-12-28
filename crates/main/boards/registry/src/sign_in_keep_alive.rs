//! Renews every saved sign-in once a day, so that one nobody uses does not run out.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::task::AbortHandle;

use crate::board_registry::BoardRegistry;
use crate::shared::adapter::BoardAdapter;
use crate::shared::in_order::lock;
use crate::shared::reports::{HandledReport, ReportLevel, Reporter};

/// How long after the start the first pass is.
pub const KEEP_ALIVE_FIRST_PASS_DELAY: Duration = Duration::from_secs(2 * 60);
/// How long after a pass the next one is.
pub const KEEP_ALIVE_PASS_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// The name the reporter is made with.
pub const KEEP_ALIVE_REPORT_SOURCE: &str = "board-sign-in-keep-alive";

/// `runSignInKeepAlivePass`: asks every service that can renew, one after the other. A failure of one does
/// not stop the others.
pub async fn run_sign_in_keep_alive_pass(
    adapters: &[Arc<dyn BoardAdapter>],
    reporter: &dyn Reporter,
) {
    for adapter in adapters {
        let Some(renewal) = adapter.keep_sign_in_alive(None) else {
            continue;
        };
        if let Err(error) = renewal.await {
            let report = HandledReport {
                tags: vec![("provider", adapter.id().to_string())],
                detail_tags: Vec::new(),
                level: ReportLevel::Warning,
            };
            reporter.report(&error, report);
        }
    }
}

/// `signInKeepAlive`: the timer. Its clones are the same timer.
#[derive(Clone)]
pub struct SignInKeepAlive {
    registry: Arc<BoardRegistry>,
    reporter: Arc<dyn Reporter>,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    running: bool,
    /// The wait for the next pass. `None` while a pass runs.
    timer: Option<(u64, AbortHandle)>,
    timers: u64,
}

impl SignInKeepAlive {
    /// A timer that does not run yet. `reporter` is the one made with [`KEEP_ALIVE_REPORT_SOURCE`].
    #[must_use]
    pub fn new(registry: Arc<BoardRegistry>, reporter: Arc<dyn Reporter>) -> Self {
        Self {
            registry,
            reporter,
            state: Arc::default(),
        }
    }

    /// Starts it, unless it runs already. It needs a running Tokio.
    pub fn start(&self) {
        let mut state = lock(&self.state);
        if !state.running {
            state.running = true;
            self.arm(&mut state, KEEP_ALIVE_FIRST_PASS_DELAY);
        }
    }

    /// Stops it. A pass that runs goes on to its end.
    pub fn stop(&self) {
        let mut state = lock(&self.state);
        state.running = false;
        if let Some((_, timer)) = state.timer.take() {
            timer.abort();
        }
    }

    fn arm(&self, state: &mut State, delay: Duration) {
        state.timers += 1;
        let (this, number) = (self.clone(), state.timers);
        let timer = tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            {
                let mut state = lock(&this.state);
                if state
                    .timer
                    .as_ref()
                    .is_none_or(|(current, _)| *current != number)
                {
                    return;
                }
                state.timer = None;
            }
            run_sign_in_keep_alive_pass(&this.registry.list(), &*this.reporter).await;
            let mut state = lock(&this.state);
            if state.running && state.timer.is_none() {
                this.arm(&mut state, KEEP_ALIVE_PASS_INTERVAL);
            }
        });
        state.timer = Some((number, timer.abort_handle()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board_registry::tests::NamedAdapter;
    use crate::error::BoardError;
    use crate::testing::RecordedReports;
    use kangentic_shared_types::ExternalSource;
    use tokio::sync::Notify;
    use tokio::time::sleep;

    type Asked = Arc<Mutex<Vec<ExternalSource>>>;

    fn renewing(
        id: ExternalSource,
        asked: &Asked,
        failure: Option<BoardError>,
    ) -> Arc<dyn BoardAdapter> {
        let asked = asked.clone();
        Arc::new(NamedAdapter {
            renew: Box::new(move || {
                let (asked, failure) = (asked.clone(), failure.clone());
                Some(Box::pin(async move {
                    lock(&asked).push(id);
                    failure.map_or(Ok(()), Err)
                }))
            }),
            ..NamedAdapter::new(id)
        })
    }

    /// These are the cases of `board-sign-in-keep-alive.test.ts`.
    #[tokio::test]
    async fn a_pass_asks_every_service_that_can_renew_and_reports_one_that_fails() {
        let (asked, reports) = (Asked::default(), RecordedReports::default());
        let adapters = [
            renewing(
                ExternalSource::Linear,
                &asked,
                Some(BoardError::unexpected_shape("x")),
            ),
            Arc::new(NamedAdapter::new(ExternalSource::Trello)),
            renewing(ExternalSource::Jira, &asked, None),
        ];
        run_sign_in_keep_alive_pass(&adapters, &reports).await;
        assert_eq!(
            *lock(&asked),
            [ExternalSource::Linear, ExternalSource::Jira]
        );
        let report = HandledReport {
            tags: vec![("provider", "linear".to_owned())],
            detail_tags: Vec::new(),
            level: ReportLevel::Warning,
        };
        assert_eq!(reports.taken(), [("TypeError", report)]);
    }

    fn timer(adapter: Arc<dyn BoardAdapter>) -> SignInKeepAlive {
        let mut registry = BoardRegistry::new(Box::new(|_| {}));
        registry.register(adapter).unwrap();
        SignInKeepAlive::new(Arc::new(registry), Arc::new(RecordedReports::default()))
    }

    const MOMENT: Duration = Duration::from_millis(1);

    #[tokio::test(start_paused = true)]
    async fn runs_after_two_minutes_and_then_once_a_day_until_it_is_stopped() {
        let asked = Asked::default();
        let timer = timer(renewing(ExternalSource::Linear, &asked, None));
        let passes = || lock(&asked).len();
        timer.start();
        timer.start();
        sleep(KEEP_ALIVE_FIRST_PASS_DELAY - MOMENT).await;
        assert_eq!(passes(), 0);
        sleep(MOMENT * 2).await;
        assert_eq!(passes(), 1);
        sleep(KEEP_ALIVE_PASS_INTERVAL).await;
        assert_eq!(passes(), 2);
        timer.stop();
        sleep(KEEP_ALIVE_PASS_INTERVAL * 3).await;
        assert_eq!(passes(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_during_a_pass_holds_and_a_start_then_leaves_one_timer() {
        for starts_again in [false, true] {
            let (asked, gate) = (Asked::default(), Arc::new(Notify::new()));
            let (seen, opened) = (asked.clone(), gate.clone());
            let slow = NamedAdapter {
                renew: Box::new(move || {
                    let (seen, opened) = (seen.clone(), opened.clone());
                    Some(Box::pin(async move {
                        lock(&seen).push(ExternalSource::Linear);
                        opened.notified().await;
                        Ok(())
                    }))
                }),
                ..NamedAdapter::new(ExternalSource::Linear)
            };
            let timer = timer(Arc::new(slow));
            timer.start();
            sleep(KEEP_ALIVE_FIRST_PASS_DELAY + MOMENT).await;
            assert_eq!(lock(&asked).len(), 1);
            timer.stop();
            if starts_again {
                timer.start();
            }
            gate.notify_one();
            sleep(MOMENT).await;
            assert_eq!(lock(&timer.state).timer.is_some(), starts_again);
            assert_eq!(lock(&timer.state).timers, if starts_again { 2 } else { 1 });
            timer.stop();
            sleep(KEEP_ALIVE_PASS_INTERVAL * 3).await;
            assert_eq!(lock(&asked).len(), 1);
        }
    }
}
