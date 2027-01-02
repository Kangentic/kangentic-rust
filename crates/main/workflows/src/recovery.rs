//! Gets a task going again whose agent stopped before its step was done, and tells the user when that does not
//! work: `workflow-recovery.ts`. What it keeps for each task is in [`crate::recovery::recovery_state`].

pub(super) mod catch_up;
pub(super) mod hang_check;
pub(super) mod nudge;
pub(super) mod paused_tasks;
pub(super) mod recovery_state;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::join_all;
use jiff::tz::TimeZone;
use kangentic_activity_tracking::HOLDER_EXPIRY_GRACE_MS;
use kangentic_activity_tracking::local_time::parse_date;
use kangentic_db_repositories::{TaskMoveRepository, WorkflowTask as StepTask};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ActivityState, AutomationRunStatus, HostMemorySample, Number, SessionResumer, SessionStatus,
    Swimlane, Task, WorkflowStalledEvent,
};
use rusqlite::Connection;
use tokio_util::sync::CancellationToken;

use crate::engine::memory_gate::{GateHold, GateMemoryReading};
use crate::error::Result;
use crate::recovery::nudge::{
    LandedSibling, NUDGE_SHELLS_NAMED, NudgeInput, OpenShellFact, nudge_message,
};
use crate::recovery::recovery_state::{
    HeldMove, HeldMoveKind, PendingNudge, RecoveryEntry, RecoveryVerdict, SharedRecovery,
    WORKING_WAIT_MS, WorkflowStepVerdict,
};
use crate::service::first_eight;
use crate::service::home::{given, is_archived};
use crate::turn::step::{StepInput, StepOutcome, WorkflowStepResult, task_base_branch};
use crate::turn::step_condition::role_of;
use crate::turn::turn_app::{
    EndedTaskTurn, MovedMessage, Nudge, PhoneTaskNotice, TaskNotice, TaskNoticeKind,
    UndeliveredNudge, UnreadReply,
};
use crate::workflows::Workflows;

const MINUTE_MS: f64 = 60_000.0;
/// How long the agent has before each attempt.
pub const RECOVERY_DELAYS_MS: [f64; 4] = [
    5.0 * MINUTE_MS,
    15.0 * MINUTE_MS,
    30.0 * MINUTE_MS,
    60.0 * MINUTE_MS,
];
const MAX_COUNTED_NUDGES: usize = RECOVERY_DELAYS_MS.len();
/// The time between two attempts once the schedule is through.
pub const OUTAGE_RETRY_MS: f64 = 60.0 * MINUTE_MS;
/// How soon an attempt that was held off looks again.
pub const HOLD_RECHECK_MS: f64 = MINUTE_MS;
const RECOVERY_LIMIT_MS: f64 = 24.0 * 60.0 * MINUTE_MS;
const NUDGE_DELIVERY_TIMEOUT: Duration = Duration::from_secs(120);
/// How long after a key press the user counts as being there.
pub const PRESENCE_WINDOW_MS: f64 = 5.0 * MINUTE_MS;
const OPEN_CALL_NOTICE_MS: f64 = 10.0 * MINUTE_MS;
const SETTLED_PASTE_QUIET_GIVE_UP_MS: f64 = 10_000.0;
const RESTART_RECOVERY_DETAIL: &str =
    "Kangentic started this agent again after a restart, so its recovery starts over.";

/// A task in the column where its step runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPlace {
    pub project_id: String,
    pub task_id: String,
    pub column_id: String,
    pub workflow_id: String,
}

impl StepPlace {
    pub(crate) fn as_row(&self) -> StepTask<'_> {
        StepTask {
            task_id: &self.task_id,
            swimlane_id: &self.column_id,
            workflow_id: &self.workflow_id,
        }
    }
}

/// A task to help, and the session of its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryTarget {
    pub place: StepPlace,
    pub session_id: String,
}

/// Runs an attempt for a task: its project, itself and its session.
pub type AttemptRunner = Rc<dyn Fn(&str, &str, &str)>;

/// A move that a row of the column asked for while background work held the turn.
#[derive(Debug, Clone, PartialEq)]
pub struct RowMove {
    pub row_id: String,
    pub target_name: Option<String>,
    pub work_serial: f64,
}

struct AttemptSubject {
    task: Task,
    column: Swimlane,
}

pub(crate) fn date_ms(text: &str) -> f64 {
    parse_date(text, &TimeZone::system())
}

fn iso_of(milliseconds: f64) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a date in whole milliseconds"
    )]
    let time = jiff::Timestamp::from_millisecond(milliseconds as i64);
    js::to_iso_string(time.unwrap_or_default())
}

/// `workflowTaskGateKey`
pub(crate) fn gate_key(task_id: &str) -> String {
    format!("task:{task_id}")
}

fn count_of(number: Number) -> usize {
    number
        .as_i64()
        .and_then(|number| usize::try_from(number).ok())
        .unwrap_or_default()
}

fn next_delay(entry: &RecoveryEntry) -> f64 {
    delay_of(entry.attempt_index)
}

fn delay_of(attempt_index: usize) -> f64 {
    let delay = RECOVERY_DELAYS_MS.get(attempt_index);
    delay.copied().unwrap_or(OUTAGE_RETRY_MS)
}

fn attempt_label(entry: &RecoveryEntry) -> String {
    let number = entry.attempt_index + 1;
    if number <= RECOVERY_DELAYS_MS.len() {
        format!("Recovery {number} of {}", RECOVERY_DELAYS_MS.len())
    } else {
        format!("Recovery {number}")
    }
}

fn target_of(entry: &SharedRecovery) -> RecoveryTarget {
    let entry = entry.borrow();
    RecoveryTarget {
        place: StepPlace {
            project_id: entry.project_id.clone(),
            task_id: entry.task_id.clone(),
            column_id: entry.column_id.clone(),
            workflow_id: entry.workflow_id.clone(),
        },
        session_id: entry.session_id.clone(),
    }
}

fn take_verdict(entry: &SharedRecovery, result: &WorkflowStepResult) -> RecoveryVerdict {
    let verdict = RecoveryVerdict {
        work_serial: result.work_serial,
        verdict: result.verdict,
        reason: result.reason.clone(),
        blockers: result.blockers.clone(),
        final_line: result.final_line.clone(),
    };
    let mut entry = entry.borrow_mut();
    entry.verdict = Some(verdict.clone());
    entry.hold_until = None;
    verdict
}

fn bind_session(entry: &SharedRecovery, session_id: &str) {
    let mut entry = entry.borrow_mut();
    if entry.session_id == session_id {
        return;
    }
    session_id.clone_into(&mut entry.session_id);
    entry.verdict = None;
    entry.pending_nudge = None;
    entry.last_turn_from_nudge = false;
}

fn stall_reason(entry: &RecoveryEntry) -> String {
    let verdict = entry.verdict.as_ref();
    let reason = verdict
        .and_then(|verdict| verdict.reason.as_deref())
        .map(js::trim)
        .filter(|reason| !reason.is_empty());
    if verdict.is_some_and(|verdict| verdict.verdict == WorkflowStepVerdict::CheckFailed) {
        let why = reason
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default();
        return format!("the step check could not run{why}.");
    }
    reason
        .unwrap_or("the agent stopped before its step was done.")
        .to_owned()
}

