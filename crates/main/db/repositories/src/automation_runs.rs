//! What each automation did (`automation-run-repository.ts`), and what the workflow engine did for a task. Both
//! keep their rows in one table, and `type` tells them apart.

use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use jiff::tz::TimeZone;
use kangentic_database::Stamps;
use kangentic_shared_content::board::task_move_origin::is_move_by_a_person;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutomationRun, AutomationRunCheck, AutomationRunStatus, AutomationTrigger,
    BackgroundCallOutcome, ColumnAutomation, Number, OrUnknown, StringEnum, SwimlaneRole,
    TaskMoveRecordOrigin, WorkflowState,
};
use rusqlite::{Connection, Params, params};
use serde::Serialize;

use crate::error::{Result, as_json};
use crate::sql::{Row, all, at, column, exists, first, from_row, run};

/// How many runs are kept, besides the ones [`AutomationRunRepository::prune_to`] always keeps.
pub const AUTOMATION_RUN_RETENTION: u32 = 200;

/// How many runs [`AutomationRunRepository::list_for_task`] gives where the original's caller names no limit.
pub const TASK_RUNS_LISTED: u32 = 50;

/// The same for [`AutomationRunRepository::list_for_automation`].
pub const AUTOMATION_RUNS_LISTED: u32 = 20;

/// How long a finished workflow's runs are kept.
pub const WORKFLOW_RUNS_KEPT_AFTER_DONE_MS: i64 = 24 * 60 * 60_000;

/// What came of revising a run that had succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunRevisionResult {
    Revised,
    NotFinished,
    Settled,
}

/// What the Automation agent answered about a condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunConditionAnswer<'a> {
    pub met: bool,
    pub reason: Option<&'a str>,
    pub call_id: Option<&'a str>,
}

/// Whether the Text match found what it looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunFinalLineAnswer<'a> {
    pub met: bool,
    pub reason: &'a str,
}

/// The automation a run is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunAutomation<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub kind: &'a str,
    pub swimlane_id: &'a str,
    pub trigger: &'a str,
}

impl<'a> From<&'a ColumnAutomation> for RunAutomation<'a> {
    fn from(automation: &'a ColumnAutomation) -> Self {
        Self {
            id: &automation.id,
            name: &automation.name,
            kind: automation.r#type.as_str(),
            swimlane_id: &automation.swimlane_id,
            trigger: automation.trigger.as_str(),
        }
    }
}

/// A run that begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartRunInput<'a> {
    pub id: &'a str,
    pub automation: RunAutomation<'a>,
    pub task_id: &'a str,
    pub condition: Option<RunConditionAnswer<'a>>,
    pub final_line: Option<RunFinalLineAnswer<'a>>,
    /// The call that answered, when the condition's answer does not name one.
    pub background_call_id: Option<&'a str>,
}

/// A workflow's task in the column its step runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowTask<'a> {
    pub task_id: &'a str,
    pub swimlane_id: &'a str,
    pub workflow_id: &'a str,
}

/// What was found when a workflow's step was checked. `met` is `None` when nothing could judge it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowStepCheck<'a> {
    pub met: Option<bool>,
    pub reason: Option<&'a str>,
    pub detail: &'a str,
    pub background_call_id: Option<&'a str>,
    /// The status of a check that nothing could judge. `None` is `failed`.
    pub unjudged_status: Option<AutomationRunStatus>,
}

/// Why a task stopped in its column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColumnStopCause {
    SpentRow,
    Reply,
}

impl ColumnStopCause {
    const fn automation_id(self) -> &'static str {
        match self {
            Self::SpentRow => "column-stop:spent-row",
            Self::Reply => "column-stop:reply",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ColumnStop {
    pub cause: ColumnStopCause,
    pub reason: Option<String>,
}

/// When a workflow's task was given up on, and after how many nudges.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStall {
    pub at: String,
    pub counted_nudges: Number,
}

/// What the engine did to get a task going again.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRecovery {
    pub last_stall: Option<WorkflowStall>,
    pub attempts: Number,
    pub counted_nudges: Number,
    pub first_at: Option<String>,
}

