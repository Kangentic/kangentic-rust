//! A finalize that did not answer in time.
//!
//! The press stops waiting after 30 seconds, and the request stays open for 90 more. So a report can
//! say whether the worker was slow, stuck or gone, and an idle timer does not end a worker that is
//! still decoding.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::{Instant, timeout};

use super::parts::WorkerRun;
use super::{DictationClient, DictationError, Settled};
use crate::engines::FinalizeStep;

/// How long the worker is still listened to.
const LATE_LIMIT: Duration = Duration::from_secs(90);

/// A finalize the press no longer waits for.
#[derive(Debug)]
pub struct FinalizeTimeout {
    outcome: oneshot::Receiver<LateFinalize>,
}

impl FinalizeTimeout {
    /// Waits until the request ends. `None` when the app's runtime ended first.
    pub async fn outcome(self) -> Option<LateFinalize> {
        self.outcome.await.ok()
    }
}

/// How a finalize ended after its press stopped waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LateOutcome {
    LateAnswer,
    LateError,
    WorkerExit,
    /// Nothing came, and the session was cancelled.
    NoAnswer,
    /// Dictation was turned off, or the app quit. No defect.
    TurnedOff,
}

impl LateOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LateAnswer => "late_answer",
            Self::LateError => "late_error",
            Self::WorkerExit => "worker_exit",
            Self::NoAnswer => "no_answer",
            Self::TurnedOff => "turned_off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LateFinalize {
    pub outcome: LateOutcome,
    /// How long after the press gave up the answer came, when one did.
    pub late_by: Option<Duration>,
    /// The last step the worker named. `None` when it never read the request.
    pub step: Option<FinalizeStep>,
    /// The worker's own thread was held up since the finalize was sent.
    pub worker_held: bool,
    /// The system did not run the worker for a while since then.
    pub worker_not_scheduled: bool,
}

/// What the worker's watchdog had written when a finalize was sent.
pub(super) struct WorkerWatch {
    run: Arc<dyn WorkerRun>,
    held_lines: usize,
    not_scheduled_lines: usize,
}

impl WorkerWatch {
    pub(super) fn new(run: Arc<dyn WorkerRun>) -> Self {
        Self {
            held_lines: run.held_lines(),
            not_scheduled_lines: run.not_scheduled_lines(),
            run,
        }
    }
}

impl DictationClient {
    /// Listens on for the answer to request `id`.
    pub(super) fn watch_late(
        &self,
        id: u64,
        dictation_session_id: String,
        answer: oneshot::Receiver<Settled>,
        watch: WorkerWatch,
    ) -> FinalizeTimeout {
        let (sender, outcome) = oneshot::channel();
        let client = self.clone();
        let gave_up_at = Instant::now();
        self.0.runtime.spawn(async move {
            let settled = timeout(LATE_LIMIT, answer).await;
            let answered_after = gave_up_at.elapsed();
            let (outcome, step) = match settled {
                Ok(Ok(settled)) => (outcome_of(&settled.answer), settled.step),
                Ok(Err(_)) => (LateOutcome::TurnedOff, None),
                Err(_) => {
                    let mut state = client.0.lock();
                    state.pending.remove(&id);
                    (
                        LateOutcome::NoAnswer,
                        state.take_step(&dictation_session_id),
                    )
                }
            };
            let answered = matches!(outcome, LateOutcome::LateAnswer | LateOutcome::LateError);
            // Nobody listens when the press had nothing to report.
            let _ = sender.send(LateFinalize {
                outcome,
                late_by: answered.then_some(answered_after),
                step,
                worker_held: watch.run.held_lines() > watch.held_lines,
                worker_not_scheduled: watch.run.not_scheduled_lines() > watch.not_scheduled_lines,
            });
            if outcome == LateOutcome::NoAnswer {
                client.cancel(&dictation_session_id);
            } else {
                client.0.arm_idle_timer(&mut client.0.lock());
            }
        });
        FinalizeTimeout { outcome }
    }
}

fn outcome_of(answer: &Result<Option<String>, DictationError>) -> LateOutcome {
    match answer {
        Ok(_) => LateOutcome::LateAnswer,
        Err(DictationError::Worker(_)) => LateOutcome::LateError,
        Err(DictationError::TurnedOff | DictationError::ShutDown) => LateOutcome::TurnedOff,
        Err(
            DictationError::WorkerExited
            | DictationError::Unavailable(_)
            | DictationError::TimedOut,
        ) => LateOutcome::WorkerExit,
    }
}