impl Workflows {
    /// `setRecoveryAttemptRunner`: who runs an attempt when its time comes, with
    /// [`run_recovery_attempt`](Self::run_recovery_attempt).
    pub fn set_attempt_runner(&self, runner: Option<AttemptRunner>) {
        *self.attempt_runner.borrow_mut() = runner;
    }

    /// `workflowMemoryGate.onSample`
    pub fn note_memory_sample(&self, sample: &HostMemorySample) {
        let now = self.app.timers.now_ms();
        self.memory_gate.borrow_mut().on_sample(sample, now);
    }

    /// `workflowMemoryGate.reading()`
    #[must_use]
    pub fn memory_reading(&self) -> GateMemoryReading {
        self.memory_gate.borrow().reading(self.app.timers.now_ms())
    }

    /// `noteWorkflowSessionActivity`
    pub fn note_session_activity(&self, session_id: &str, activity: ActivityState) {
        if activity == ActivityState::Thinking {
            self.memory_gate.borrow_mut().note_thinking(session_id);
        }
    }

    /// `afterWorkflowStep`: takes the verdict on a turn, and plans what comes next for a task that stopped.
    /// `turn_started_at` is `None` when the turn's start is not known.
    pub fn after_step(
        &self,
        target: &RecoveryTarget,
        result: &WorkflowStepResult,
        turn_started_at: Option<f64>,
        resumed_by: Option<SessionResumer>,
    ) {
        if let Err(error) = self.handle_verdict(target, result, turn_started_at, resumed_by) {
            self.report(&error, "recovery_verdict");
            tracing::error!(
                "[WORKFLOW] Recovery could not take task {}'s step verdict: {error}",
                first_eight(&target.place.task_id)
            );
        }
    }

    fn handle_verdict(
        &self,
        target: &RecoveryTarget,
        result: &WorkflowStepResult,
        turn_started_at: Option<f64>,
        resumed_by: Option<SessionResumer>,
    ) -> Result<()> {
        use WorkflowStepVerdict as Verdict;

        let task_id = &target.place.task_id;
        let is_parked = !matches!(
            result.verdict,
            Verdict::Done | Verdict::Waiting | Verdict::HumanGate
        );
        let was_restarted = resumed_by == Some(SessionResumer::Recovery);
        if is_parked && was_restarted {
            self.start_recovery_over(&target.place, None, Some(RESTART_RECOVERY_DETAIL));
        } else if is_parked && self.starts_new_recovery(target, turn_started_at)? {
            self.start_recovery_over(&target.place, None, None);
        }
        match result.verdict {
            Verdict::Done => self.recovery().forget(task_id),
            Verdict::Waiting => {
                self.recovery().forget(task_id);
                let reason = result
                    .reason
                    .as_deref()
                    .unwrap_or("the agent asked something.");
                self.notice_waiting(target, reason, result.first_this_visit != Some(false));
            }
            Verdict::HumanGate => {
                self.recovery().forget(task_id);
                if result.first_this_visit == Some(true) {
                    let reason = "no Automation agent can judge this step, so drag the card on when it is done.";
                    self.notice_waiting(target, reason, true);
                }
            }
            Verdict::Working => {
                let entry = self.ensure_entry(target, resumed_by)?;
                take_verdict(&entry, result);
                self.arm_working_wait(&entry);
            }
            Verdict::MoveHeld => {
                let entry = self.ensure_entry(target, resumed_by)?;
                take_verdict(&entry, result);
                let kind = if result.held_no_changes {
                    HeldMoveKind::NoChanges
                } else {
                    HeldMoveKind::Step
                };
                self.hold_move(&entry, target, kind, None, result.held_move_to.clone());
            }
            Verdict::Stopped | Verdict::CheckFailed | Verdict::MoveFailed => {
                let entry = self.ensure_entry(target, resumed_by)?;
                take_verdict(&entry, result);
                entry.borrow_mut().working_wait = false;
                if was_restarted {
                    self.attempt_at_once_after_restart(&entry);
                } else {
                    self.arm_next(&entry);
                }
            }
        }
        Ok(())
    }

    fn attempt_at_once_after_restart(&self, entry: &SharedRecovery) {
        entry.borrow_mut().restarted_at = Some(self.app.timers.now_ms());
        self.arm(entry, 0.0);
    }

    fn arm_working_wait(&self, entry: &SharedRecovery) {
        let now = self.app.timers.now_ms();
        let session_id = entry.borrow().session_id.clone();
        let since = self
            .oldest_open_work_since(&session_id)
            .map_or(now, |since| now.min(since));
        {
            let mut entry = entry.borrow_mut();
            entry.working_wait = true;
            entry.hold_until = None;
        }
        let limit = self.open_work_limit(&session_id).unwrap_or(f64::INFINITY);
        let wait_end = (since + WORKING_WAIT_MS).min(limit);
        self.arm(entry, (wait_end - now).max(0.0));
    }

    /// When the last background command has ended by itself. `None` when not every one does.
    fn open_work_limit(&self, session_id: &str) -> Option<f64> {
        let open = self.app.sessions.open_work(session_id);
        if !open.background_subagents.is_empty() || open.background_shells.is_empty() {
            return None;
        }
        let mut latest = f64::NEG_INFINITY;
        for shell in &open.background_shells {
            latest = latest.max(shell.expires_at?.get());
        }
        Some(latest + HOLDER_EXPIRY_GRACE_MS + HOLD_RECHECK_MS)
    }

    fn oldest_open_work_since(&self, session_id: &str) -> Option<f64> {
        let open = self.app.sessions.open_work(session_id);
        let shells = open.background_shells.iter().map(|shell| shell.since);
        let subagents = open
            .background_subagents
            .iter()
            .map(|subagent| subagent.since);
        shells.chain(subagents).map(Number::get).reduce(f64::min)
    }

    /// `demoteWorkingIfWorkEnded`: a task that waited for its background work has stopped once that has ended.
    fn demote_if_work_ended(&self, entry: &SharedRecovery, session_id: &str) -> bool {
        let is_working = {
            let entry = entry.borrow();
            let verdict = entry.verdict.as_ref();
            verdict.is_some_and(|verdict| verdict.verdict == WorkflowStepVerdict::Working)
        };
        if !is_working || self.oldest_open_work_since(session_id).is_some() {
            return false;
        }
        if let Some(verdict) = &mut entry.borrow_mut().verdict {
            verdict.verdict = WorkflowStepVerdict::Stopped;
        }
        true
    }

    fn hold_move(
        &self,
        entry: &SharedRecovery,
        target: &RecoveryTarget,
        kind: HeldMoveKind,
        row_id: Option<String>,
        target_name: Option<String>,
    ) {
        let held = HeldMove {
            column_id: target.place.column_id.clone(),
            session_id: target.session_id.clone(),
            kind,
            row_id,
            target_name,
        };
        self.recovery().set_held_move(&target.place.task_id, held);
        {
            let mut entry = entry.borrow_mut();
            entry.working_wait = false;
            entry.hold_until = None;
        }
        self.arm(entry, 0.0);
    }

