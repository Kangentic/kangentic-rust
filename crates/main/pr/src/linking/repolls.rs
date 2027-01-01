//! Looking again soon: at a pull request whose platform has no verdict yet, and at one whose checks run.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_diagnostics::logs::project_log::carry_project_log;
use kangentic_shared_types::{PRMergeReadiness, PRState, Task};
use tokio::task::AbortHandle;

use super::{PrLinkRequest, PrLinks, short};
use crate::shared::connector::PrLookupCaller;

/// How long each wait for a verdict is. After the last one the platform's "unknown" is taken as it is.
const PENDING_VERDICT_RETRY_DELAYS_MS: [u64; 2] = [5_000, 20_000];
/// How long it waits between two looks at running checks.
const IN_FLIGHT_VERDICT_REPOLL_MS: u64 = 30_000;
/// How long it goes on with that.
const IN_FLIGHT_VERDICT_REPOLL_BUDGET_MS: i64 = 30 * 60_000;

/// The next looks, by task.
#[derive(Default)]
pub(super) struct Repolls {
    pending: HashMap<String, Pending>,
    in_flight: HashMap<String, InFlight>,
    timers_started: u64,
}

#[derive(Default)]
struct Pending {
    /// How many waits there were.
    attempt: usize,
    timer: Option<Timer>,
}

struct InFlight {
    started_at: i64,
    timer: Option<Timer>,
    is_exhausted: bool,
}

/// A look that waits for its time. One that began is never stopped.
struct Timer {
    number: u64,
    task: AbortHandle,
}

/// What a look waits for.
#[derive(Debug, Clone, Copy)]
enum Awaited {
    Verdict,
    Checks,
}

impl Repolls {
    /// Whether an old verdict may stay for another wait.
    pub fn may_hold(&self, task_id: &str) -> bool {
        let attempt = self
            .pending
            .get(task_id)
            .map_or(0, |pending| pending.attempt);
        attempt < PENDING_VERDICT_RETRY_DELAYS_MS.len()
    }

    fn timer(&mut self, awaited: Awaited, task_id: &str) -> Option<&mut Option<Timer>> {
        match awaited {
            Awaited::Verdict => self
                .pending
                .get_mut(task_id)
                .map(|pending| &mut pending.timer),
            Awaited::Checks => self
                .in_flight
                .get_mut(task_id)
                .map(|checks| &mut checks.timer),
        }
    }

    /// Forgets that a task is waited for, and its next look.
    fn clear(&mut self, awaited: Awaited, task_id: &str) {
        let timer = match awaited {
            Awaited::Verdict => self
                .pending
                .remove(task_id)
                .and_then(|pending| pending.timer),
            Awaited::Checks => self
                .in_flight
                .remove(task_id)
                .and_then(|checks| checks.timer),
        };
        if let Some(timer) = timer {
            timer.task.abort();
        }
    }
}

/// `wantsInFlightVerdictRepoll`: whether its checks run now, and somebody wants to see them end.
pub(super) fn wants_in_flight(task: &Task, request: &PrLinkRequest) -> bool {
    request.repoll_in_flight_verdict
        && task
            .pr_state
            .as_ref()
            .is_some_and(|state| *state == PRState::Open)
        && task.pr_merge_readiness.as_ref().is_some_and(|verdict| {
            *verdict == PRMergeReadiness::Running || *verdict == PRMergeReadiness::Queued
        })
}

impl PrLinks {
    /// `schedulePendingVerdictRepoll`
    pub(super) fn schedule_pending(&self, task_id: &str, request: &PrLinkRequest) {
        let mut state = self.state();
        let attempt = match state.repolls.pending.get(task_id) {
            Some(Pending { timer: Some(_), .. }) => return,
            Some(pending) => pending.attempt,
            None => 0,
        };
        let Some(delay) = PENDING_VERDICT_RETRY_DELAYS_MS.get(attempt) else {
            return;
        };
        let request = PrLinkRequest {
            force: true,
            ..request.clone()
        };
        let timer = self.start(
            &mut state.repolls,
            Awaited::Verdict,
            task_id,
            *delay,
            request,
        );
        let pending = Pending {
            attempt: attempt + 1,
            timer: Some(timer),
        };
        state.repolls.pending.insert(task_id.to_owned(), pending);
    }

