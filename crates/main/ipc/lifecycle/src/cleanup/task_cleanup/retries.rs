//! The worktree of a finished task that would not go: it is tried again, a few times and at longer and longer gaps.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use kangentic_activity_tracking::TimerId;
use kangentic_git_worktrees::removal::worktree_removal::WorktreeRemovalCaller;
use kangentic_shared_types::{OrUnknown, SwimlaneRole};

use super::{TaskCleanup, WorktreeDeletion, given, short, with_tasks};
use crate::app::Failure;
use crate::detach;

/// `DONE_REMOVAL_RETRY_SCHEDULE_MS`: after the move to Done.
pub const DONE_REMOVAL_RETRY_SCHEDULE: [Duration; 4] = [
    Duration::from_secs(10),
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(30 * 60),
];

/// `DoneRetryOptions`
#[derive(Debug, Clone, Copy)]
pub struct DoneRetry {
    pub caller: WorktreeRemovalCaller,
    /// A program in the worktree was found and left running.
    pub reap_left_running: bool,
    pub stayed_for_ms: Option<i64>,
}

impl DoneRetry {
    #[must_use]
    pub const fn of(caller: WorktreeRemovalCaller) -> Self {
        Self {
            caller,
            reap_left_running: false,
            stayed_for_ms: None,
        }
    }
}

/// `DoneRetryOutcome`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DoneRetryOutcome {
    Removed,
    Failed,
    NothingToRetry,
}

/// The tries to come for one worktree.
struct Schedule {
    cleanup: TaskCleanup,
    key: (String, String),
    steps: Vec<Duration>,
    /// For the first try only.
    reap_left_running: bool,
    failed_at: f64,
    timer: Cell<Option<TimerId>>,
}

/// `scheduledDoneRetries`: by the project's folder and the task.
#[derive(Default)]
pub struct DoneRemovalRetries(RefCell<HashMap<(String, String), Rc<Schedule>>>);

impl TaskCleanup {
    /// `retryDoneWorktreeRemoval`: whether the worktree is gone. It leaves a task alone that is not in Done any more.
    pub async fn retry_done_worktree_removal(
        &self,
        project_path: Option<&str>,
        task_id: &str,
        retry: DoneRetry,
    ) -> bool {
        self.attempt_done_worktree_removal(project_path, task_id, retry)
            .await
            == DoneRetryOutcome::Removed
    }

    async fn attempt_done_worktree_removal(
        &self,
        project_path: Option<&str>,
        task_id: &str,
        retry: DoneRetry,
    ) -> DoneRetryOutcome {
        let Some(project_path) = given(project_path) else {
            return DoneRetryOutcome::NothingToRetry;
        };
        let attempt = self.remove_worktree_of_done_task(project_path, task_id, retry);
        attempt.await.unwrap_or_else(|error| {
            tracing::warn!(
                "[TASK-REAP] Worktree removal retry ({}) failed for {} (non-fatal): {error}",
                retry.caller.as_str(),
                short(task_id)
            );
            DoneRetryOutcome::Failed
        })
    }

    async fn remove_worktree_of_done_task(
        &self,
        project_path: &str,
        task_id: &str,
        retry: DoneRetry,
    ) -> Result<DoneRetryOutcome, Failure> {
        let Some(project_id) = self.open_project_at(project_path)? else {
            return Ok(DoneRetryOutcome::NothingToRetry);
        };
        let lanes = self.repos.of(Some(&project_id))?.swimlanes().list()?;
        let done = Some(OrUnknown::Known(SwimlaneRole::Done));
        let Some(done_lane) = lanes.into_iter().find(|lane| lane.role == done) else {
            return Ok(DoneRetryOutcome::NothingToRetry);
        };
        let rows = self.repos.rows(&project_id);
        let _lock = self.locks.lock(task_id).await;
        let task = with_tasks(&rows, |tasks| tasks.get_by_id(task_id))?;
        let Some(task) = task.filter(|task| {
            given(task.worktree_path.as_deref()).is_some() && task.swimlane_id == done_lane.id
        }) else {
            return Ok(DoneRetryOutcome::NothingToRetry);
        };
        let deletion = WorktreeDeletion {
            caller: Some(retry.caller),
            reap_left_running: retry.reap_left_running
                || self
                    .is_reported_process_in_worktree(project_path, task_id)
                    .await,
            stayed_for_ms: retry.stayed_for_ms,
        };
        let removing = self.delete_task_worktree(&task, &rows, Some(project_path), deletion);
        Ok(if removing.await? {
            DoneRetryOutcome::Removed
        } else {
            DoneRetryOutcome::Failed
        })
    }

