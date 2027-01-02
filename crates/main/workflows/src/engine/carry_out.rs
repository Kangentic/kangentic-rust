//! What the engine does with what a pass found.

use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use futures_util::future::poll_fn;
use indexmap::IndexSet;
use kangentic_activity_tracking::TimerId;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{SwimlaneRole, Task, WorkflowReopenedTask, WorkflowState};

use super::WorkflowEngine;
use super::evaluate::Pass;
use crate::engine::engine_app::{CoreIntent, CoreLink, StartIntent, TaskKey};
use crate::error::{Result, WorkflowError};
use crate::recovery::StepPlace;
use crate::service::first_eight;
use crate::service::home::given;
use crate::turn::turn_app::TaskMove;
use crate::workflows::Workflows;

/// How long after each failure a start is tried again. The last one repeats.
const RETRY_DELAYS: [Duration; 4] = [
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(300),
];
/// How long a start keeps failing before the task counts as stalled.
const START_STALL_NOTICE_MS: f64 = 30.0 * 60_000.0;

pub(super) struct FailedStart {
    pub(super) workflow_id: String,
    pub(super) attempts: usize,
    /// In milliseconds since 1970.
    pub(super) retry_at: f64,
    pub(super) timer: Option<TimerId>,
    reason: String,
    first_failed_at: f64,
    is_stall_noticed: bool,
}

#[derive(Default)]
pub(super) struct FailedResume {
    attempts: usize,
    pub(super) timer: Option<TimerId>,
}

fn retry_delay(attempts: usize) -> Duration {
    RETRY_DELAYS[attempts.clamp(1, RETRY_DELAYS.len()) - 1]
}