const RUNS_WITH_CHECK_SQL: &str = "
  SELECT ar.*,
    bc.id IS NOT NULL AS check_found,
    bc.agent AS check_agent,
    bc.model AS check_model,
    bc.requested_model AS check_requested_model,
    bc.effort AS check_effort,
    bc.input_tokens AS check_input_tokens,
    bc.cache_creation_input_tokens AS check_cache_creation_input_tokens,
    bc.cache_read_input_tokens AS check_cache_read_input_tokens,
    bc.output_tokens AS check_output_tokens,
    bc.cost_usd AS check_cost_usd,
    bc.duration_ms AS check_duration_ms,
    bc.outcome AS check_outcome,
    CASE WHEN ar.background_call_id IS NULL THEN NULL ELSE (
      SELECT COUNT(*) FROM automation_runs answered WHERE answered.background_call_id = ar.background_call_id
    ) END AS check_rows_answered
  FROM automation_runs ar
  LEFT JOIN background_calls bc ON bc.id = ar.background_call_id";

/// A run that did something. A skipped one did not.
macro_rules! executed {
    () => {
        "status IN ('running', 'succeeded', 'failed', 'interrupted')"
    };
}

macro_rules! workflow_run_types {
    () => {
        "type IN ('workflow_step', 'workflow_recovery', 'workflow_stalled', 'workflow_waiting', 'workflow_recovery_start', 'workflow_interrupt')"
    };
}

macro_rules! column_stop_types {
    () => {
        "type IN ('column_stopped', 'column_stop_cleared')"
    };
}

fn quoted<T: StringEnum>(chosen: impl Fn(T) -> bool) -> String {
    let texts: Vec<String> = T::ALL
        .iter()
        .filter(|value| chosen(**value))
        .map(|value| format!("'{}'", value.as_str()))
        .collect();
    texts.join(", ")
}

/// A task that a person moves, or that leaves Done, may run its automations again.
static COUNT_RUNS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT COUNT(*) FROM automation_runs
         WHERE automation_id = ?1 AND task_id = ?2 AND {}
           AND started_at >= COALESCE((
             SELECT MAX(moves.at) FROM task_moves moves
             WHERE moves.task_id = ?2
               AND (
                 (moves.origin != 'rollback' AND moves.from_swimlane_id IN (SELECT id FROM swimlanes WHERE role = 'done'))
                 OR (
                   (moves.origin IN ({}) OR moves.owner_requested = 1)
                   AND moves.from_swimlane_id != moves.to_swimlane_id
                 )
               )
           ), '')",
        executed!(),
        quoted(is_move_by_a_person as fn(TaskMoveRecordOrigin) -> bool)
    )
});

/// Everything but: the newest runs; those of the workflows given; those a Frequency still counts; those a
/// workflow or a stop still reads; and the run that says a task with no session came to its column.
static PRUNE_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "DELETE FROM automation_runs
         WHERE id NOT IN (SELECT id FROM automation_runs ORDER BY started_at DESC LIMIT ?)
           AND NOT (
             automation_runs.task_id IN (
               SELECT id FROM tasks WHERE workflow_id IN (SELECT value FROM json_each(?))
             )
           )
           AND NOT (
             {}
             AND automation_id IN (SELECT id FROM column_automations WHERE max_runs IS NOT NULL)
             AND task_id IN (SELECT id FROM tasks WHERE archived_at IS NULL)
           )
           AND NOT (
             {}
             AND EXISTS (
               SELECT 1 FROM tasks task
               WHERE task.id = automation_runs.task_id
                 AND task.archived_at IS NULL
                 AND task.workflow_id IS NOT NULL
                 AND task.swimlane_id = automation_runs.swimlane_id
             )
           )
           AND NOT (
             {}
             AND EXISTS (
               SELECT 1 FROM tasks task
               WHERE task.id = automation_runs.task_id
                 AND task.archived_at IS NULL
                 AND task.swimlane_id = automation_runs.swimlane_id
             )
           )
           AND id IS NOT (
             SELECT newest.id FROM automation_runs newest
             JOIN tasks task ON task.id = newest.task_id
             JOIN swimlanes lane ON lane.id = task.swimlane_id
             WHERE newest.task_id = automation_runs.task_id
               AND newest.swimlane_id = task.swimlane_id
               AND newest.trigger = 'enter'
               AND task.archived_at IS NULL
               AND (lane.role IS NULL OR lane.role NOT IN ({}))
               AND NOT EXISTS (SELECT 1 FROM sessions record WHERE record.task_id = task.id)
             ORDER BY newest.started_at DESC, newest.rowid DESC
             LIMIT 1
           )",
        executed!(),
        workflow_run_types!(),
        column_stop_types!(),
        quoted(SwimlaneRole::never_auto_spawns)
    )
});

