//! `pr-refresh-scheduler.ts`: keeps the pull requests of the open project fresh, one lookup at a time.

use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_diagnostics::logs::project_log::{ProjectLogTarget, with_project_log};
use kangentic_shared_domain::git::PR_REFRESH_INTERVAL_MS;
use kangentic_shared_types::Project;
use tokio::task::AbortHandle;

use crate::linking::{LinkPrOptions, PrLinks};
use crate::refresh::{next_pr_due_at, pick_next_due_pr};
use crate::shared::connector::PrLookupCaller;

/// The least time between two lookups of the queue.
pub const PR_REFRESH_MIN_GAP_MS: i64 = 10_000;
/// How old a look has to be before the queue looks again.
const INTERVAL_MS: i64 = PR_REFRESH_INTERVAL_MS.cast_signed();

/// `prRefreshScheduler`. A clone is the same one. Its calls have to be made inside a tokio runtime.
#[derive(Clone)]
pub struct PrRefreshScheduler {
    links: PrLinks,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    active_project_id: Option<String>,
    timer: Option<Timer>,
    timers_started: u64,
    /// Counts the stops, so that work from before one starts nothing after it.
    generation: u64,
}

impl State {
    /// Stops what runs, and makes this the open project. Answers the count that work for it goes by.
    fn restart(&mut self, active_project_id: Option<String>) -> u64 {
        self.generation += 1;
        if let Some(timer) = self.timer.take() {
            timer.task.abort();
        }
        self.active_project_id = active_project_id;
        self.generation
    }
}

/// A round that waits for its time. One that began is never stopped.
struct Timer {
    number: u64,
    task: AbortHandle,
}

impl PrRefreshScheduler {
    /// A scheduler that does nothing yet.
    #[must_use]
    pub fn new(links: PrLinks) -> Self {
        Self {
            links,
            state: Arc::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing here panics halfway a change.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `startForProject(context, project)`: looks at every pull request of the project now, and goes on with
    /// the queue when its settings ask for that.
    pub fn start_for_project(&self, project: &Project) {
        let generation = self.state().restart(Some(project.id.clone()));
        self.forget_looks();
        let settings = self.links.parts().settings.effective(Some(&project.path));
        let is_queue_enabled = settings.git.pr_auto_refresh;
        let (scheduler, project) = (self.clone(), project.clone());
        tokio::spawn(async move {
            if !scheduler.is_current(generation, &project) {
                return;
            }
            let sweep = scheduler.links.refresh_project_prs(&project.id);
            with_project_log(ProjectLogTarget::new(&project.name, None), sweep).await;
            if is_queue_enabled {
                scheduler.arm(&project, generation, PR_REFRESH_MIN_GAP_MS);
            }
        });
    }

    /// `stop(projectId)`: stops the queue of that project, or any with none given.
    pub fn stop(&self, project_id: Option<&str>) {
        {
            let mut state = self.state();
            if project_id.is_some() && project_id != state.active_project_id.as_deref() {
                return;
            }
            state.restart(None);
        }
        self.forget_looks();
    }

    fn forget_looks(&self) {
        self.links.clear_pr_check_stamps();
        self.links.cancel_pending_verdict_repolls();
    }

    /// Whether nothing was stopped since, and the project is still the open one.
    fn is_current(&self, generation: u64, project: &Project) -> bool {
        let state = self.state();
        state.generation == generation
            && state.active_project_id.as_ref() == Some(&project.id)
            && self.links.parts().projects.current().as_ref() == Some(&project.id)
    }

    /// Starts the wait for the next round, unless one waits or this work is from before a stop.
    fn arm(&self, project: &Project, generation: u64, delay_ms: i64) {
        if !self.is_current(generation, project) {
            return;
        }
        let mut state = self.state();
        if state.generation != generation || state.timer.is_some() {
            return;
        }
        state.timers_started += 1;
        let number = state.timers_started;
        let delay = Duration::from_millis(delay_ms.max(PR_REFRESH_MIN_GAP_MS).unsigned_abs());
        let (scheduler, project) = (self.clone(), project.clone());
        let round = async move {
            tokio::time::sleep(delay).await;
            if !scheduler.fires(number) {
                return;
            }
            // Stands in for what the original's round throws, so that the queue goes on after a defect.
            let next = AssertUnwindSafe(scheduler.tick(&project, generation))
                .catch_unwind()
                .await
                .unwrap_or_else(|_| {
                    let error = Caught::named("Error", "The round panicked");
                    tracing::error!("[pr-refresh] tick failed: {error}");
                    scheduler.links.parts().reports.report_at("tick", &error);
                    Some(INTERVAL_MS)
                });
            if let Some(delay_ms) = next {
                scheduler.arm(&project, generation, delay_ms);
            }
        };
        state.timer = Some(Timer {
            number,
            task: tokio::spawn(round).abort_handle(),
        });
    }

    /// Whether a timer that ran out still counts. It is no longer one that can be stopped then.
    fn fires(&self, number: u64) -> bool {
        let mut state = self.state();
        state
            .timer
            .take_if(|timer| timer.number == number)
            .is_some()
    }

    /// Looks at the pull request that is due, and says how long to wait for the next round. `None` ends the
    /// queue, because another project is open.
    async fn tick(&self, project: &Project, generation: u64) -> Option<i64> {
        if !self.is_current(generation, project) {
            return None;
        }
        let links = &self.links;
        let eligible: Vec<String> = links
            .list_refresh_eligible_tasks(&project.id)
            .into_iter()
            .map(|task| task.id)
            .collect();
        links.prune_pr_check_stamps(&eligible.iter().map(String::as_str).collect());
        let now = links.parts().clock.now_ms();
        let checked_at = |task_id: &str| links.last_pr_check_at(task_id);
        let Some(task_id) = pick_next_due_pr(&eligible, checked_at, now, INTERVAL_MS) else {
            let due_at = next_pr_due_at(&eligible, checked_at, now, INTERVAL_MS);
            let wait = due_at.map_or(INTERVAL_MS, |due_at| due_at - now);
            return Some(wait.min(INTERVAL_MS));
        };
        let options =
            LinkPrOptions::for_task(Some(&project.id), task_id, PrLookupCaller::RefreshPoll);
        let check = links.link_pr(options);
        if let Err(error) =
            with_project_log(ProjectLogTarget::new(&project.name, None), check).await
        {
            let error = error.caught();
            tracing::error!("[pr-refresh] check failed: {error}");
            links.parts().reports.report_at("check", &error);
        }
        Some(PR_REFRESH_MIN_GAP_MS)
    }
}
