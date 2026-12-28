//! Which column a task was in and when (`task-move-repository.ts`). The task repository writes the moves, and
//! this one reads them.

use indexmap::IndexMap;
use kangentic_shared_types::{Number, OrUnknown, TaskMoveRecord, TaskMoveRecordOrigin};
use rusqlite::{Connection, params};
use serde::Serialize;

use crate::error::Result;
use crate::sql::{Row, all, at, exists, first, from_row};

/// A task's stay in the column it is in: when it came, how, and from where.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskVisit {
    pub at: String,
    pub origin: OrUnknown<TaskMoveRecordOrigin>,
    pub from_swimlane_id: Option<String>,
}

/// A task in a column that limits how many agents run in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CappedColumnTask {
    pub task_id: String,
    pub swimlane_id: String,
    pub swimlane_name: String,
    pub max_agents: Number,
    pub position: Number,
}

/// Through which columns the last finished tasks went.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FinishedColumnVisits {
    /// How many finished tasks were looked at.
    pub finished: Number,
    /// Of those, how many were in each column.
    pub visits: IndexMap<String, Number>,
}

fn read_visit(row: &Row<'_>) -> rusqlite::Result<TaskVisit> {
    from_row!(row => TaskVisit { at, origin, from_swimlane_id })
}

fn read_move(row: &Row<'_>) -> rusqlite::Result<TaskMoveRecord> {
    from_row!(row => TaskMoveRecord { id, task_id, from_swimlane_id, to_swimlane_id, origin, reason, at })
}

pub struct TaskMoveRepository<'a> {
    connection: &'a Connection,
}

impl<'a> TaskMoveRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// The tasks in columns that limit their agents. Archived tasks are left out.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_capped_column_tasks(&self) -> Result<Vec<CappedColumnTask>> {
        let sql = "
            SELECT tasks.id, tasks.swimlane_id, swimlanes.name, swimlanes.max_agents, tasks.position
            FROM tasks
            JOIN swimlanes ON swimlanes.id = tasks.swimlane_id
            WHERE swimlanes.max_agents >= 1 AND tasks.archived_at IS NULL";
        Ok(all(self.connection, sql, [], |row| {
            Ok(CappedColumnTask {
                task_id: at(row, 0)?,
                swimlane_id: at(row, 1)?,
                swimlane_name: at(row, 2)?,
                max_agents: at(row, 3)?,
                position: at(row, 4)?,
            })
        })?)
    }

    /// When the task last came to the column.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn visit_started_at(&self, task_id: &str, swimlane_id: &str) -> Result<Option<String>> {
        Ok(self
            .current_visit(task_id, swimlane_id)?
            .map(|visit| visit.at))
    }

    /// The task's latest move to the column.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn current_visit(&self, task_id: &str, swimlane_id: &str) -> Result<Option<TaskVisit>> {
        let sql = "SELECT at, origin, from_swimlane_id FROM task_moves WHERE task_id = ? AND to_swimlane_id = ? ORDER BY at DESC, rowid DESC LIMIT 1";
        Ok(first(
            self.connection,
            sql,
            [task_id, swimlane_id],
            read_visit,
        )?)
    }

    /// Whether the task was ever moved to a column other than this one.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn has_entered_other_lane(&self, task_id: &str, swimlane_id: &str) -> Result<bool> {
        let sql = "SELECT 1 FROM task_moves WHERE task_id = ? AND to_swimlane_id != ? LIMIT 1";
        Ok(exists(self.connection, sql, [task_id, swimlane_id])?)
    }

    /// The column the task was in at a time.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn column_at(&self, task_id: &str, time: &str) -> Result<Option<String>> {
        let sql = "SELECT to_swimlane_id FROM task_moves WHERE task_id = ? AND at <= ? ORDER BY at DESC, rowid DESC LIMIT 1";
        Ok(first(self.connection, sql, [task_id, time], |row| {
            at(row, 0)
        })?)
    }

    /// The columns that the last `limit` tasks moved to Done went through.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn recent_finished_column_visits(
        &self,
        done_swimlane_id: &str,
        limit: Number,
    ) -> Result<FinishedColumnVisits> {
        const FINISHED: &str = "SELECT task_id FROM task_moves WHERE to_swimlane_id = ? GROUP BY task_id ORDER BY MAX(at) DESC LIMIT ?";
        let limit = limit.get();
        let sql = format!("SELECT COUNT(*) FROM ({FINISHED})");
        let finished: Option<Number> = first(
            self.connection,
            &sql,
            params![done_swimlane_id, limit],
            |row| at(row, 0),
        )?;
        let sql = format!(
            "WITH finished AS ({FINISHED})
             SELECT moves.to_swimlane_id, COUNT(DISTINCT moves.task_id)
             FROM task_moves moves JOIN finished ON finished.task_id = moves.task_id
             GROUP BY moves.to_swimlane_id"
        );
        let visits: Vec<(String, Number)> = all(
            self.connection,
            &sql,
            params![done_swimlane_id, limit],
            |row| Ok((at(row, 0)?, at(row, 1)?)),
        )?;
        Ok(FinishedColumnVisits {
            finished: finished.unwrap_or(Number::ZERO),
            visits: visits.into_iter().collect(),
        })
    }

    /// Every move of a task, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_task(&self, task_id: &str) -> Result<Vec<TaskMoveRecord>> {
        let sql = "SELECT * FROM task_moves WHERE task_id = ? ORDER BY at ASC, rowid ASC";
        Ok(all(self.connection, sql, [task_id], read_move)?)
    }
}