/// A task given up on in the column it is in, since it last came there, with nothing done for it after.
/// `$of_task` is a condition for one task, or empty.
macro_rules! stalled {
    ($of_task:literal) => {
        concat!(
            "SELECT stall.task_id, stall.condition_reason
             FROM automation_runs stall
             JOIN tasks task ON task.id = stall.task_id AND task.swimlane_id = stall.swimlane_id
             WHERE stall.type = 'workflow_stalled'
               AND task.archived_at IS NULL ",
            $of_task,
            " AND stall.started_at = (
                 SELECT MAX(newest.started_at) FROM automation_runs newest
                 WHERE newest.type = 'workflow_stalled' AND newest.task_id = stall.task_id AND newest.swimlane_id = stall.swimlane_id
               )
               AND stall.started_at >= COALESCE((
                 SELECT MAX(moves.at) FROM task_moves moves WHERE moves.task_id = stall.task_id AND moves.to_swimlane_id = stall.swimlane_id
               ), '')
               AND NOT EXISTS (
                 SELECT 1 FROM automation_runs later
                 WHERE later.task_id = stall.task_id AND later.swimlane_id = stall.swimlane_id AND later.started_at > stall.started_at
                   AND ((later.type = 'workflow_step' AND later.condition_met IS NOT NULL)
                     OR (later.type = 'workflow_recovery' AND later.status = 'succeeded'))
               )"
        )
    };
}

/// A row the app itself adds, with no automation behind it.
struct TrackedRow<'a> {
    kind: &'static str,
    name: &'static str,
    automation_id: &'a str,
    task_id: &'a str,
    swimlane_id: &'a str,
    status: AutomationRunStatus,
    detail: &'a str,
    attempts: Number,
    condition_met: Option<bool>,
    reason: Option<&'a str>,
    background_call_id: Option<&'a str>,
    at: Option<&'a str>,
}