    /// `holdRowMoveForBackgroundWork`: keeps a row's move until the agent's background work has ended.
    pub fn hold_row_move(&self, target: &RecoveryTarget, row_move: RowMove) {
        let hold = || -> Result<()> {
            let entry = self.ensure_entry(target, None)?;
            entry.borrow_mut().verdict = Some(RecoveryVerdict {
                work_serial: row_move.work_serial,
                verdict: WorkflowStepVerdict::MoveHeld,
                reason: None,
                blockers: Vec::new(),
                final_line: None,
            });
            self.hold_move(
                &entry,
                target,
                HeldMoveKind::Row,
                Some(row_move.row_id),
                row_move.target_name,
            );
            Ok(())
        };
        if let Err(error) = hold() {
            self.report(&error, "recovery_hold_move");
            tracing::error!(
                "[WORKFLOW] Could not hold task {}'s move: {error}",
                first_eight(&target.place.task_id)
            );
        }
    }

    /// `repeatsWorkingVerdict`: the task waits for its background work, and the agent ended on the same line.
    #[must_use]
    pub fn repeats_working_verdict(
        &self,
        task_id: &str,
        column_id: &str,
        final_line: Option<&str>,
    ) -> bool {
        let (Some(entry), Some(final_line)) = (self.recovery().entry(task_id), final_line) else {
            return false;
        };
        let entry = entry.borrow();
        entry.column_id == column_id
            && entry.verdict.as_ref().is_some_and(|verdict| {
                verdict.verdict == WorkflowStepVerdict::Working
                    && verdict.final_line.as_deref() == Some(final_line)
            })
    }

    /// `noteHeldTurnDrained`: the background work of a turn that was judged has ended.
    pub fn note_held_turn_drained(&self, target: &RecoveryTarget) {
        let Some(entry) = self.recovery().entry(&target.place.task_id) else {
            return;
        };
        let is_ours = {
            let entry = entry.borrow();
            !entry.in_flight && entry.column_id == target.place.column_id
        };
        if is_ours && self.demote_if_work_ended(&entry, &target.session_id) {
            entry.borrow_mut().working_wait = false;
            self.arm_next(&entry);
        }
    }

    /// A stop on a turn that recovery did not start begins a recovery of its own, once the last one gave up.
    fn starts_new_recovery(
        &self,
        target: &RecoveryTarget,
        turn_started_at: Option<f64>,
    ) -> Result<bool> {
        let Some(turn_started_at) = turn_started_at else {
            return Ok(false);
        };
        let entry = self.recovery().entry(&target.place.task_id);
        if entry
            .as_ref()
            .is_some_and(|entry| entry.borrow().last_turn_from_nudge)
        {
            return Ok(false);
        }
        let database = self.database(&target.place.project_id)?;
        let since = self.recovery_since(&database, &target.place)?;
        let history = self.runs_in(&database).workflow_recovery_since(
            &target.place.task_id,
            &target.place.column_id,
            since.as_deref(),
        )?;
        let Some(stall) = history.last_stall else {
            return Ok(false);
        };
        if date_ms(&stall.at) >= turn_started_at {
            return Ok(false);
        }
        Ok(entry.is_some() || count_of(history.counted_nudges) == 0)
    }

    /// `startWorkflowRecoveryOver`: what was tried so far does not count any more. `after` is the moment it
    /// starts over, in milliseconds, when that is not now.
    pub fn start_recovery_over(&self, place: &StepPlace, after: Option<f64>, detail: Option<&str>) {
        self.recovery().forget(&place.task_id);
        let at = after.map(iso_of);
        let record = || -> Result<()> {
            let database = self.database(&place.project_id)?;
            let runs = self.runs_in(&database);
            Ok(runs.record_workflow_recovery_start(place.as_row(), at.as_deref(), detail)?)
        };
        if let Err(error) = record() {
            self.report(&error, "recovery_record");
            tracing::warn!("[WORKFLOW] Could not record a new recovery: {error}");
        }
    }

    fn recovery_since(&self, database: &Connection, place: &StepPlace) -> Result<Option<String>> {
        let (task_id, column_id) = (&place.task_id, &place.column_id);
        let visit = TaskMoveRepository::new(database).visit_started_at(task_id, column_id)?;
        let runs = self.runs_in(database);
        let boundary =
            runs.latest_workflow_recovery_boundary_at(task_id, column_id, visit.as_deref())?;
        // The later of the two. The texts are ISO dates, which sort as their moments do.
        Ok(boundary.max(visit))
    }

    fn is_waiting_on_user(
        &self,
        database: &Connection,
        task_id: &str,
        column_id: &str,
    ) -> Result<bool> {
        let since = TaskMoveRepository::new(database).visit_started_at(task_id, column_id)?;
        let runs = self.runs_in(database);
        Ok(runs.is_waiting_on_user(task_id, column_id, since.as_deref())?)
    }

    /// `resumeWorkflowRecovery`: goes on with the recovery of a task whose session is back.
    pub fn resume_recovery(&self, target: &RecoveryTarget, resumed_by: Option<SessionResumer>) {
        let resume = || -> Result<()> {
            let place = &target.place;
            let database = self.database(&place.project_id)?;
            if self.is_waiting_on_user(&database, &place.task_id, &place.column_id)? {
                return Ok(());
            }
            if resumed_by == Some(SessionResumer::Recovery) {
                self.start_recovery_over(place, None, Some(RESTART_RECOVERY_DETAIL));
                self.attempt_at_once_after_restart(&self.ensure_entry(target, None)?);
                return Ok(());
            }
            let entry = self.ensure_entry(target, resumed_by)?;
            let is_busy = {
                let entry = entry.borrow();
                entry.in_flight || entry.timer.is_some()
            };
            if !is_busy {
                self.arm_next(&entry);
            }
            Ok(())
        };
        if let Err(error) = resume() {
            self.report(&error, "recovery_resume");
            tracing::error!(
                "[WORKFLOW] Could not resume task {}'s recovery: {error}",
                first_eight(&target.place.task_id)
            );
        }
    }

    /// `armWorkflowRecoveryOnIdle`: an agent that goes idle with no turn end to judge is helped too.
    pub fn arm_recovery_on_idle(&self, session_id: &str) {
        if let Err(error) = self.try_arm_on_idle(session_id) {
            self.report(&error, "recovery_arm");
            tracing::warn!(
                "[WORKFLOW] Could not arm recovery for session {}: {error}",
                first_eight(session_id)
            );
        }
    }