/// What comes after an `await` in the original comes after the rest of the pass, even when there was nothing to
/// wait for.
async fn after_the_pass() {
    let mut is_waiting = true;
    poll_fn(|context| {
        if std::mem::take(&mut is_waiting) {
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        Poll::Ready(())
    })
    .await;
}

impl WorkflowEngine {
    pub(super) fn carry_out(&self, workflows: &Rc<Workflows>, intent: &CoreIntent, pass: &Pass) {
        match intent {
            CoreIntent::DropLinks {
                workflow_id,
                home_project_id,
                links,
            } => self.drop_links(workflows, home_project_id, workflow_id, links),
            CoreIntent::ResumeReopened {
                workflow_id,
                home_project_id,
                task_ids,
                waited_on,
            } => self.resume_reopened(workflows, home_project_id, workflow_id, task_ids, waited_on),
            CoreIntent::Complete {
                workflow_id,
                home_project_id,
            } => {
                let task_count = pass.task_counts.get(workflow_id).copied().unwrap_or(0);
                if let Err(error) = complete(workflows, home_project_id, workflow_id, task_count) {
                    tracing::error!(
                        "[WORKFLOW] Could not complete workflow {}: {error}",
                        first_eight(workflow_id)
                    );
                    workflows.report(&error, "complete");
                }
            }
            CoreIntent::Start(start) => {
                let title = pass.titles.get(&start.workflow_id);
                let title = title.map_or("its workflow", String::as_str);
                self.start(workflows, start.clone(), title.to_owned());
            }
        }
    }

    fn drop_links(
        &self,
        workflows: &Workflows,
        home_project_id: &str,
        workflow_id: &str,
        links: &[CoreLink],
    ) {
        let mut blocked_project_ids: IndexSet<&str> = IndexSet::new();
        let mut dropped = 0;
        let mut drop_all = || -> Result<()> {
            let database = workflows.database(home_project_id)?;
            let repository = workflows.links_in(&database);
            for link in links {
                if repository.delete(&link.blocker_task_id, &link.blocked_task_id)? {
                    dropped += 1;
                    blocked_project_ids.insert(&link.blocked_project_id);
                }
            }
            Ok(())
        };
        match drop_all() {
            Ok(()) => {
                self.failed_drops.borrow_mut().remove(workflow_id);
            }
            Err(error) => {
                if self
                    .failed_drops
                    .borrow_mut()
                    .insert(workflow_id.to_owned())
                {
                    tracing::error!(
                        "[WORKFLOW] Could not drop the links to removed tasks of workflow {}: {error}",
                        first_eight(workflow_id)
                    );
                    workflows.report(&error, "drop_links");
                }
            }
        }
        if dropped == 0 {
            return;
        }
        let what = if dropped == 1 { "link" } else { "links" };
        tracing::info!(
            "[WORKFLOW] Dropped {dropped} {what} to removed tasks of workflow {}",
            first_eight(workflow_id)
        );
        for project_id in blocked_project_ids {
            workflows.announce_board_change(project_id);
        }
        workflows.notify_changed(home_project_id, workflow_id);
    }

    fn start(&self, workflows: &Rc<Workflows>, start: StartIntent, workflow_title: String) {
        let key = TaskKey {
            project_id: start.project_id.clone(),
            task_id: start.task_id.clone(),
        };
        self.in_flight.borrow_mut().insert(key.clone());
        if start.takes_slot {
            self.in_flight_slots.borrow_mut().insert(key.clone());
        }
        let Some(engine) = self.this.upgrade() else {
            return;
        };
        let owner = workflows.clone();
        workflows.detach(async move {
            let started = start_task(&owner, &start, &workflow_title).await;
            after_the_pass().await;
            match started {
                Ok(()) => engine.forget_failed_start(&key),
                Err(error) => engine.record_failed_start(&owner, &key, &start, &error),
            }
            engine.in_flight.borrow_mut().remove(&key);
            engine.in_flight_slots.borrow_mut().remove(&key);
            engine.wake();
        });
    }

    pub(super) fn forget_failed_start(&self, key: &TaskKey) {
        let failure = self.failed_starts.borrow_mut().shift_remove(key);
        self.clear(failure.and_then(|failure| failure.timer));
    }

    /// `recordFailedStart`. The user hears of the first failure, and of each one with another reason. As in the
    /// original, a start that fails after the engine stopped still sets its timer.
    fn record_failed_start(
        &self,
        workflows: &Workflows,
        key: &TaskKey,
        start: &StartIntent,
        error: &WorkflowError,
    ) {
        // A new failure keeps its place among the others.
        let previous = {
            let mut starts = self.failed_starts.borrow_mut();
            starts.get_mut(key).map(|failure| {
                let timer = failure.timer.take();
                let kept = (
                    failure.attempts,
                    failure.first_failed_at,
                    failure.is_stall_noticed,
                );
                (timer, kept, failure.reason.clone())
            })
        };
        let (timer, kept, previous_reason) = previous
            .map_or((None, None, None), |(timer, kept, reason)| {
                (timer, Some(kept), Some(reason))
            });
        self.clear(timer);
        let now = self.timers.now_ms();
        let (attempts, first_failed_at, was_noticed) = kept.unwrap_or((0, now, false));
        let attempts = attempts + 1;
        let delay = retry_delay(attempts);
        let reason = error.to_string();
        let is_stalled = !was_noticed && now - first_failed_at >= START_STALL_NOTICE_MS;
        let (this, failed) = (self.this.clone(), key.clone());
        let timer = self.timers.after(delay, move || {
            let Some(engine) = this.upgrade() else { return };
            if let Some(failure) = engine.failed_starts.borrow_mut().get_mut(&failed) {
                failure.timer = None;
                failure.retry_at = engine.timers.now_ms();
            }
            engine.wake();
        });
        let failure = FailedStart {
            workflow_id: start.workflow_id.clone(),
            attempts,
            retry_at: now + delay.as_secs_f64() * 1000.0,
            timer: Some(timer),
            reason: reason.clone(),
            first_failed_at,
            is_stall_noticed: was_noticed || is_stalled,
        };
        self.failed_starts.borrow_mut().insert(key.clone(), failure);
        tracing::error!(
            "[WORKFLOW] Start of task {} failed (attempt {attempts}, retrying in {}s): {error}",
            first_eight(&start.task_id),
            delay.as_secs()
        );
        if previous_reason.as_ref() != Some(&reason) {
            show_failed_start(workflows, start, error);
        }
        if attempts == 1 {
            workflows.report(error, "start");
        }
        if is_stalled {
            announce_stalled_start(workflows, start, &reason);
        }
    }

    /// `resumeReopened`
    fn resume_reopened(
        &self,
        workflows: &Rc<Workflows>,
        home_project_id: &str,
        workflow_id: &str,
        task_ids: &[String],
        waited_on: &[WorkflowReopenedTask],
    ) {
        if self.reopen_resumes.borrow().contains(workflow_id) {
            return;
        }
        if task_ids.is_empty() {
            match workflows.forget_reopen_wait(home_project_id, workflow_id) {
                Ok(()) => tracing::info!(
                    "[WORKFLOW] No reopened task of {} is still in it; it stays paused",
                    first_eight(workflow_id)
                ),
                Err(error) => workflows.report(&error, "reopen_forget"),
            }
            return;
        }
        self.reopen_resumes
            .borrow_mut()
            .insert(workflow_id.to_owned());
        let Some(engine) = self.this.upgrade() else {
            return;
        };
        let owner = workflows.clone();
        let (home_project_id, workflow_id) = (home_project_id.to_owned(), workflow_id.to_owned());
        let (task_ids, waited_on) = (task_ids.to_vec(), waited_on.to_vec());
        workflows.detach(async move {
            let resumed = owner
                .resume_after_reopen(&home_project_id, &workflow_id, &task_ids, &waited_on)
                .await;
            after_the_pass().await;
            match resumed {
                Ok(()) => {
                    engine.failed_resumes.borrow_mut().remove(&workflow_id);
                    engine.reopen_resumes.borrow_mut().remove(&workflow_id);
                    engine.wake();
                }
                Err(error) => {
                    owner.report(&error, "reopen_resume");
                    engine.record_failed_resume(&workflow_id, &error);
                }
            }
        });
    }

    /// `recordFailedReopenResume`
    fn record_failed_resume(&self, workflow_id: &str, error: &WorkflowError) {
        let attempts = {
            let mut resumes = self.failed_resumes.borrow_mut();
            let failure = resumes.entry(workflow_id.to_owned()).or_default();
            failure.attempts += 1;
            failure.attempts
        };
        let delay = retry_delay(attempts);
        tracing::error!(
            "[WORKFLOW] Could not resume workflow {} after its reopened tasks (attempt {attempts}, retrying in {}s): {error}",
            first_eight(workflow_id),
            delay.as_secs()
        );
        let (this, failed) = (self.this.clone(), workflow_id.to_owned());
        let timer = self.timers.after(delay, move || {
            let Some(engine) = this.upgrade() else { return };
            if let Some(failure) = engine.failed_resumes.borrow_mut().get_mut(&failed) {
                failure.timer = None;
            }
            engine.reopen_resumes.borrow_mut().remove(&failed);
            engine.wake();
        });
        if let Some(failure) = self.failed_resumes.borrow_mut().get_mut(workflow_id) {
            failure.timer = Some(timer);
        }
    }
}

fn complete(
    workflows: &Rc<Workflows>,
    home_project_id: &str,
    workflow_id: &str,
    task_count: usize,
) -> Result<()> {
    let database = workflows.database(home_project_id)?;
    workflows
        .workflows_in(&database)
        .set_state(workflow_id, WorkflowState::Done, None)?;
    let (owner, ended) = (workflows.clone(), workflow_id.to_owned());
    workflows.detach(async move { owner.end_agent(&ended).await });
    workflows.announce_complete(home_project_id, workflow_id, task_count)?;
    workflows.notify_changed(home_project_id, workflow_id);
    Ok(())
}

/// `startTask`. A task that moved on since the pass is left alone, and so is one whose workflow stopped.
async fn start_task(
    workflows: &Workflows,
    start: &StartIntent,
    workflow_title: &str,
) -> Result<()> {
    if !can_still_start(workflows, start)? {
        return Ok(());
    }
    let project = workflows.app.projects.get(&start.project_id)?;
    let project_path = project.map(|project| project.path);
    if let Some(path) = given(project_path.as_ref()) {
        workflows.app.fetches.forget_recent(path);
    }
    let reason = format!("Started by {workflow_title}");
    let task_move = TaskMove {
        project_id: &start.project_id,
        project_path: project_path.as_deref(),
        task_id: &start.task_id,
        to_swimlane_id: &start.to_swimlane_id,
        origin: WorkflowMoveOrigin::Workflow,
        reason: &reason,
        from_turn_end_group: false,
        sent_back_in: None,
    };
    let moved = workflows.app.moves.move_task(task_move).await;
    // A pause stops the starts under way, and that is no failure.
    if moved.is_err() && is_in_state(workflows, start, WorkflowState::Paused)? {
        tracing::info!(
            "[WORKFLOW] Start of task {} stopped: its workflow was paused",
            first_eight(&start.task_id)
        );
        return Ok(());
    }
    moved
}

/// Whether it waits in To Do in its workflow, which runs. One that moved to another board since the pass read it is
/// started there by the next pass.
fn can_still_start(workflows: &Workflows, start: &StartIntent) -> Result<bool> {
    let database = workflows.database(&start.project_id)?;
    let Some(task) = workflows.tasks_in(&database).get_by_id(&start.task_id)? else {
        return Ok(false);
    };
    if task.workflow_id.as_ref() != Some(&start.workflow_id)
        || given(task.archived_at.as_ref()).is_some()
    {
        return Ok(false);
    }
    let columns = workflows.columns_in(&database);
    let Some(from) = columns.get_by_id(&task.swimlane_id)? else {
        return Ok(false);
    };
    let to = columns.get_by_id(&start.to_swimlane_id)?;
    let is_on_its_board = to.is_some_and(|to| to.board_id == from.board_id);
    if !is_on_its_board || from.role.is_none_or(|role| role != SwimlaneRole::Todo) {
        return Ok(false);
    }
    is_in_state(workflows, start, WorkflowState::Running)
}

fn is_in_state(workflows: &Workflows, start: &StartIntent, state: WorkflowState) -> Result<bool> {
    let home = workflows.database(&start.home_project_id)?;
    let workflow = workflows
        .workflows_in(&home)
        .get_by_id(&start.workflow_id)?;
    Ok(workflow.is_some_and(|workflow| workflow.state == state))
}

/// The task of a start that failed. `None` when it or its project is gone.
fn task_of(workflows: &Workflows, start: &StartIntent) -> Result<Option<Task>> {
    match workflows.existing_database(&start.project_id)? {
        Some(database) => Ok(workflows.tasks_in(&database).get_by_id(&start.task_id)?),
        None => Ok(None),
    }
}

/// `toastFailedStart`
fn show_failed_start(workflows: &Workflows, start: &StartIntent, error: &WorkflowError) {
    let show = || -> Result<()> {
        match task_of(workflows, start)? {
            Some(task) => workflows
                .app
                .task_starts
                .start_blocked(&start.project_id, &task, error),
            None => Ok(()),
        }
    };
    if let Err(error) = show() {
        workflows.report(&error, "start_failure_notice");
        tracing::warn!("[WORKFLOW] Could not report a failed start: {error}");
    }
}

/// `announceStalledStart`
fn announce_stalled_start(workflows: &Workflows, start: &StartIntent, reason: &str) {
    match task_of(workflows, start) {
        Ok(Some(task)) => {
            let place = StepPlace {
                project_id: start.project_id.clone(),
                task_id: start.task_id.clone(),
                column_id: task.swimlane_id,
                workflow_id: start.workflow_id.clone(),
            };
            workflows.announce_stall(&place, &format!("it could not start: {reason}"), 0);
        }
        Ok(None) => {}
        Err(error) => {
            workflows.report(&error, "start_failure_notice");
            tracing::warn!("[WORKFLOW] Could not report a start that keeps failing: {error}");
        }
    }
}