pub struct AutomationRunRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> AutomationRunRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn start(&self, input: &StartRunInput<'_>) -> Result<()> {
        let StartRunInput {
            automation,
            condition,
            final_line,
            ..
        } = input;
        let call_id = condition.and_then(|answer| answer.call_id);
        self.change(
            "INSERT INTO automation_runs
               (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, detail, attempts,
                started_at, finished_at, condition_met, condition_reason, background_call_id, final_line_met, final_line_reason)
             VALUES (?, ?, ?, ?, ?, ?, ?, 'running', NULL, 0, ?, NULL, ?, ?, ?, ?, ?)",
            params![
                input.id,
                automation.id,
                automation.name,
                automation.kind,
                input.task_id,
                automation.swimlane_id,
                automation.trigger,
                self.stamps.now(),
                condition.map(|answer| answer.met),
                condition.and_then(|answer| answer.reason),
                call_id.or(input.background_call_id),
                final_line.map(|answer| answer.met),
                final_line.map(|answer| answer.reason),
            ],
        )
    }

    /// `attempts` is 1 for a run that was not tried again.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn finish(
        &self,
        id: &str,
        status: AutomationRunStatus,
        detail: Option<&str>,
        attempts: Number,
    ) -> Result<()> {
        self.change(
            "UPDATE automation_runs SET status = ?, detail = ?, attempts = ?, finished_at = ? WHERE id = ?",
            (status.as_str(), detail, attempts.get(), self.stamps.now(), id),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_detail(&self, id: &str, detail: &str) -> Result<()> {
        self.change(
            "UPDATE automation_runs SET detail = ? WHERE id = ?",
            [detail, id],
        )
    }

    /// Corrects a run that was recorded as a success, once it is known that it was none.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn revise_outcome(
        &self,
        id: &str,
        status: AutomationRunStatus,
        detail: &str,
    ) -> Result<RunRevisionResult> {
        let sql = "UPDATE automation_runs SET status = ?, detail = ? WHERE id = ? AND status = 'succeeded'";
        if run(self.connection, sql, [status.as_str(), detail, id])? > 0 {
            return Ok(RunRevisionResult::Revised);
        }
        let sql = "SELECT status FROM automation_runs WHERE id = ?";
        let status: Option<String> = first(self.connection, sql, [id], |row| at(row, 0))?;
        Ok(match status.as_deref() {
            None | Some("running") => RunRevisionResult::NotFinished,
            Some(_) => RunRevisionResult::Settled,
        })
    }

    /// Records a run that did not take place.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_skipped(&self, input: &StartRunInput<'_>, reason: &str) -> Result<()> {
        self.start(input)?;
        self.finish(
            input.id,
            AutomationRunStatus::Skipped,
            Some(reason),
            Number::ZERO,
        )
    }

    /// Records a message that the caller sent itself.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_delivered_by_caller(
        &self,
        input: &StartRunInput<'_>,
        detail: &str,
    ) -> Result<()> {
        self.start(input)?;
        self.finish(
            input.id,
            AutomationRunStatus::Succeeded,
            Some(detail),
            Number::new(1.0),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn record_workflow_step(
        &self,
        task: WorkflowTask<'_>,
        check: &WorkflowStepCheck<'_>,
    ) -> Result<()> {
        let status = match check.met {
            None => check.unjudged_status.unwrap_or(AutomationRunStatus::Failed),
            Some(true) => AutomationRunStatus::Succeeded,
            Some(false) => AutomationRunStatus::Skipped,
        };
        self.insert(&TrackedRow {
            name: "Workflow step",
            detail: check.detail,
            attempts: Number::new(1.0),
            condition_met: check.met,
            reason: check.reason,
            background_call_id: check.background_call_id,
            ..tracked(
                "workflow_step",
                &format!("workflow-step:{}", task.workflow_id),
                task,
                status,
            )
        })?;
        Ok(())
    }

    /// Whether the task's step was judged in this column since a time.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn has_workflow_step_since(
        &self,
        task_id: &str,
        swimlane_id: &str,
        since: &str,
    ) -> Result<bool> {
        let sql = "SELECT 1 FROM automation_runs WHERE type = 'workflow_step' AND task_id = ? AND swimlane_id = ? AND condition_met IS NOT NULL AND started_at >= ? LIMIT 1";
        self.exists(sql, [task_id, swimlane_id, since])
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn has_workflow_step_detail_since(
        &self,
        task_id: &str,
        swimlane_id: &str,
        since: Option<&str>,
        detail: &str,
    ) -> Result<bool> {
        let sql = "SELECT 1 FROM automation_runs WHERE type = 'workflow_step' AND task_id = ? AND swimlane_id = ? AND detail = ? AND started_at >= ? LIMIT 1";
        self.exists(
            sql,
            [task_id, swimlane_id, detail, since.unwrap_or_default()],
        )
    }

    /// Records a try to get a task going again. Answers the row's id.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_workflow_recovery(
        &self,
        task: WorkflowTask<'_>,
        status: AutomationRunStatus,
        detail: &str,
    ) -> Result<String> {
        self.insert(&TrackedRow {
            name: "Workflow recovery",
            detail,
            attempts: Number::new(1.0),
            ..tracked("workflow_recovery", &recovery_id(task), task, status)
        })
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn record_workflow_interrupt(&self, task: WorkflowTask<'_>, detail: &str) -> Result<()> {
        let status = AutomationRunStatus::Succeeded;
        self.insert(&TrackedRow {
            name: "Workflow recovery",
            detail,
            attempts: Number::new(1.0),
            ..tracked("workflow_interrupt", &recovery_id(task), task, status)
        })?;
        Ok(())
    }

    /// Records that a task was given up on. `counted_nudges` is how many tries that took.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_workflow_stall(
        &self,
        task: WorkflowTask<'_>,
        reason: &str,
        counted_nudges: Number,
    ) -> Result<()> {
        let id = format!("workflow-stalled:{}", task.workflow_id);
        self.insert(&TrackedRow {
            name: "Workflow stalled",
            detail: &format!("Stalled: {reason}"),
            attempts: counted_nudges,
            reason: Some(reason),
            ..tracked("workflow_stalled", &id, task, AutomationRunStatus::Skipped)
        })?;
        Ok(())
    }

    /// Records that the agent asked the owner something.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_workflow_waiting(&self, task: WorkflowTask<'_>, reason: &str) -> Result<()> {
        let id = format!("workflow-waiting:{}", task.workflow_id);
        self.insert(&TrackedRow {
            name: "Waiting on you",
            detail: &format!("Waiting on you: {reason}"),
            reason: Some(reason),
            ..tracked("workflow_waiting", &id, task, AutomationRunStatus::Skipped)
        })?;
        Ok(())
    }

    /// Records that a task stopped in its column.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_column_stop(
        &self,
        task_id: &str,
        swimlane_id: &str,
        cause: ColumnStopCause,
        reason: &str,
        background_call_id: Option<&str>,
    ) -> Result<()> {
        let task = without_workflow(task_id, swimlane_id);
        let status = AutomationRunStatus::Skipped;
        self.insert(&TrackedRow {
            name: "Stopped",
            detail: &format!("Stopped: {reason}"),
            reason: Some(reason),
            background_call_id,
            ..tracked("column_stopped", cause.automation_id(), task, status)
        })?;
        Ok(())
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn record_column_stop_cleared(
        &self,
        task_id: &str,
        swimlane_id: &str,
        reason: &str,
        background_call_id: Option<&str>,
    ) -> Result<()> {
        let task = without_workflow(task_id, swimlane_id);
        let status = AutomationRunStatus::Skipped;
        self.insert(&TrackedRow {
            name: "Stopped",
            detail: &format!("No longer stopped: {reason}"),
            reason: Some(reason),
            background_call_id,
            ..tracked("column_stop_cleared", "column-stop:cleared", task, status)
        })?;
        Ok(())
    }

    /// Whether the task is stopped in the column, and why.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn column_stop(
        &self,
        task_id: &str,
        swimlane_id: &str,
        since: Option<&str>,
    ) -> Result<Option<ColumnStop>> {
        let sql = concat!(
            "SELECT type, automation_id, condition_reason FROM automation_runs WHERE ",
            column_stop_types!(),
            " AND task_id = ? AND swimlane_id = ? AND started_at >= ? ORDER BY started_at DESC, rowid DESC LIMIT 1"
        );
        let values = [task_id, swimlane_id, since.unwrap_or_default()];
        let latest: Option<(String, String, Option<String>)> =
            first(self.connection, sql, values, |row| {
                Ok((at(row, 0)?, at(row, 1)?, at(row, 2)?))
            })?;
        Ok(latest
            .filter(|(kind, ..)| kind == "column_stopped")
            .map(|(_, id, reason)| ColumnStop {
                cause: if id == ColumnStopCause::SpentRow.automation_id() {
                    ColumnStopCause::SpentRow
                } else {
                    ColumnStopCause::Reply
                },
                reason,
            }))
    }

    /// Records that recovery counts from zero again. `at` is when, for a time other than now.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_workflow_recovery_start(
        &self,
        task: WorkflowTask<'_>,
        at: Option<&str>,
        detail: Option<&str>,
    ) -> Result<()> {
        let status = AutomationRunStatus::Skipped;
        self.insert(&TrackedRow {
            name: "Workflow recovery",
            detail: detail.unwrap_or(
                "Recovery starts over: the agent stopped again on a turn recovery did not start.",
            ),
            at,
            ..tracked("workflow_recovery_start", &recovery_id(task), task, status)
        })?;
        Ok(())
    }

    /// When recovery last started to count.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn latest_workflow_recovery_boundary_at(
        &self,
        task_id: &str,
        swimlane_id: &str,
        since: Option<&str>,
    ) -> Result<Option<String>> {
        let sql = "SELECT MAX(started_at) FROM automation_runs WHERE type IN ('workflow_waiting', 'workflow_recovery_start') AND task_id = ? AND swimlane_id = ? AND started_at >= ?";
        self.time(sql, [task_id, swimlane_id, since.unwrap_or_default()])
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn latest_workflow_waiting_at(
        &self,
        task_id: &str,
        swimlane_id: &str,
        since: Option<&str>,
    ) -> Result<Option<String>> {
        let sql = "SELECT MAX(started_at) FROM automation_runs WHERE type = 'workflow_waiting' AND task_id = ? AND swimlane_id = ? AND started_at >= ?";
        self.time(sql, [task_id, swimlane_id, since.unwrap_or_default()])
    }

    /// Whether the agent asked the owner something, and its step was not judged since.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn is_waiting_on_user(
        &self,
        task_id: &str,
        swimlane_id: &str,
        since: Option<&str>,
    ) -> Result<bool> {
        let Some(waiting_at) = self.latest_workflow_waiting_at(task_id, swimlane_id, since)? else {
            return Ok(false);
        };
        let sql = "SELECT 1 FROM automation_runs WHERE type = 'workflow_step' AND task_id = ? AND swimlane_id = ? AND condition_met IS NOT NULL AND started_at > ? LIMIT 1";
        Ok(!self.exists(sql, [task_id, swimlane_id, &waiting_at])?)
    }

    /// The tries to get a task going again. Those before the last time it was given up on do not count.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn workflow_recovery_since(
        &self,
        task_id: &str,
        swimlane_id: &str,
        since: Option<&str>,
    ) -> Result<WorkflowRecovery> {
        let since = since.unwrap_or_default();
        let sql = "SELECT started_at, attempts FROM automation_runs
             WHERE type = 'workflow_stalled' AND task_id = ? AND swimlane_id = ? AND started_at >= ?
             ORDER BY started_at DESC LIMIT 1";
        let last_stall = first(self.connection, sql, [task_id, swimlane_id, since], |row| {
            Ok(WorkflowStall {
                at: at(row, 0)?,
                counted_nudges: at(row, 1)?,
            })
        })?;
        let (after, from) = match &last_stall {
            Some(stall) => (">", stall.at.as_str()),
            None => (">=", since),
        };
        let sql = format!(
            "SELECT COUNT(*), COALESCE(SUM(status = 'succeeded'), 0) FROM automation_runs
             WHERE type = 'workflow_recovery' AND task_id = ? AND swimlane_id = ? AND started_at {after} ?"
        );
        let counts = first(self.connection, &sql, [task_id, swimlane_id, from], |row| {
            Ok((at(row, 0)?, at(row, 1)?))
        })?;
        let (attempts, counted_nudges) = counts.unwrap_or((Number::ZERO, Number::ZERO));
        let sql = "SELECT MIN(started_at) FROM automation_runs WHERE type = 'workflow_recovery' AND task_id = ? AND swimlane_id = ? AND started_at >= ?";
        let first_at = self.time(sql, [task_id, swimlane_id, since])?;
        Ok(WorkflowRecovery {
            first_at: first_at.or_else(|| last_stall.as_ref().map(|stall| stall.at.clone())),
            last_stall,
            attempts,
            counted_nudges,
        })
    }

    /// Every task that was given up on, with why.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_stalled_tasks(&self) -> Result<IndexMap<String, String>> {
        let stalled = all(self.connection, stalled!(""), [], |row| {
            let reason: Option<String> = at(row, 1)?;
            Ok((
                at(row, 0)?,
                reason.unwrap_or_else(|| "its step did not finish".to_owned()),
            ))
        })?;
        Ok(stalled.into_iter().collect())
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn is_stalled(&self, task_id: &str) -> Result<bool> {
        self.exists(stalled!("AND stall.task_id = ?"), [task_id])
    }

    /// Whether the automation did something for the task since a time, or ever.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn has_run_since(
        &self,
        automation_id: &str,
        task_id: &str,
        since: Option<&str>,
    ) -> Result<bool> {
        let sql = concat!(
            "SELECT 1 FROM automation_runs WHERE automation_id = ? AND task_id = ? AND ",
            executed!(),
            " AND started_at >= ? LIMIT 1"
        );
        self.exists(sql, [automation_id, task_id, since.unwrap_or_default()])
    }

    /// Whether anything was recorded when the task came to the column, a skipped run included.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn has_enter_run_since(
        &self,
        task_id: &str,
        swimlane_id: &str,
        since: Option<&str>,
    ) -> Result<bool> {
        let sql = "SELECT 1 FROM automation_runs WHERE task_id = ? AND swimlane_id = ? AND trigger = 'enter' AND started_at >= ? LIMIT 1";
        self.exists(sql, [task_id, swimlane_id, since.unwrap_or_default()])
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn has_skip_since(
        &self,
        automation_id: &str,
        task_id: &str,
        since: Option<&str>,
        detail: &str,
    ) -> Result<bool> {
        let sql = "SELECT 1 FROM automation_runs WHERE automation_id = ? AND task_id = ? AND status = 'skipped' AND detail = ? AND started_at >= ? LIMIT 1";
        self.exists(
            sql,
            [automation_id, task_id, detail, since.unwrap_or_default()],
        )
    }

    /// How often the automation ran for the task, since a person last moved it or it left Done.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn count_runs(&self, automation_id: &str, task_id: &str) -> Result<Number> {
        let count = first(
            self.connection,
            &COUNT_RUNS_SQL,
            [automation_id, task_id],
            |row| at(row, 0),
        )?;
        Ok(count.unwrap_or(Number::ZERO))
    }

    /// A task's last runs, the newest first. The original's own limit is [`TASK_RUNS_LISTED`].
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_task(&self, task_id: &str, limit: u32) -> Result<Vec<AutomationRun>> {
        self.runs("ar.task_id", task_id, limit)
    }

    /// An automation's last runs, the newest first. The original's own limit is [`AUTOMATION_RUNS_LISTED`].
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_automation(
        &self,
        automation_id: &str,
        limit: u32,
    ) -> Result<Vec<AutomationRun>> {
        self.runs("ar.automation_id", automation_id, limit)
    }

    /// Ends the runs that an earlier run of the app left open. Answers how many.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_stale_runs_interrupted(&self, started_before: &str) -> Result<usize> {
        let sql = "UPDATE automation_runs SET status = 'interrupted', finished_at = ? WHERE status = 'running' AND started_at < ?";
        Ok(run(
            self.connection,
            sql,
            [&self.stamps.now(), started_before],
        )?)
    }

    /// Deletes old runs, and keeps the newest `limit`, which is [`AUTOMATION_RUN_RETENTION`] in the app, and
    /// those something still reads. Answers how many were deleted.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn prune_to(&self, limit: u32, keep_workflow_ids: &[String]) -> Result<usize> {
        let keep = as_json(&keep_workflow_ids)?;
        Ok(run(self.connection, &PRUNE_SQL, (limit, keep))?)
    }

    /// The workflows whose runs are still needed at `now`, in milliseconds since 1970. `kept_elsewhere` is
    /// asked about one that lives in another project, with the project and the workflow.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn workflow_ids_keeping_runs(
        &self,
        now: i64,
        kept_elsewhere: impl Fn(&str, &str) -> bool,
    ) -> Result<Vec<String>> {
        type Member = (String, Option<String>, Option<String>, Option<String>);
        let sql =
            "SELECT DISTINCT task.workflow_id, task.workflow_project_id, workflow.state, workflow.finished_at
             FROM tasks task
             LEFT JOIN workflows workflow ON workflow.id = task.workflow_id
             WHERE task.workflow_id IS NOT NULL";
        let members: Vec<Member> = all(self.connection, sql, [], |row| {
            Ok((at(row, 0)?, at(row, 1)?, at(row, 2)?, at(row, 3)?))
        })?;
        let kept: IndexSet<String> = members
            .into_iter()
            .filter(|(workflow_id, home, state, finished_at)| match state {
                Some(state) => workflow_keeps_runs(state, finished_at.as_deref(), now),
                None => home
                    .as_deref()
                    .is_some_and(|home| kept_elsewhere(home, workflow_id)),
            })
            .map(|(workflow_id, ..)| workflow_id)
            .collect();
        Ok(kept.into_iter().collect())
    }

    fn runs(&self, owner: &str, id: &str, limit: u32) -> Result<Vec<AutomationRun>> {
        let sql =
            format!("{RUNS_WITH_CHECK_SQL} WHERE {owner} = ? ORDER BY ar.started_at DESC LIMIT ?");
        let mut runs = all(self.connection, &sql, (id, limit), read)?;
        // A trigger this version does not know, from a later one.
        runs.retain(|run| run.trigger.known().is_some());
        Ok(runs)
    }

    fn insert(&self, row: &TrackedRow<'_>) -> Result<String> {
        let id = self.stamps.new_id();
        let at = row.at.map_or_else(|| self.stamps.now(), str::to_owned);
        self.change(
            "INSERT INTO automation_runs
               (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, detail, attempts,
                started_at, finished_at, condition_met, condition_reason, background_call_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                id,
                row.automation_id,
                row.name,
                row.kind,
                row.task_id,
                row.swimlane_id,
                AutomationTrigger::TurnEnd.as_str(),
                row.status.as_str(),
                row.detail,
                row.attempts.get(),
                at,
                at,
                row.condition_met,
                row.reason,
                row.background_call_id,
            ],
        )?;
        Ok(id)
    }

    fn time(&self, sql: &str, values: impl Params) -> Result<Option<String>> {
        let time: Option<Option<String>> = first(self.connection, sql, values, |row| at(row, 0))?;
        Ok(time.flatten())
    }

    fn exists(&self, sql: &str, values: impl Params) -> Result<bool> {
        Ok(exists(self.connection, sql, values)?)
    }

    fn change(&self, sql: &str, values: impl Params) -> Result<()> {
        run(self.connection, sql, values)?;
        Ok(())
    }
}