    fn try_arm_on_idle(&self, session_id: &str) -> Result<()> {
        let sessions = &self.app.sessions;
        let is_planned = self
            .recovery()
            .entry_for_session(session_id)
            .is_some_and(|entry| {
                let entry = entry.borrow();
                entry.timer.is_some() || entry.in_flight
            });
        if is_planned || sessions.is_in_own_call(session_id) {
            return Ok(());
        }
        let Some(session) = sessions.get(session_id) else {
            return Ok(());
        };
        if session.transient == Some(true)
            || given(session.workflow_id.as_ref().and_then(Option::as_ref)).is_some()
        {
            return Ok(());
        }
        let project_id = &session.project_id;
        // The original keeps quiet about a project whose database does not open.
        let Ok(database) = self.database(project_id) else {
            return Ok(());
        };
        let Some(task) = self.tasks_in(&database).get_by_id(&session.task_id)? else {
            return Ok(());
        };
        let Some(workflow_id) = given(task.workflow_id.as_ref()) else {
            return Ok(());
        };
        if is_archived(&task) || task.session_id.as_deref() != Some(session_id) {
            return Ok(());
        }
        let Some(column) = self.columns_in(&database).get_by_id(&task.swimlane_id)? else {
            return Ok(());
        };
        if role_of(&column).is_some()
            || !self.step_applies(&task, project_id)
            || self.is_waiting_on_user(&database, &task.id, &column.id)?
        {
            return Ok(());
        }
        let target = RecoveryTarget {
            place: StepPlace {
                project_id: project_id.clone(),
                task_id: task.id.clone(),
                column_id: column.id.clone(),
                workflow_id: workflow_id.to_owned(),
            },
            session_id: session_id.to_owned(),
        };
        let entry = self.ensure_entry(&target, None)?;
        let serial = sessions.current_work_serial(session_id);
        let was_judged = {
            let entry = entry.borrow();
            let judged = entry.verdict.as_ref().map(|verdict| verdict.work_serial);
            judged.is_some() && judged == serial && entry.timer.is_none()
        };
        if !was_judged {
            self.arm_next(&entry);
        }
        Ok(())
    }

    fn arm_next(&self, entry: &SharedRecovery) {
        if !self.notice_and_stop_if_spent(entry) {
            let delay = next_delay(&entry.borrow());
            self.arm(entry, delay);
        }
    }

    fn notice_and_stop_if_spent(&self, entry: &SharedRecovery) -> bool {
        self.credit_limit_hold(entry);
        self.notice_stall_if_due(entry);
        if !self.is_spent(entry) {
            return false;
        }
        self.forget_entry(entry);
        true
    }

    fn is_spent(&self, entry: &SharedRecovery) -> bool {
        let entry = entry.borrow();
        entry.counted_nudges >= MAX_COUNTED_NUDGES
            || self.app.timers.now_ms() - entry.started_at >= RECOVERY_LIMIT_MS
    }

    /// Moves the recovery's start on by the time the agent waited at its usage limit.
    fn credit_limit_hold(&self, entry: &SharedRecovery) {
        let now = self.app.timers.now_ms();
        let mut entry = entry.borrow_mut();
        if let Some(held_at) = entry.limit_held_at.take() {
            entry.started_at += (now - held_at).max(0.0);
        }
    }

    /// Whether the agent waits at its account's usage limit. Then the attempt looks again a minute later, and counts
    /// for nothing: a check is a paid call about a turn that no nudge can finish.
    fn is_held_at_limit(&self, entry: &SharedRecovery, session_id: &str) -> bool {
        self.credit_limit_hold(entry);
        if !self.is_waiting_at_limit(session_id) {
            return false;
        }
        self.arm(entry, HOLD_RECHECK_MS);
        // After `arm`, which takes it away.
        entry.borrow_mut().limit_held_at = Some(self.app.timers.now_ms());
        true
    }

    fn forget_entry(&self, entry: &SharedRecovery) {
        let task_id = entry.borrow().task_id.clone();
        self.recovery().forget(&task_id);
    }

    /// Whether the entry is still the one of its task.
    fn is_current(&self, entry: &SharedRecovery) -> bool {
        let current = self.recovery().entry(&entry.borrow().task_id);
        current.is_some_and(|current| Rc::ptr_eq(&current, entry))
    }

