//! Which session handed its context to which, across two agents (`handoff-repository.ts`).

use kangentic_database::Stamps;
use kangentic_shared_types::HandoffRecord;
use rusqlite::Connection;
use serde::Deserialize;

use crate::error::Result;
use crate::sql::{Row, all, first, from_row, run};

/// A handoff before it has an id and a time. The session it goes to is filled in once that agent starts.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HandoffInput {
    pub task_id: String,
    pub from_session_id: Option<String>,
    pub to_session_id: Option<String>,
    pub from_agent: String,
    pub to_agent: String,
    pub trigger: String,
    pub session_history_path: Option<String>,
}

pub struct HandoffRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

fn read(row: &Row<'_>) -> rusqlite::Result<HandoffRecord> {
    from_row!(row => HandoffRecord {
        id, task_id, from_session_id, to_session_id, from_agent, to_agent, trigger, session_history_path, created_at
    })
}

impl<'a> HandoffRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// # Errors
    /// When the task or a session is not there, or `SQLite` fails.
    pub fn insert(&self, input: HandoffInput) -> Result<HandoffRecord> {
        let record = HandoffRecord {
            id: self.stamps.new_id(),
            task_id: input.task_id,
            from_session_id: input.from_session_id,
            to_session_id: input.to_session_id,
            from_agent: input.from_agent,
            to_agent: input.to_agent,
            trigger: input.trigger,
            session_history_path: input.session_history_path,
            created_at: self.stamps.now(),
        };
        run(
            self.connection,
            "INSERT INTO handoffs (id, task_id, from_session_id, to_session_id, from_agent, to_agent, trigger, session_history_path, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            (
                &record.id,
                &record.task_id,
                &record.from_session_id,
                &record.to_session_id,
                &record.from_agent,
                &record.to_agent,
                &record.trigger,
                &record.session_history_path,
                &record.created_at,
            ),
        )?;
        Ok(record)
    }

    /// Fills in the session the context went to.
    ///
    /// # Errors
    /// When the session is not there, or `SQLite` fails.
    pub fn update_to_session(&self, handoff_id: &str, to_session_id: &str) -> Result<()> {
        let sql = "UPDATE handoffs SET to_session_id = ? WHERE id = ?";
        run(self.connection, sql, [to_session_id, handoff_id])?;
        Ok(())
    }

    /// A task's handoffs, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_by_task_id(&self, task_id: &str) -> Result<Vec<HandoffRecord>> {
        let sql = "SELECT * FROM handoffs WHERE task_id = ? ORDER BY created_at";
        Ok(all(self.connection, sql, [task_id], read)?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_latest_for_task(&self, task_id: &str) -> Result<Option<HandoffRecord>> {
        let sql = "SELECT * FROM handoffs WHERE task_id = ? ORDER BY created_at DESC LIMIT 1";
        Ok(first(self.connection, sql, [task_id], read)?)
    }

    /// Where a session's context went.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_from_session(&self, session_id: &str) -> Result<Option<HandoffRecord>> {
        let sql =
            "SELECT * FROM handoffs WHERE from_session_id = ? ORDER BY created_at DESC LIMIT 1";
        Ok(first(self.connection, sql, [session_id], read)?)
    }

    /// Where a session's context came from.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_to_session(&self, session_id: &str) -> Result<Option<HandoffRecord>> {
        let sql = "SELECT * FROM handoffs WHERE to_session_id = ? ORDER BY created_at DESC LIMIT 1";
        Ok(first(self.connection, sql, [session_id], read)?)
    }
}