fn recovery_id(task: WorkflowTask<'_>) -> String {
    format!("workflow-recovery:{}", task.workflow_id)
}

const fn without_workflow<'a>(task_id: &'a str, swimlane_id: &'a str) -> WorkflowTask<'a> {
    WorkflowTask {
        task_id,
        swimlane_id,
        workflow_id: "",
    }
}

/// A row with nothing said about it yet.
const fn tracked<'a>(
    kind: &'static str,
    automation_id: &'a str,
    task: WorkflowTask<'a>,
    status: AutomationRunStatus,
) -> TrackedRow<'a> {
    TrackedRow {
        kind,
        name: "",
        automation_id,
        task_id: task.task_id,
        swimlane_id: task.swimlane_id,
        status,
        detail: "",
        attempts: Number::ZERO,
        condition_met: None,
        reason: None,
        background_call_id: None,
        at: None,
    }
}

/// Whether a workflow's runs are still needed at `now`, in milliseconds since 1970.
#[must_use]
pub fn workflow_keeps_runs(state: &str, finished_at: Option<&str>, now: i64) -> bool {
    if state != WorkflowState::Done.as_str() {
        return true;
    }
    finished_at
        // This app writes the time, always in UTC.
        .and_then(|finished_at| js::parse_date(finished_at, &TimeZone::UTC))
        .is_none_or(|finished| now - finished < WORKFLOW_RUNS_KEPT_AFTER_DONE_MS)
}

