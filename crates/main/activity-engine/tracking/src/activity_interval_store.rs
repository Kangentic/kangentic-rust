//! When each session worked and when it waited, as rows of a project's `session_activity_intervals`.

use std::collections::HashSet;
use std::hash::BuildHasher;

use jiff::tz::TimeZone;
use kangentic_shared_domain::activity_engine::ActivityDisposition;
use kangentic_shared_types::{
    ActivityState, ActivityStatsSnapshotRecentTransitionReasonKind as ReasonKind, Number,
    OrUnknown, StringEnum,
};
use rusqlite::{Connection, Row, ToSql, params};
use serde::{Deserialize, Serialize};

use crate::local_time::{InvalidTime, iso_text, parse_date};

/// Why an interval could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum IntervalError {
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Time(#[from] InvalidTime),
    /// The project's database did not open.
    #[error(transparent)]
    Unopened(Box<dyn std::error::Error>),
}

/// Whose work an interval is: the task's own agent, or the Design agent that draws for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IntervalAgent {
    #[default]
    Task,
    Design,
}

impl IntervalAgent {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Design => "design",
        }
    }
}

/// An interval that starts now.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenIntervalInput {
    pub session_id: String,
    pub task_id: Option<String>,
    pub disposition: ActivityDisposition,
    pub state: ActivityState,
    pub previous_state: ActivityState,
    pub enter_trigger: String,
    pub started_ms: Number,
    pub reason_kind: Option<ReasonKind>,
    #[serde(default)]
    pub agent: IntervalAgent,
}

/// One row. An interval that still runs has no end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionActivityInterval {
    pub id: i64,
    pub session_id: String,
    pub task_id: Option<String>,
    pub disposition: OrUnknown<ActivityDisposition>,
    pub state: OrUnknown<ActivityState>,
    pub previous_state: OrUnknown<ActivityState>,
    pub enter_trigger: String,
    pub started_ms: Number,
    pub started_at: String,
    pub ended_ms: Option<Number>,
    pub ended_at: Option<String>,
    pub duration_ms: Option<Number>,
    pub exit_trigger: Option<String>,
    pub recorded_at: String,
    pub reason_kind: Option<String>,
    pub agent: IntervalAgent,
}

/// How long the agents worked and waited in a span of time.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityTotals {
    pub active_ms: Number,
    pub waiting_ms: Number,
    pub sessions_covered: Number,
}

fn number(row: &Row<'_>, column: &str) -> rusqlite::Result<Number> {
    row.get::<_, f64>(column).map(Number::new)
}

fn text_of<T: StringEnum>(row: &Row<'_>, column: &str) -> rusqlite::Result<OrUnknown<T>> {
    let text: String = row.get(column)?;
    Ok(OrUnknown::from_text(&text))
}

fn to_interval(row: &Row<'_>) -> rusqlite::Result<SessionActivityInterval> {
    let agent: Option<String> = row.get("agent")?;
    Ok(SessionActivityInterval {
        id: row.get("id")?,
        session_id: row.get("session_id")?,
        task_id: row.get("task_id")?,
        disposition: text_of(row, "disposition")?,
        state: text_of(row, "state")?,
        previous_state: text_of(row, "previous_state")?,
        enter_trigger: row.get("enter_trigger")?,
        started_ms: number(row, "started_ms")?,
        started_at: row.get("started_at")?,
        ended_ms: row.get::<_, Option<f64>>("ended_ms")?.map(Number::new),
        ended_at: row.get("ended_at")?,
        duration_ms: row.get::<_, Option<f64>>("duration_ms")?.map(Number::new),
        exit_trigger: row.get("exit_trigger")?,
        recorded_at: row.get("recorded_at")?,
        reason_kind: row.get("reason_kind")?,
        agent: if agent.as_deref() == Some(IntervalAgent::Design.as_str()) {
            IntervalAgent::Design
        } else {
            IntervalAgent::Task
        },
    })
}

/// The intervals of one project's database.
#[derive(Debug, Clone, Copy)]
pub struct ActivityIntervalStore<'db> {
    db: &'db Connection,
}

impl<'db> ActivityIntervalStore<'db> {
    #[must_use]
    pub const fn new(db: &'db Connection) -> Self {
        Self { db }
    }