    /// `reportedProcessStillInWorktree`
    async fn is_reported_process_in_worktree(&self, project_path: &str, task_id: &str) -> bool {
        let left = self.leftovers.left_in_worktree(project_path, task_id);
        if left.is_empty() {
            return false;
        }
        let answers = self.sessions.check_reported_processes(left).await;
        answers.contains(&Some(true))
    }

    /// `scheduleDoneWorktreeRemovalRetry`: takes the place of an earlier schedule for the same task. `steps` is
    /// [`DONE_REMOVAL_RETRY_SCHEDULE`] in the app.
    pub fn schedule_done_worktree_removal_retry(
        &self,
        project_path: Option<&str>,
        task_id: &str,
        steps: &[Duration],
        reap_left_running: bool,
    ) {
        let Some(project_path) = given(project_path).filter(|_| !steps.is_empty()) else {
            return;
        };
        let key = (project_path.to_owned(), task_id.to_owned());
        let schedule = Rc::new(Schedule {
            cleanup: self.clone(),
            key: key.clone(),
            steps: steps.to_vec(),
            reap_left_running,
            failed_at: self.timers.now_ms(),
            timer: Cell::new(None),
        });
        let earlier = self.retries.0.borrow_mut().insert(key, schedule.clone());
        if let Some(timer) = earlier.and_then(|earlier| earlier.timer.take()) {
            self.timers.clear(timer);
        }
        schedule.arm(0);
    }
}

impl Schedule {
    fn is_current(self: &Rc<Self>) -> bool {
        let schedules = self.cleanup.retries.0.borrow();
        schedules
            .get(&self.key)
            .is_some_and(|current| Rc::ptr_eq(current, self))
    }

    fn end(self: &Rc<Self>) {
        if self.is_current() {
            self.cleanup.retries.0.borrow_mut().remove(&self.key);
        }
    }

    fn arm(self: &Rc<Self>, step: usize) {
        let Some(after) = self.steps.get(step) else {
            return;
        };
        let due = self.failed_at + after.as_millis() as f64 - self.cleanup.timers.now_ms();
        let schedule = self.clone();
        let timer = self
            .cleanup
            .timers
            .after(Duration::from_millis(due.max(0.0) as u64), move || {
                schedule.fire(step)
            });
        self.timer.set(Some(timer));
    }

    fn fire(self: Rc<Self>, step: usize) {
        self.timer.set(None);
        if self.cleanup.app.is_shutting_down() {
            self.end();
            return;
        }
        let is_last = step + 1 == self.steps.len();
        let retry = DoneRetry {
            caller: if is_last {
                WorktreeRemovalCaller::DoneRetryFinal
            } else {
                WorktreeRemovalCaller::DoneRetryDelayed
            },
            reap_left_running: step == 0 && self.reap_left_running,
            stayed_for_ms: Some((self.cleanup.timers.now_ms() - self.failed_at) as i64),
        };
        let background = self.cleanup.background.clone();
        detach(&*background, async move {
            let (project_path, task_id) = (&self.key.0, &self.key.1);
            let attempt =
                self.cleanup
                    .attempt_done_worktree_removal(Some(project_path), task_id, retry);
            let outcome = attempt.await;
            if outcome == DoneRetryOutcome::Removed {
                tracing::info!(
                    "[TASK_MOVE] Deleted worktree for task {} on retry {} after the Done move",
                    short(task_id),
                    step + 1
                );
                self.end();
            } else if self.is_current() {
                if is_last || outcome == DoneRetryOutcome::NothingToRetry {
                    self.end();
                } else {
                    self.arm(step + 1);
                }
            }
        });
    }
}

impl fmt::Debug for DoneRemovalRetries {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DoneRemovalRetries")
            .finish_non_exhaustive()
    }
}
