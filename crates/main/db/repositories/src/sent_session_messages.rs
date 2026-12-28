//! The messages one agent sent another (`sent-session-message-repository.ts`), with what became of each: it
//! arrived, it was refused, or it is held until the task has an agent again.

use jiff::Timestamp;
use kangentic_database::Stamps;
use kangentic_shared_types::{
    SentSessionMessage, SentSessionMessageAgent, SentSessionMessageStatus,
};
use rusqlite::{Connection, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::sql::{Row, all, at, column, first, from_row, places, run};

/// Who sent a message. All three are `None` when no agent did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldMessageCaller {
    pub caller_session_id: Option<String>,
    pub caller_task_id: Option<String>,
    pub caller_project_id: Option<String>,
}

/// A message that is held, and whether it has template words to fill in when it is sent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeldSessionMessage {
    #[serde(flatten)]
    pub message: SentSessionMessage,
    pub template: bool,
}

/// Whose messages [`SentSessionMessageRepository::newest_landed_at`] looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageTarget<'a> {
    /// A task's own agent, by its session.
    TaskAgent { session_id: &'a str },
    /// The task's Design agent, which has no session of its own.
    DesignAgent { task_id: &'a str },
}

const SELECT: &str = "SELECT id, session_id, task_id, agent, caller_session_id, caller_task_id, caller_project_id, message, status, error, created_at, template FROM session_messages_sent";

fn read(row: &Row<'_>) -> rusqlite::Result<SentSessionMessage> {
    from_row!(row => SentSessionMessage {
        id, session_id, task_id, agent, caller_session_id, caller_task_id, caller_project_id, message, status,
        error, created_at
    })
}

pub struct SentSessionMessageRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> SentSessionMessageRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// Records a message to a session of a task's agent. `None`, with nothing written, when the session has no
    /// row.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn insert(
        &self,
        session_id: &str,
        caller: &HeldMessageCaller,
        message: &str,
        status: SentSessionMessageStatus,
        error: Option<&str>,
    ) -> Result<Option<SentSessionMessage>> {
        let sql = "SELECT task_id FROM sessions WHERE id = ?";
        let task_id: Option<String> = first(self.connection, sql, [session_id], |row| at(row, 0))?;
        let Some(task_id) = task_id else {
            return Ok(None);
        };
        let row = SentSessionMessage {
            session_id: Some(session_id.to_owned()),
            error: error.map(str::to_owned),
            ..self.row(
                &task_id,
                SentSessionMessageAgent::Task,
                caller,
                message,
                status,
            )
        };
        self.write(&row, false)?;
        Ok(Some(row))
    }

    /// Records a message to a task's Design agent.
    ///
    /// # Errors
    /// When there is no such task, or `SQLite` fails.
    pub fn insert_for_design_agent(
        &self,
        task_id: &str,
        caller: &HeldMessageCaller,
        message: &str,
        status: SentSessionMessageStatus,
        error: Option<&str>,
    ) -> Result<SentSessionMessage> {
        let row = SentSessionMessage {
            error: error.map(str::to_owned),
            ..self.row(
                task_id,
                SentSessionMessageAgent::Design,
                caller,
                message,
                status,
            )
        };
        self.write(&row, false)?;
        Ok(row)
    }

    /// Holds a message for a task that has no agent running. `template` says it has template words that are
    /// filled in when it is sent.
    ///
    /// # Errors
    /// When there is no such task, or `SQLite` fails.
    pub fn insert_held(
        &self,
        task_id: &str,
        caller: &HeldMessageCaller,
        message: &str,
        template: bool,
    ) -> Result<SentSessionMessage> {
        let (agent, status) = (
            SentSessionMessageAgent::Task,
            SentSessionMessageStatus::Held,
        );
        let row = self.row(task_id, agent, caller, message, status);
        self.write(&row, template)?;
        Ok(row)
    }

    /// The messages held for a task, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_held_for_task(&self, task_id: &str) -> Result<Vec<HeldSessionMessage>> {
        let sql =
            format!("{SELECT} WHERE task_id = ? AND status = 'held' ORDER BY created_at, rowid");
        Ok(all(self.connection, &sql, [task_id], |row| {
            Ok(HeldSessionMessage {
                message: read(row)?,
                template: column(row, "template")?,
            })
        })?)
    }

    /// Held messages that a session got. One that is no longer held is passed over. Answers how many changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_delivered_from_hold(&self, ids: &[String], session_id: &str) -> Result<usize> {
        let assignments = "status = 'delivered_from_hold', session_id = ?, error = NULL";
        self.update_held(ids, assignments, session_id)
    }

    /// Held messages whose delivery began and did not finish. Answers how many changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_held_failed(&self, ids: &[String], error: &str) -> Result<usize> {
        self.update_held(ids, "status = 'failed', error = ?", error)
    }

    /// Clears every message still held for a task. Answers how many there were.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_cleared_for_task(&self, task_id: &str) -> Result<usize> {
        let sql = "UPDATE session_messages_sent SET status = 'cleared' WHERE task_id = ? AND status = 'held'";
        Ok(run(self.connection, sql, [task_id])?)
    }

    /// Every message sent to a session, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_session(&self, session_id: &str) -> Result<Vec<SentSessionMessage>> {
        let sql = format!("{SELECT} WHERE session_id = ? ORDER BY created_at, rowid");
        Ok(all(self.connection, &sql, [session_id], read)?)
    }

    /// Every message sent to any session of a task, held ones included, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_task(&self, task_id: &str) -> Result<Vec<SentSessionMessage>> {
        let sql = format!("{SELECT} WHERE task_id = ? ORDER BY created_at, rowid");
        Ok(all(self.connection, &sql, [task_id], read)?)
    }

    /// When the newest message that reached an agent arrived, in milliseconds since 1970. With a caller, only
    /// that caller's messages count.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn newest_landed_at(
        &self,
        target: MessageTarget<'_>,
        caller_session_id: Option<&str>,
    ) -> Result<Option<i64>> {
        let (condition, key) = match target {
            MessageTarget::TaskAgent { session_id } => ("session_id = ?", session_id),
            MessageTarget::DesignAgent { task_id } => ("task_id = ? AND agent = 'design'", task_id),
        };
        let caller = caller_session_id.filter(|caller| !caller.is_empty());
        let by_caller = caller.map_or("", |_| " AND caller_session_id = ?");
        let sql = format!(
            "SELECT created_at FROM session_messages_sent
             WHERE {condition} AND status IN ('delivered', 'queued'){by_caller}
             ORDER BY created_at DESC, rowid DESC LIMIT 1"
        );
        let values = [key].into_iter().chain(caller);
        let time: Option<String> = first(self.connection, &sql, params_from_iter(values), |row| {
            at(row, 0)
        })?;
        Ok(time
            .and_then(|time| time.parse::<Timestamp>().ok())
            .map(Timestamp::as_millisecond))
    }

    /// A new row with no session and no error.
    fn row(
        &self,
        task_id: &str,
        agent: SentSessionMessageAgent,
        caller: &HeldMessageCaller,
        message: &str,
        status: SentSessionMessageStatus,
    ) -> SentSessionMessage {
        SentSessionMessage {
            id: self.stamps.new_id(),
            session_id: None,
            task_id: task_id.to_owned(),
            agent: agent.into(),
            caller_session_id: caller.caller_session_id.clone(),
            caller_task_id: caller.caller_task_id.clone(),
            caller_project_id: caller.caller_project_id.clone(),
            message: message.to_owned(),
            status: status.into(),
            error: None,
            created_at: self.stamps.now(),
        }
    }

    fn write(&self, row: &SentSessionMessage, template: bool) -> Result<()> {
        run(
            self.connection,
            "INSERT INTO session_messages_sent (id, session_id, task_id, agent, caller_session_id, caller_task_id, caller_project_id, message, status, error, created_at, template)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                row.id,
                row.session_id,
                row.task_id,
                row.agent.as_str(),
                row.caller_session_id,
                row.caller_task_id,
                row.caller_project_id,
                row.message,
                row.status.as_str(),
                row.error,
                row.created_at,
                template,
            ],
        )?;
        Ok(())
    }

    fn update_held(&self, ids: &[String], assignments: &str, value: &str) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let places = places(ids.len());
        let sql = format!(
            "UPDATE session_messages_sent SET {assignments} WHERE status = 'held' AND id IN ({places})"
        );
        let values = [value].into_iter().chain(ids.iter().map(String::as_str));
        Ok(run(self.connection, &sql, params_from_iter(values))?)
    }
}