    /// Writes what `work` writes in one go, so that the disk is asked once. When `work` fails, what it wrote before
    /// that stays. When the database cannot keep it, nothing of it does.
    ///
    /// # Errors
    /// When `work` fails, or the database cannot be written.
    pub fn in_one_go(
        &self,
        work: impl FnOnce() -> Result<(), IntervalError>,
    ) -> Result<(), IntervalError> {
        if !self.db.is_autocommit() {
            return work();
        }
        let writing = self.db.unchecked_transaction()?;
        let done = work();
        let kept = writing.commit();
        done?;
        Ok(kept?)
    }

    /// `recorded_at` is the time now, as `toISOString()` writes it.
    ///
    /// # Errors
    /// When the start is no valid time, or the row cannot be written.
    pub fn open_interval(
        &self,
        input: &OpenIntervalInput,
        recorded_at: &str,
    ) -> Result<(), IntervalError> {
        self.db
            .prepare_cached(
                "INSERT INTO session_activity_intervals
                   (session_id, task_id, disposition, state, previous_state, enter_trigger, started_ms, started_at, recorded_at, reason_kind, agent)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                input.session_id,
                input.task_id,
                input.disposition.as_str(),
                input.state.as_str(),
                input.previous_state.as_str(),
                input.enter_trigger,
                input.started_ms.get(),
                iso_text(input.started_ms.get())?,
                recorded_at,
                input.reason_kind.map(StringEnum::as_str),
                input.agent.as_str(),
            ])?;
        Ok(())
    }

    /// # Errors
    /// When the database cannot be read.
    pub fn has_open_interval(&self, session_id: &str) -> Result<bool, IntervalError> {
        Ok(self
            .db
            .prepare_cached(
                "SELECT 1 FROM session_activity_intervals WHERE session_id = ? AND ended_ms IS NULL LIMIT 1",
            )?
            .exists([session_id])?)
    }

    /// Ends the session's running interval, and does nothing when there is none.
    ///
    /// # Errors
    /// When the end is no valid time, or the row cannot be written.
    pub fn close_open_interval(
        &self,
        session_id: &str,
        ended_ms: f64,
        exit_trigger: &str,
    ) -> Result<(), IntervalError> {
        self.db
            .prepare_cached(
                "UPDATE session_activity_intervals
                   SET ended_ms = ?, ended_at = ?, duration_ms = ? - started_ms, exit_trigger = ?
                 WHERE session_id = ? AND ended_ms IS NULL",
            )?
            .execute(params![
                ended_ms,
                iso_text(ended_ms)?,
                ended_ms,
                exit_trigger,
                session_id
            ])?;
        Ok(())
    }

    /// Ends what the last quit or crash left running, for every session that is not in `live`, and says how
    /// many rows that was. An interval ends when its session did, or where it began when nobody knows. An end
    /// written without a zone is one in `zone`, the computer's own.
    ///
    /// # Errors
    /// When the database cannot be read or written. The rows before that one stay ended.
    pub fn close_intervals_left_open(
        &self,
        live: &HashSet<String, impl BuildHasher>,
        zone: &TimeZone,
    ) -> Result<usize, IntervalError> {
        struct LeftOpen {
            id: i64,
            session_id: String,
            started_ms: f64,
            suspended_at: Option<String>,
            exited_at: Option<String>,
        }
        let left_open: Vec<LeftOpen> = self
            .db
            .prepare(
                "SELECT intervals.id, intervals.session_id, intervals.started_ms, sessions.suspended_at, sessions.exited_at
                   FROM session_activity_intervals intervals
                   LEFT JOIN sessions ON sessions.id = intervals.session_id
                  WHERE intervals.ended_ms IS NULL",
            )?
            .query_map([], |row| {
                Ok(LeftOpen {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    started_ms: row.get(2)?,
                    suspended_at: row.get(3)?,
                    exited_at: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut close = self.db.prepare(
            "UPDATE session_activity_intervals
                SET ended_ms = ?, ended_at = ?, duration_ms = ? - started_ms, exit_trigger = ?
              WHERE id = ? AND ended_ms IS NULL",
        )?;
        let mut closed = 0;
        for row in left_open {
            if live.contains(&row.session_id) {
                continue;
            }
            let session_end = row
                .suspended_at
                .or(row.exited_at)
                .map_or(f64::NAN, |text| parse_date(&text, zone));
            let ended_ms = if session_end >= row.started_ms {
                session_end
            } else {
                row.started_ms
            };
            let trigger = if session_end.is_nan() {
                "app-crash"
            } else {
                "app-quit"
            };
            closed += close.execute(params![
                ended_ms,
                iso_text(ended_ms)?,
                ended_ms,
                trigger,
                row.id
            ])?;
        }
        Ok(closed)
    }

    /// The task's intervals of one of its agents, oldest first.
    ///
    /// # Errors
    /// When the database cannot be read.
    pub fn for_task(
        &self,
        task_id: &str,
        agent: IntervalAgent,
    ) -> Result<Vec<SessionActivityInterval>, IntervalError> {
        self.intervals(
            "SELECT * FROM session_activity_intervals WHERE task_id = ? AND agent = ? ORDER BY started_ms ASC",
            &[&task_id, &agent.as_str()],
        )
    }

    /// The session's intervals, oldest first.
    ///
    /// # Errors
    /// When the database cannot be read.
    pub fn for_session(
        &self,
        session_id: &str,
    ) -> Result<Vec<SessionActivityInterval>, IntervalError> {
        self.intervals(
            "SELECT * FROM session_activity_intervals WHERE session_id = ? ORDER BY started_ms ASC",
            &[&session_id],
        )
    }

    fn intervals(
        &self,
        sql: &str,
        values: &[&dyn ToSql],
    ) -> Result<Vec<SessionActivityInterval>, IntervalError> {
        let mut statement = self.db.prepare(sql)?;
        let rows = statement.query_map(values, to_interval)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What the task agents did in the ended intervals that began from `since_ms` on and before `until_ms`.
    ///
    /// # Errors
    /// When the database cannot be read.
    pub fn activity_totals(
        &self,
        since_ms: Option<f64>,
        until_ms: Option<f64>,
    ) -> Result<ActivityTotals, IntervalError> {
        let mut sql = "SELECT COALESCE(SUM(CASE WHEN disposition = 'active' THEN duration_ms ELSE 0 END), 0) AS active_ms,
                  COALESCE(SUM(CASE WHEN disposition = 'idle' THEN duration_ms ELSE 0 END), 0) AS waiting_ms,
                  COUNT(DISTINCT session_id) AS sessions_covered
             FROM session_activity_intervals
            WHERE duration_ms IS NOT NULL AND agent = 'task'"
            .to_owned();
        for (clause, bound) in [
            (" AND started_ms >= ?", since_ms),
            (" AND started_ms < ?", until_ms),
        ] {
            if bound.is_some() {
                sql.push_str(clause);
            }
        }
        let bounds = rusqlite::params_from_iter(since_ms.into_iter().chain(until_ms));
        Ok(self.db.prepare(&sql)?.query_row(bounds, |row| {
            Ok(ActivityTotals {
                active_ms: number(row, "active_ms")?,
                waiting_ms: number(row, "waiting_ms")?,
                sessions_covered: number(row, "sessions_covered")?,
            })
        })?)
    }
}

/// Ends what the last quit or crash left running, once for each project. The app keeps one of these for as
/// long as it runs.
#[derive(Debug, Default)]
pub struct IntervalSweep {
    swept: HashSet<String>,
}

impl IntervalSweep {
    /// A failure is logged and not tried again.
    pub fn run(
        &mut self,
        project_id: &str,
        db: &Connection,
        live: &HashSet<String, impl BuildHasher>,
        zone: &TimeZone,
    ) {
        if !self.swept.insert(project_id.to_owned()) {
            return;
        }
        match ActivityIntervalStore::new(db).close_intervals_left_open(live, zone) {
            Ok(0) => {}
            Ok(closed) => tracing::info!(
                "[activity-intervals] Closed {closed} activity interval(s) left open by the last quit or crash."
            ),
            Err(error) => tracing::warn!(
                "[activity-intervals] Could not close the activity intervals left open: {error}"
            ),
        }
    }
}