    /// `scheduleInFlightVerdictRepoll`
    pub(super) fn schedule_in_flight(&self, task: &Task, request: &PrLinkRequest) {
        // The original writes a number that is not there into its log this way.
        let number = task
            .pr_number
            .map_or_else(|| "null".to_owned(), |number| number.to_string());
        let now = self.parts().clock.now_ms();
        let mut state = self.state();
        let started_at = match state.repolls.in_flight.get(&task.id) {
            Some(checks) if checks.timer.is_some() || checks.is_exhausted => return,
            Some(checks) => checks.started_at,
            None => {
                tracing::info!(
                    "[pr-linking] PR #{number} checks in flight for \"{}\": re-polling every {}s",
                    task.title,
                    IN_FLIGHT_VERDICT_REPOLL_MS / 1000
                );
                now
            }
        };
        let is_exhausted = now - started_at >= IN_FLIGHT_VERDICT_REPOLL_BUDGET_MS;
        let timer = if is_exhausted {
            tracing::info!(
                "[pr-linking] PR #{number} checks still in flight for \"{}\" after {} min: leaving it to the sweep",
                task.title,
                IN_FLIGHT_VERDICT_REPOLL_BUDGET_MS / 60_000
            );
            None
        } else {
            let request = PrLinkRequest {
                bypass_throttle: true,
                scrollback: None,
                ..request.clone()
            };
            let delay = IN_FLIGHT_VERDICT_REPOLL_MS;
            Some(self.start(
                &mut state.repolls,
                Awaited::Checks,
                &task.id,
                delay,
                request,
            ))
        };
        let checks = InFlight {
            started_at,
            timer,
            is_exhausted,
        };
        state.repolls.in_flight.insert(task.id.clone(), checks);
    }

    fn start(
        &self,
        repolls: &mut Repolls,
        awaited: Awaited,
        task_id: &str,
        delay_ms: u64,
        request: PrLinkRequest,
    ) -> Timer {
        repolls.timers_started += 1;
        let number = repolls.timers_started;
        let links = self.clone();
        let task_id = task_id.to_owned();
        let look = carry_project_log(async move {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            if links.fires(awaited, &task_id, number) {
                links.look_again(awaited, task_id, request).await;
            }
        });
        Timer {
            number,
            task: tokio::spawn(look).abort_handle(),
        }
    }

    /// Whether a timer that ran out still counts. It is no longer one that can be stopped then.
    fn fires(&self, awaited: Awaited, task_id: &str, number: u64) -> bool {
        let mut state = self.state();
        state
            .repolls
            .timer(awaited, task_id)
            .and_then(|timer| timer.take_if(|timer| timer.number == number))
            .is_some()
    }

    /// Boxed, because a look can start the next one.
    fn look_again(
        &self,
        awaited: Awaited,
        task_id: String,
        mut request: PrLinkRequest,
    ) -> BoxFuture<'static, ()> {
        // `repollDeps`
        request.on_linked = Arc::clone(
            request
                .on_repoll_linked
                .as_ref()
                .unwrap_or(&request.on_linked),
        );
        request.resolve_options.lookup_caller = Some(PrLookupCaller::LinkPass);
        let links = self.clone();
        Box::pin(async move {
            let Err(error) = links.link_pr_for_task(&task_id, &request).await else {
                return;
            };
            links.state().repolls.clear(awaited, &task_id);
            let what = match awaited {
                Awaited::Verdict => "merge-readiness",
                Awaited::Checks => "in-flight",
            };
            tracing::error!(
                "[pr-linking] {what} re-poll failed for task {}: {error}",
                short(&task_id)
            );
        })
    }

    pub(super) fn settle_pending(&self, task_id: &str) {
        self.state().repolls.clear(Awaited::Verdict, task_id);
    }

    pub(super) fn settle_in_flight(&self, task_id: &str) {
        self.state().repolls.clear(Awaited::Checks, task_id);
    }

    /// `cancelVerdictRepollsForTask(taskId)`
    pub fn cancel_verdict_repolls_for_task(&self, task_id: &str) {
        self.settle_pending(task_id);
        self.settle_in_flight(task_id);
    }

    /// `cancelPendingVerdictRepolls()`: for every task.
    pub fn cancel_pending_verdict_repolls(&self) {
        let mut state = self.state();
        let repolls = &mut state.repolls;
        let pending = repolls
            .pending
            .drain()
            .filter_map(|(_, pending)| pending.timer);
        let checks = repolls
            .in_flight
            .drain()
            .filter_map(|(_, checks)| checks.timer);
        for timer in pending.chain(checks) {
            timer.task.abort();
        }
    }
}