fn read(row: &Row<'_>) -> rusqlite::Result<AutomationRun> {
    from_row!(row => AutomationRun {
        id, automation_id, automation_name, task_id, swimlane_id, trigger, status, detail, attempts,
        started_at, finished_at, condition_met, condition_reason, final_line_met, final_line_reason;
        r#type: column(row, "type")?,
        check: Some(read_check(row)?),
    })
}

/// The call that answered the run's condition. `None` when there was none, or its row was deleted.
fn read_check(row: &Row<'_>) -> rusqlite::Result<Option<AutomationRunCheck>> {
    let call_id: Option<String> = column(row, "background_call_id")?;
    let agent: Option<String> = column(row, "check_agent")?;
    let (Some(call_id), Some(agent)) = (call_id.filter(|id| !id.is_empty()), agent) else {
        return Ok(None);
    };
    let model: Option<String> = column(row, "check_model")?;
    let outcome: Option<OrUnknown<BackgroundCallOutcome>> = column(row, "check_outcome")?;
    let duration: Option<Number> = column(row, "check_duration_ms")?;
    let rows_answered: Option<Number> = column(row, "check_rows_answered")?;
    Ok(Some(AutomationRunCheck {
        call_id,
        agent,
        model_reported: model.is_some(),
        model: match model {
            Some(model) => Some(model),
            None => column(row, "check_requested_model")?,
        },
        effort: column(row, "check_effort")?,
        input_tokens: column(row, "check_input_tokens")?,
        cache_creation_input_tokens: column(row, "check_cache_creation_input_tokens")?,
        cache_read_input_tokens: column(row, "check_cache_read_input_tokens")?,
        output_tokens: column(row, "check_output_tokens")?,
        cost_usd: column(row, "check_cost_usd")?,
        duration_ms: duration.unwrap_or(Number::ZERO),
        outcome: outcome
            .and_then(|outcome| outcome.known())
            .unwrap_or(BackgroundCallOutcome::Failed)
            .into(),
        rows_answered: rows_answered.unwrap_or(Number::new(1.0)),
    }))
}
