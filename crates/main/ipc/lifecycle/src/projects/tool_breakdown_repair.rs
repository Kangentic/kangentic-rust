//! `tool-breakdown-repair.ts`: corrects, once for a project, the time of each tool that was saved while the events
//! of a tool were matched by its name.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::ToolBreakdownReplayResult;
use kangentic_database::{Stamps, write_transaction};
use kangentic_db_repositories::SessionRepository;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::{Connection, OptionalExtension};

use crate::app::{Failure, HANDLER_STEP, Reports};

/// `TOOL_BREAKDOWN_REPAIR_FLAG`: the key that is there once the repair is done.
pub const TOOL_BREAKDOWN_REPAIR_FLAG: &str = "tool_breakdown_duration_repair";
/// `TOOL_BREAKDOWN_REPAIR_RETRY`: the key with the sessions whose log could not be read.
pub const TOOL_BREAKDOWN_REPAIR_RETRY: &str = "tool_breakdown_duration_repair_retry";
const REPAIR_BATCH_SIZE: usize = 100;

/// Counts the tools of some sessions again from their logs. It gets the folder of the sessions, and their ids.
pub type ToolBreakdownReplay<'a> =
    &'a dyn Fn(
        &str,
        &[String],
    ) -> LocalBoxFuture<'static, Result<ToolBreakdownReplayResult, Failure>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ToolBreakdownRepairResult {
    pub completed: bool,
    pub scanned: usize,
    pub repaired: usize,
    pub unreadable: usize,
}

const SAVE_KEY: &str = "INSERT OR REPLACE INTO schema_meta (key, value) VALUES (?, ?)";

fn saved_value(database: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    database
        .query_row(
            "SELECT value FROM schema_meta WHERE key = ?",
            [key],
            |row| row.get(0),
        )
        .optional()
}

/// `toolBreakdownRepairRan`
///
/// # Errors
/// When the database cannot be read.
pub fn tool_breakdown_repair_ran(database: &Connection) -> rusqlite::Result<bool> {
    saved_value(database, TOOL_BREAKDOWN_REPAIR_FLAG).map(|value| value.is_some())
}

/// The sessions an earlier repair could not read. `None` for a list that is not whole.
fn retry_ids(database: &Connection) -> rusqlite::Result<Option<Vec<String>>> {
    let saved = saved_value(database, TOOL_BREAKDOWN_REPAIR_RETRY)?;
    Ok(saved.and_then(|value| serde_json::from_str(&value).ok()))
}

/// The database of the project to repair. It is not held while a log is read.
#[derive(Clone)]
pub struct ToolBreakdownRepair {
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
    pub reports: Rc<dyn Reports>,
}

impl ToolBreakdownRepair {
    /// The database as it was at the start. A project that was removed meanwhile gets no new one.
    fn kept(&self, project_id: &str) -> Result<Database, Failure> {
        let database = self.databases.open(project_id);
        Ok(database.ok_or(WorkflowError::DatabaseClosed)?)
    }

    /// `repairToolBreakdownDurations`
    ///
    /// # Errors
    /// When the database cannot be read at the start. A later failure is in the answer.
    pub async fn repair(
        &self,
        project_id: &str,
        sessions_folder: &str,
        replay: ToolBreakdownReplay<'_>,
    ) -> Result<ToolBreakdownRepairResult, Failure> {
        let record_ids = {
            let database = self.databases.get(project_id)?;
            if tool_breakdown_repair_ran(&database)? {
                return Ok(ToolBreakdownRepairResult {
                    completed: true,
                    scanned: 0,
                    repaired: 0,
                    unreadable: 0,
                });
            }
            match retry_ids(&database)? {
                Some(ids) => ids,
                None => SessionRepository::new(&database, &*self.stamps)
                    .list_tool_breakdown_record_ids()?,
            }
        };
        let mut unreadable = Vec::new();
        let mut repaired = 0;
        for (index, batch) in record_ids.chunks(REPAIR_BATCH_SIZE).enumerate() {
            match self
                .repair_batch(project_id, sessions_folder, batch, replay)
                .await
            {
                Ok((patched, unread)) => {
                    repaired += patched;
                    unreadable.extend(unread);
                }
                Err(error) => {
                    self.report(&error, "tool_breakdown_batch");
                    return Ok(ToolBreakdownRepairResult {
                        completed: false,
                        scanned: index * REPAIR_BATCH_SIZE,
                        repaired,
                        unreadable: unreadable.len(),
                    });
                }
            }
        }
        let finished = self.finish(project_id, &unreadable);
        if let Err(error) = &finished {
            self.report(error, "tool_breakdown_flag");
        }
        Ok(ToolBreakdownRepairResult {
            completed: finished.is_ok() && unreadable.is_empty(),
            scanned: record_ids.len(),
            repaired,
            unreadable: unreadable.len(),
        })
    }

    fn report(&self, error: &Failure, step: &'static str) {
        let tags = [("area", "session_metrics"), ("step", step)];
        self.reports.report(HANDLER_STEP, &**error, &tags, &[]);
    }

    /// How many were corrected, and which logs could not be read.
    async fn repair_batch(
        &self,
        project_id: &str,
        sessions_folder: &str,
        batch: &[String],
        replay: ToolBreakdownReplay<'_>,
    ) -> Result<(usize, Vec<String>), Failure> {
        let replayed = replay(sessions_folder, batch).await?;
        let database = self.kept(project_id)?;
        let patched = write_transaction(&database, |connection| {
            let sessions = SessionRepository::new(connection, &*self.stamps);
            let mut patched = 0;
            for id in batch {
                if let Some(rows) = replayed.breakdowns.get(id)
                    && sessions.patch_tool_breakdown_durations(id, rows)?
                {
                    patched += 1;
                }
            }
            Ok::<_, Failure>(patched)
        })?;
        Ok((patched, replayed.unreadable))
    }

    /// Writes down that it is done, or which sessions to try again.
    fn finish(&self, project_id: &str, unreadable: &[String]) -> Result<(), Failure> {
        let database = self.kept(project_id)?;
        if !unreadable.is_empty() {
            let ids = serde_json::to_string(unreadable)?;
            database.execute(SAVE_KEY, [TOOL_BREAKDOWN_REPAIR_RETRY, &ids])?;
            return Ok(());
        }
        write_transaction(&database, |connection| {
            connection.execute(SAVE_KEY, [TOOL_BREAKDOWN_REPAIR_FLAG, &self.stamps.now()])?;
            connection.execute(
                "DELETE FROM schema_meta WHERE key = ?",
                [TOOL_BREAKDOWN_REPAIR_RETRY],
            )?;
            Ok(())
        })
    }
}

impl std::fmt::Debug for ToolBreakdownRepair {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ToolBreakdownRepair")
            .finish_non_exhaustive()
    }
}