    /// Plans the next attempt, in place of the one that was planned.
    fn arm(&self, entry: &SharedRecovery, delay_ms: f64) {
        self.credit_limit_hold(entry);
        let timers = &self.app.timers;
        let planned = {
            let mut entry = entry.borrow_mut();
            entry.in_flight = false;
            entry.timer.take()
        };
        if let Some(timer) = planned {
            timers.clear(timer);
        }
        let (this, waiting) = (self.this.clone(), entry.clone());
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "Node cuts a delay to whole milliseconds too, and none is below zero"
        )]
        let delay = Duration::from_millis(delay_ms as u64);
        let timer = timers.after(delay, move || {
            waiting.borrow_mut().timer = None;
            if let Some(workflows) = this.upgrade() {
                workflows.request_attempt(&waiting);
            }
        });
        entry.borrow_mut().timer = Some(timer);
    }

    fn request_attempt(&self, entry: &SharedRecovery) {
        if !self.is_current(entry) {
            return;
        }
        let runner = self.attempt_runner.borrow().clone();
        entry.borrow_mut().in_flight = runner.is_some();
        if let Some(runner) = runner {
            let target = target_of(entry);
            runner(
                &target.place.project_id,
                &target.place.task_id,
                &target.session_id,
            );
        }
    }

    /// The entry of a task in this column. A new one starts from what the log of runs says was tried.
    ///
    /// A resume starts the day over and keeps the nudges that count. The log cannot tell a day of attempts from one that the
    /// task sat paused or at its limit, and such a task would be given up with no nudge and no word to the user.
    fn ensure_entry(
        &self,
        target: &RecoveryTarget,
        resumed_by: Option<SessionResumer>,
    ) -> Result<SharedRecovery> {
        let now = self.app.timers.now_ms();
        let RecoveryTarget { place, session_id } = target;
        if let Some(existing) = self.recovery().entry(&place.task_id) {
            let is_same_place = {
                let existing = existing.borrow();
                existing.column_id == place.column_id && existing.project_id == place.project_id
            };
            if is_same_place {
                if resumed_by.is_some() {
                    let mut existing = existing.borrow_mut();
                    existing.started_at = now;
                    existing.limit_held_at = None;
                }
                bind_session(&existing, session_id);
                return Ok(existing);
            }
            self.recovery().forget(&place.task_id);
        }
        let database = self.database(&place.project_id)?;
        let since = self.recovery_since(&database, place)?;
        let history = self.runs_in(&database).workflow_recovery_since(
            &place.task_id,
            &place.column_id,
            since.as_deref(),
        )?;
        let nudges = count_of(history.counted_nudges);
        let stall = history.last_stall.as_ref();
        let entry = Rc::new(RefCell::new(RecoveryEntry {
            project_id: place.project_id.clone(),
            task_id: place.task_id.clone(),
            workflow_id: place.workflow_id.clone(),
            column_id: place.column_id.clone(),
            session_id: session_id.clone(),
            attempt_index: stall
                .map_or_else(|| count_of(history.attempts), |_| RECOVERY_DELAYS_MS.len()),
            counted_nudges: stall.map_or(0, |stall| count_of(stall.counted_nudges)) + nudges,
            counted_since_notice: stall.map_or(0, |_| nudges),
            notice_sent: stall.is_some(),
            started_at: given(history.first_at.as_ref())
                .filter(|_| resumed_by.is_none())
                .map_or(now, date_ms),
            working_wait: false,
            hold_until: None,
            limit_held_at: None,
            verdict: None,
            pending_nudge: None,
            last_turn_from_nudge: false,
            restarted_at: None,
            memory_hold_noted: false,
            siblings_told_through: None,
            timer: None,
            in_flight: false,
        }));
        self.recovery().set_entry(entry.clone());
        Ok(entry)
    }

    /// `noteRecoveryTurnEnded`
    pub fn note_recovery_turn_ended(&self, session_id: &str) {
        if let Some(entry) = self.recovery().entry_for_session(session_id) {
            let mut entry = entry.borrow_mut();
            entry.last_turn_from_nudge = entry.pending_nudge.take().is_some();
        }
    }

    /// `noteRecoveryTurnFailed`: the turn of a nudge failed, so that nudge does not count.
    pub fn note_recovery_turn_failed(&self, session_id: &str) {
        let Some(entry) = self.recovery().entry_for_session(session_id) else {
            return;
        };
        let (project_id, nudge) = {
            let mut entry = entry.borrow_mut();
            let Some(nudge) = entry.pending_nudge.take() else {
                return;
            };
            entry.counted_nudges = entry.counted_nudges.saturating_sub(1);
            entry.counted_since_notice = entry.counted_since_notice.saturating_sub(1);
            (entry.project_id.clone(), nudge)
        };
        let mark = || -> Result<()> {
            let database = self.database(&project_id)?;
            let detail = "Asked the agent to carry on, but its turn failed, so it does not count.";
            let failed = AutomationRunStatus::Failed;
            let runs = self.runs_in(&database);
            Ok(runs.finish(&nudge.row_id, failed, Some(detail), Number::new(1.0))?)
        };
        if let Err(error) = mark() {
            self.report(&error, "recovery_mark_failed");
            tracing::warn!("[WORKFLOW] Could not mark a recovery nudge whose turn failed: {error}");
        }
    }

    /// `runRecoveryAttempt`: judges the agent's last turn again, and asks it to go on when the step is not done.
    /// Cancel it with `signal` and let it end. Dropped half way, it leaves the task marked as being helped, and
    /// no later attempt comes.
    pub async fn run_recovery_attempt(&self, task_id: &str, signal: &CancellationToken) {
        let entry = self.recovery().entry(task_id);
        let Some(entry) = entry.filter(|entry| entry.borrow().timer.is_none()) else {
            return;
        };
        entry.borrow_mut().in_flight = true;
        if let Err(error) = self.attempt(&entry, signal).await {
            self.report(&error, "recovery_attempt");
            tracing::error!(
                "[WORKFLOW] A recovery attempt for task {} failed: {error}",
                first_eight(task_id)
            );
            if self.is_current(&entry) && entry.borrow().timer.is_none() {
                entry.borrow_mut().attempt_index += 1;
                let delay = next_delay(&entry.borrow());
                self.arm(&entry, delay);
            }
        }
        entry.borrow_mut().in_flight = false;
    }

    /// `noteRecoveryAttemptDropped`: the attempt did not run, so it comes again.
    pub fn note_recovery_attempt_dropped(&self, task_id: &str) {
        if let Some(entry) = self.recovery().entry(task_id)
            && entry.borrow().timer.is_none()
        {
            self.arm(&entry, HOLD_RECHECK_MS);
        }
    }

    async fn attempt(&self, entry: &SharedRecovery, signal: &CancellationToken) -> Result<()> {
        // Before the task is read. While it starts on another account it has no session for a moment, and an entry that is
        // dropped then would come back from the log with the whole wait counted.
        let waiting = entry.borrow().session_id.clone();
        if self.is_held_at_limit(entry, &waiting) {
            return Ok(());
        }
        let sessions = &self.app.sessions;
        let subject = self.read_subject(entry)?;
        let Some((subject, session_id)) = subject.and_then(|subject| {
            let session_id = subject.task.session_id.clone()?;
            Some((subject, session_id))
        }) else {
            self.forget_entry(entry);
            return Ok(());
        };
        bind_session(entry, &session_id);
        let is_running = sessions
            .get(&session_id)
            .is_some_and(|session| session.status == SessionStatus::Running);
        if !is_running || sessions.activity(&session_id) == Some(ActivityState::Permission) {
            self.forget_entry(entry);
            return Ok(());
        }
        // Once more for a session that the entry got just now, and before the user would hear of a stall.
        if self.is_held_at_limit(entry, &session_id) {
            return Ok(());
        }
        if !self.is_turn_settled(&session_id, true) {
            if self.is_spent(entry) {
                self.forget_entry(entry);
            } else {
                let delay = next_delay(&entry.borrow());
                self.arm(entry, delay);
            }
            return Ok(());
        }
        let wait_ran_out = entry.borrow().working_wait;
        if self.notice_and_stop_if_spent(entry) {
            return Ok(());
        }
        let Some(work_serial) = sessions.current_work_serial(&session_id) else {
            self.forget_entry(entry);
            return Ok(());
        };
        let held = self.recovery().held_move(&subject.task.id).filter(|held| {
            held.column_id == entry.borrow().column_id && held.session_id == session_id
        });
        self.demote_if_work_ended(entry, &session_id);
        let known = if held.is_some() {
            Some(RecoveryVerdict {
                work_serial,
                verdict: WorkflowStepVerdict::MoveHeld,
                reason: None,
                blockers: Vec::new(),
                final_line: None,
            })
        } else {
            entry.borrow().verdict.clone().filter(|verdict| {
                let is_parked = matches!(
                    verdict.verdict,
                    WorkflowStepVerdict::Stopped | WorkflowStepVerdict::Working
                );
                verdict.work_serial.total_cmp(&work_serial).is_eq() && is_parked
            })
        };
        let verdict = match known {
            Some(verdict) if verdict.verdict == WorkflowStepVerdict::Working && !wait_ran_out => {
                self.arm_working_wait(entry);
                return Ok(());
            }
            Some(verdict) => verdict,
            None => {
                let judged = self.judge_again(entry, &subject, &session_id, work_serial, signal);
                match judged.await? {
                    Some(verdict) => verdict,
                    None => return Ok(()),
                }
            }
        };
        if self.is_held_off(entry, &session_id, work_serial) {
            return Ok(());
        }
        self.nudge(
            entry,
            &subject,
            &session_id,
            &verdict,
            held.as_ref(),
            signal,
        )
        .await
    }

    /// Judges the turn an attempt found, and plans what follows. Answers the verdict only when the agent has
    /// stopped.
    async fn judge_again(
        &self,
        entry: &SharedRecovery,
        subject: &AttemptSubject,
        session_id: &str,
        work_serial: f64,
        signal: &CancellationToken,
    ) -> Result<Option<RecoveryVerdict>> {
        use WorkflowStepVerdict as Verdict;

        let judged = self
            .judge_current_turn(entry, subject, session_id, work_serial, signal)
            .await?;
        if signal.is_cancelled() || !self.is_current(entry) {
            return Ok(None);
        }
        let Some(judged) = judged else {
            if self.read_subject(entry)?.is_some() {
                let delay = next_delay(&entry.borrow());
                self.arm(entry, delay);
            } else {
                self.forget_entry(entry);
            }
            return Ok(None);
        };
        let verdict = take_verdict(entry, &judged);
        match judged.verdict {
            Verdict::Done => self.forget_entry(entry),
            Verdict::Waiting | Verdict::HumanGate | Verdict::MoveHeld => {
                self.handle_verdict(&target_of(entry), &judged, None, None)?;
            }
            Verdict::CheckFailed | Verdict::MoveFailed => {
                {
                    let mut entry = entry.borrow_mut();
                    entry.working_wait = false;
                    entry.attempt_index += 1;
                }
                self.arm_next(entry);
            }
            Verdict::Working => self.arm_working_wait(entry),
            Verdict::Stopped => return Ok(Some(verdict)),
        }
        Ok(None)
    }

    /// Whether the user or an open prompt keeps the attempt from typing. Then the next look is planned.
    fn is_held_off(&self, entry: &SharedRecovery, session_id: &str, work_serial: f64) -> bool {
        let sessions = &self.app.sessions;
        let task_id = entry.borrow().task_id.clone();
        if let Some(presence) = self.user_presence(session_id, &task_id) {
            let now = self.app.timers.now_ms();
            let hold_until = {
                let mut entry = entry.borrow_mut();
                let delay = delay_of(entry.attempt_index + 1);
                *entry.hold_until.get_or_insert(now + delay)
            };
            if now >= hold_until {
                let label = attempt_label(&entry.borrow());
                let detail = format!("{label}: held off, {presence}.");
                self.record_attempt(entry, AutomationRunStatus::Skipped, &detail);
                {
                    let mut entry = entry.borrow_mut();
                    entry.attempt_index += 1;
                    entry.hold_until = Some(hold_until + delay_of(entry.attempt_index + 1));
                }
                if self.notice_and_stop_if_spent(entry) {
                    return true;
                }
            }
            self.arm(entry, HOLD_RECHECK_MS);
            return true;
        }
        entry.borrow_mut().hold_until = None;
        if !self.is_turn_settled(session_id, true)
            || !sessions.is_latest_turn(session_id, work_serial)
        {
            self.arm(entry, HOLD_RECHECK_MS);
            return true;
        }
        let source = format!("workflow-recovery:{}", first_eight(&task_id));
        if !sessions.refuses_automated_keys(session_id, &source) {
            return false;
        }
        let open = sessions.open_work(session_id);
        let now = self.app.timers.now_ms();
        match open.tool_calls.first() {
            Some(call) if now - call.since.get() >= OPEN_CALL_NOTICE_MS => {
                self.recovery().forget(&task_id);
                let reason = format!(
                    "it may be waiting on a permission prompt for {}, which nothing has answered.",
                    call.tool
                );
                self.notice_waiting(&target_of(entry), &reason, true);
            }
            _ => self.arm(entry, HOLD_RECHECK_MS),
        }
        true
    }

    async fn nudge(
        &self,
        entry: &SharedRecovery,
        subject: &AttemptSubject,
        session_id: &str,
        verdict: &RecoveryVerdict,
        held: Option<&HeldMove>,
        signal: &CancellationToken,
    ) -> Result<()> {
        let AttemptSubject { task, column } = subject;
        let now = self.app.timers.now_ms();
        let left_running = verdict.verdict == WorkflowStepVerdict::Working;
        let open_shells = if left_running || verdict.verdict == WorkflowStepVerdict::MoveHeld {
            self.open_shell_facts(session_id, now, held.is_some()).await
        } else {
            Vec::new()
        };
        if signal.is_cancelled() || !self.is_current(entry) {
            return Ok(());
        }
        let key = gate_key(&task.id);
        let label = attempt_label(&entry.borrow());
        let decision =
            self.memory_gate
                .borrow_mut()
                .try_acquire(&key, session_id, self.app.timers.now_ms());
        if let Err(hold) = decision {
            if hold == GateHold::MemoryLow && !entry.borrow().memory_hold_noted {
                entry.borrow_mut().memory_hold_noted = true;
                let detail =
                    format!("{label}: held while memory is low; it goes once memory recovers.");
                self.record_attempt(entry, AutomationRunStatus::Skipped, &detail);
            }
            self.arm(entry, HOLD_RECHECK_MS);
            return Ok(());
        }
        entry.borrow_mut().memory_hold_noted = false;
        let moved = self.app.nudges.take_moved_message(&task.id);
        let message = match &moved {
            Some(moved) => moved.text().to_owned(),
            None => nudge_message(&NudgeInput {
                column_name: column.name.clone(),
                reason: verdict.reason.clone(),
                left_running,
                blockers: verdict.blockers.clone(),
                restarted: entry.borrow().restarted_at.is_some(),
                memory: self.memory_reading(),
                landed_siblings: self.landed_siblings(entry, task),
                base_branch: task_base_branch(task).to_owned(),
                open_shells,
                can_mark_services: self.app.sessions.reports_background_commands(session_id),
                holds_move: held.is_some(),
                held_move_to: held.and_then(|held| held.target_name.clone()),
            }),
        };
        if let Err(error) = self
            .deliver(entry, task, session_id, &message, signal)
            .await
        {
            self.memory_gate.borrow_mut().release(&key);
            self.nudge_not_delivered(entry, moved.as_deref(), &label, &error, signal);
            return Ok(());
        }
        entry.borrow_mut().working_wait = false;
        if let Some(moved) = &moved {
            moved.sent_by_recovery();
        }
        if !self.is_current(entry) {
            return Ok(());
        }
        let did = if moved.is_some() {
            "sent the moved task's waiting message in place of a nudge."
        } else {
            "asked the agent to carry on."
        };
        let row_id = self.record_attempt(
            entry,
            AutomationRunStatus::Succeeded,
            &format!("{label}: {did}"),
        );
        {
            let mut entry = entry.borrow_mut();
            entry.attempt_index += 1;
            entry.counted_nudges += 1;
            entry.counted_since_notice += 1;
            entry.pending_nudge = row_id.map(|row_id| PendingNudge { row_id });
            entry.restarted_at = None;
            entry.siblings_told_through = Some(now);
        }
        let delay = next_delay(&entry.borrow());
        self.arm(entry, delay);
        Ok(())
    }

    /// Types the message in, and gives up on it after two minutes.
    async fn deliver(
        &self,
        entry: &SharedRecovery,
        task: &Task,
        session_id: &str,
        message: &str,
        signal: &CancellationToken,
    ) -> std::result::Result<(), UndeliveredNudge> {
        let project_id = entry.borrow().project_id.clone();
        if let Err(error) = self.database(&project_id) {
            return Err(UndeliveredNudge::Failed(error.to_string()));
        }
        let limited = signal.child_token();
        let cancel = limited.clone();
        let timer = self
            .app
            .timers
            .after(NUDGE_DELIVERY_TIMEOUT, move || cancel.cancel());
        let nudge = Nudge {
            project_id: &project_id,
            task_id: &task.id,
            session_id,
            message,
            agent: task.agent.as_deref(),
            quiet_give_up_ms: SETTLED_PASTE_QUIET_GIVE_UP_MS,
        };
        let delivered = self.app.nudges.deliver(nudge, &limited).await;
        self.app.timers.clear(timer);
        delivered
    }

    fn nudge_not_delivered(
        &self,
        entry: &SharedRecovery,
        moved: Option<&dyn MovedMessage>,
        label: &str,
        error: &UndeliveredNudge,
        signal: &CancellationToken,
    ) {
        if let Some(moved) = moved {
            if signal.is_cancelled() {
                moved.superseded();
            } else {
                hold_moved_message(entry, moved);
            }
        }
        if signal.is_cancelled() || !self.is_current(entry) {
            return;
        }
        match error {
            UndeliveredNudge::ReachedPermissionPrompt => {
                let detail = format!(
                    "{label}: the nudge's keys reached a permission prompt, so they may have answered it. It does not count."
                );
                self.record_attempt(entry, AutomationRunStatus::Failed, &detail);
                self.arm(entry, HOLD_RECHECK_MS);
            }
            UndeliveredNudge::Failed(reason) => {
                let detail = format!("{label}: the nudge was not delivered: {reason}");
                self.record_attempt(entry, AutomationRunStatus::Failed, &detail);
                entry.borrow_mut().attempt_index += 1;
                self.arm_next(entry);
            }
        }
    }

    /// The tasks of the workflow that were merged since the step began, and that the agent has not heard of.
    fn landed_siblings(&self, entry: &SharedRecovery, task: &Task) -> Vec<LandedSibling> {
        let (project_id, column_id, workflow_id, told_through) = {
            let entry = entry.borrow();
            (
                entry.project_id.clone(),
                entry.column_id.clone(),
                entry.workflow_id.clone(),
                entry.siblings_told_through.unwrap_or_default(),
            )
        };
        let read = || -> Result<Vec<LandedSibling>> {
            let database = self.database(&project_id)?;
            let visit =
                TaskMoveRepository::new(&database).visit_started_at(&task.id, &column_id)?;
            let since = visit.as_deref().map_or(0.0, date_ms).max(told_through);
            let base = task_base_branch(task);
            let home = task.workflow_project_id.as_deref().unwrap_or(&project_id);
            let tasks = self.workflow_tasks(home, &workflow_id)?;
            let landed = tasks.into_iter().map(|found| found.task).filter(|sibling| {
                sibling.id != task.id
                    && sibling
                        .pr_state
                        .as_ref()
                        .is_some_and(|state| state.as_str() == "merged")
                    && sibling
                        .archived_at
                        .as_deref()
                        .is_some_and(|archived_at| date_ms(archived_at) > since)
                    && task_base_branch(sibling) == base
            });
            Ok(landed
                .map(|sibling| LandedSibling {
                    number: sibling.display_id.get(),
                    title: sibling.title,
                })
                .collect())
        };
        read().unwrap_or_else(|error| {
            self.report(&error, "siblings_read");
            tracing::warn!(
                "[WORKFLOW] Could not read task {}'s workflow siblings: {error}",
                first_eight(&task.id)
            );
            Vec::new()
        })
    }

    /// The entry's task and column, while it still waits for its step.
    fn read_subject(&self, entry: &SharedRecovery) -> Result<Option<AttemptSubject>> {
        let RecoveryTarget { place, .. } = target_of(entry);
        // The original keeps quiet about a project whose database does not open.
        let Ok(database) = self.database(&place.project_id) else {
            return Ok(None);
        };
        let Some(task) = self.tasks_in(&database).get_by_id(&place.task_id)? else {
            return Ok(None);
        };
        let is_ours = given(task.session_id.as_ref()).is_some()
            && task.swimlane_id == place.column_id
            && given(task.workflow_id.as_ref()) == Some(&place.workflow_id);
        if is_archived(&task) || !is_ours || !self.step_applies(&task, &place.project_id) {
            return Ok(None);
        }
        let column = self.columns_in(&database).get_by_id(&task.swimlane_id)?;
        Ok(column.map(|column| AttemptSubject { task, column }))
    }

    /// `judgeCurrentTurn`: `None` when the turn cannot be judged now.
    async fn judge_current_turn(
        &self,
        entry: &SharedRecovery,
        subject: &AttemptSubject,
        session_id: &str,
        work_serial: f64,
        signal: &CancellationToken,
    ) -> Result<Option<WorkflowStepResult>> {
        let RecoveryTarget { place, .. } = target_of(entry);
        let session = self.app.sessions.get(session_id);
        let turn = EndedTaskTurn {
            session_id: session_id.to_owned(),
            task_id: place.task_id.clone(),
            project_id: place.project_id.clone(),
            agent_session_id: session
                .as_ref()
                .and_then(|session| session.agent_session_id.clone()),
            isolated_swimlane_id: session
                .and_then(|session| session.isolated_swimlane_id.flatten()),
            turn_started_at: None,
            work_serial,
            transcript_anchor: self.app.sessions.current_turn_anchor(session_id),
        };
        // The original opens the database before the wait and again after it.
        drop(self.database(&place.project_id)?);
        let reply = self.app.replies.final_reply(&turn).await;
        if signal.is_cancelled() {
            return Ok(None);
        }
        let result = |verdict, reason: String| WorkflowStepResult {
            verdict,
            reason: Some(reason),
            work_serial,
            first_this_visit: None,
            blockers: Vec::new(),
            held_move_to: None,
            held_no_changes: false,
            final_line: None,
        };
        let reply = match reply {
            Ok(reply) => reply,
            Err(UnreadReply) => {
                let reason = "the agent's reply could not be read.".to_owned();
                return Ok(Some(result(WorkflowStepVerdict::CheckFailed, reason)));
            }
        };
        let column = &subject.column;
        let visit = TaskMoveRepository::new(&*self.database(&place.project_id)?)
            .visit_started_at(&place.task_id, &column.id)?;
        if let (Some(reply), Some(visit)) = (&reply, given(visit.as_ref()))
            && reply.ts.get() < date_ms(visit)
        {
            let reason = format!(
                "your last reply was written before this task moved to {}",
                column.name
            );
            return Ok(Some(result(WorkflowStepVerdict::Stopped, reason)));
        }
        let text = reply.map(|reply| reply.text);
        let step = StepInput {
            turn: &turn,
            column_id: &column.id,
            signal,
            agent_reply: async { Ok(text) }.boxed_local(),
            accept_held: true,
            released_move: None,
            row_condition_answers: None,
        };
        match self.run_step(step).await? {
            StepOutcome::Judged(result) => Ok(Some(result)),
            StepOutcome::NewerTurn | StepOutcome::Dropped => Ok(None),
        }
    }

    fn user_presence(&self, session_id: &str, task_id: &str) -> Option<&'static str> {
        let (sessions, deliveries) = (&self.app.sessions, &self.app.deliveries);
        let draft = sessions.pending_draft(session_id).unwrap_or_default();
        if !js::trim(&draft).is_empty() {
            return Some("you had text typed");
        }
        let now = self.app.timers.now_ms();
        let typed_at = sessions.last_user_input_at(session_id);
        if typed_at.is_some_and(|at| now - at < PRESENCE_WINDOW_MS) {
            return Some("you typed into it in the last few minutes");
        }
        let is_sending =
            deliveries.has_pending_submit(task_id) || deliveries.has_pending_message(task_id);
        is_sending.then_some("a message was on its way to it")
    }

    async fn open_shell_facts(
        &self,
        session_id: &str,
        now: f64,
        held_only: bool,
    ) -> Vec<OpenShellFact> {
        let sessions = &self.app.sessions;
        let mut shells = if held_only {
            self.held_background_shells(session_id)
        } else {
            sessions.open_work(session_id).background_shells
        };
        shells.sort_by(|first, second| first.since.get().total_cmp(&second.since.get()));
        let facts = shells.into_iter().enumerate().map(async |(index, shell)| {
            let output_bytes = if index < NUDGE_SHELLS_NAMED {
                sessions
                    .background_shell_output_bytes(session_id, &shell.id)
                    .await
            } else {
                None
            };
            OpenShellFact {
                id: shell.id,
                command: shell.command,
                age_ms: (now - shell.since.get()).max(0.0),
                output_bytes,
            }
        });
        join_all(facts).await
    }

    /// Writes an attempt in the log of runs. Answers the row's id.
    fn record_attempt(
        &self,
        entry: &SharedRecovery,
        status: AutomationRunStatus,
        detail: &str,
    ) -> Option<String> {
        let RecoveryTarget { place, .. } = target_of(entry);
        let record = || -> Result<String> {
            let database = self.database(&place.project_id)?;
            let runs = self.runs_in(&database);
            Ok(runs.record_workflow_recovery(place.as_row(), status, detail)?)
        };
        record()
            .inspect_err(|error| {
                self.report(error, "recovery_record");
                tracing::warn!("[WORKFLOW] Could not record a recovery attempt: {error}");
            })
            .ok()
    }

    /// `maybeNoticeStall`: tells the user once the schedule is through, and again after each nudge since.
    fn notice_stall_if_due(&self, entry: &SharedRecovery) {
        let (reason, counted_nudges) = {
            let mut entry = entry.borrow_mut();
            let is_through = entry.attempt_index >= RECOVERY_DELAYS_MS.len()
                || entry.counted_nudges >= MAX_COUNTED_NUDGES;
            if !is_through || (entry.notice_sent && entry.counted_since_notice == 0) {
                return;
            }
            entry.notice_sent = true;
            entry.counted_since_notice = 0;
            (stall_reason(&entry), entry.counted_nudges)
        };
        self.announce_stall(&target_of(entry).place, &reason, counted_nudges);
    }

    /// `announceWorkflowStall`
    pub fn announce_stall(&self, place: &StepPlace, reason: &str, counted_nudges: usize) {
        let record = || -> Result<(String, String)> {
            let database = self.database(&place.project_id)?;
            let task = self.tasks_in(&database).get_by_id(&place.task_id)?;
            let nudges = Number::from(counted_nudges);
            self.runs_in(&database)
                .record_workflow_stall(place.as_row(), reason, nudges)?;
            let (home, title) = task.map_or((None, String::new()), |task| {
                (task.workflow_project_id, task.title)
            });
            Ok((home.unwrap_or_else(|| place.project_id.clone()), title))
        };
        let (home, task_title) = record().unwrap_or_else(|error| {
            self.report(&error, "recovery_record");
            tracing::warn!("[WORKFLOW] Could not record a stall: {error}");
            (place.project_id.clone(), String::new())
        });
        tracing::warn!(
            "[WORKFLOW] Task {} stalled: {reason}",
            first_eight(&place.task_id)
        );
        let notices = &self.app.notices;
        notices.stopped_mark_changed(&place.project_id, &place.task_id);
        self.send_notice(&TaskNotice {
            project_id: place.project_id.clone(),
            task_id: place.task_id.clone(),
            session_id: None,
            kind: TaskNoticeKind::Stalled,
            reason: reason.to_owned(),
        });
        notices.workflow_stalled(&WorkflowStalledEvent {
            workflow_id: place.workflow_id.clone(),
            project_id: place.project_id.clone(),
            task_id: place.task_id.clone(),
            task_title,
            reason: reason.to_owned(),
        });
        self.notify_changed(&home, &place.workflow_id);
    }

    fn notice_waiting(&self, target: &RecoveryTarget, reason: &str, notify: bool) {
        let RecoveryTarget { place, session_id } = target;
        let record = || -> Result<()> {
            let database = self.database(&place.project_id)?;
            let runs = self.runs_in(&database);
            Ok(runs.record_workflow_waiting(place.as_row(), reason)?)
        };
        if let Err(error) = record() {
            self.report(&error, "recovery_record");
            tracing::warn!("[WORKFLOW] Could not record a wait on the user: {error}");
        }
        self.app
            .notices
            .stopped_mark_changed(&place.project_id, &place.task_id);
        if notify {
            self.send_notice(&TaskNotice {
                project_id: place.project_id.clone(),
                task_id: place.task_id.clone(),
                session_id: Some(session_id.clone()),
                kind: TaskNoticeKind::Waiting,
                reason: reason.to_owned(),
            });
        }
    }

    fn send_notice(&self, notice: &TaskNotice) {
        if let Err(error) = self.app.notices.task_on_desktop(notice) {
            self.report(&error, "stall_notice");
            tracing::warn!("[WORKFLOW] Could not show the desktop notice: {error}");
        }
        let detail = match notice.kind {
            TaskNoticeKind::Stalled => format!("Workflow stalled: {}", notice.reason),
            TaskNoticeKind::Waiting => format!("Waiting on you: {}", notice.reason),
        };
        let on_phones = self.app.notices.task_on_phones(&PhoneTaskNotice {
            project_id: notice.project_id.clone(),
            task_id: notice.task_id.clone(),
            detail,
            waiting_session_id: notice.session_id.clone(),
        });
        if let Err(error) = on_phones {
            self.report(&error, "stall_notice");
            tracing::warn!("[WORKFLOW] Could not send the phone notice: {error}");
        }
    }
}

/// `holdMovedMessageAfterFailedAttempt`
fn hold_moved_message(entry: &SharedRecovery, moved: &dyn MovedMessage) {
    let (project_id, task_id) = {
        let entry = entry.borrow();
        (entry.project_id.clone(), entry.task_id.clone())
    };
    let task = first_eight(&task_id);
    match moved.hold(&project_id, &task_id) {
        Ok(()) => tracing::info!(
            "[WORKFLOW] Recovery could not send task {task}'s moved message; it is held for the task's agent."
        ),
        Err(reason) => tracing::warn!(
            "[WORKFLOW] Recovery could not send task {task}'s moved message, and it is not held: {reason}"
        ),
    }
}
