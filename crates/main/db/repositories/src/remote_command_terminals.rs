//! The Command Terminals that run on a host (`remote-command-terminal-repository.ts`), those whose agent has no
//! conversation yet included.

use kangentic_shared_types::{Number, OrUnknown, PermissionMode};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::sql::{all, from_row, run};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCommandTerminalRecord {
    pub session_id: String,
    pub host_id: String,
    pub task_tag: String,
    pub slot: String,
    pub cwd: String,
    pub host_cwd: String,
    pub agent_name: String,
    pub agent_session_id: Option<String>,
    pub branch: Option<String>,
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
    pub used: Number,
    pub cols: Option<Number>,
    pub rows: Option<Number>,
}

pub struct RemoteCommandTerminalRepository<'a> {
    connection: &'a Connection,
}

impl<'a> RemoteCommandTerminalRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// # Errors
    /// When the session or its slot is recorded already, or `SQLite` fails.
    pub fn record(&self, record: &RemoteCommandTerminalRecord) -> Result<()> {
        run(
            self.connection,
            "INSERT INTO remote_command_terminals
               (session_id, host_id, task_tag, slot, cwd, host_cwd, agent_name, agent_session_id, branch, permission_mode, used, cols, rows)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            (
                &record.session_id,
                &record.host_id,
                &record.task_tag,
                &record.slot,
                &record.cwd,
                &record.host_cwd,
                &record.agent_name,
                &record.agent_session_id,
                &record.branch,
                record.permission_mode.as_ref().map(OrUnknown::as_str),
                record.used.get(),
                record.cols.map(Number::get),
                record.rows.map(Number::get),
            ),
        )?;
        Ok(())
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self) -> Result<Vec<RemoteCommandTerminalRecord>> {
        let sql = "SELECT * FROM remote_command_terminals";
        Ok(all(self.connection, sql, [], |row| {
            from_row!(row => RemoteCommandTerminalRecord {
                session_id, host_id, task_tag, slot, cwd, host_cwd, agent_name, agent_session_id, branch,
                permission_mode, used, cols, rows
            })
        })?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_conversation(&self, session_id: &str, agent_session_id: &str) -> Result<()> {
        let sql = "UPDATE remote_command_terminals SET agent_session_id = ? WHERE session_id = ?";
        run(self.connection, sql, [agent_session_id, session_id])?;
        Ok(())
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn end(&self, session_id: &str) -> Result<()> {
        let sql = "DELETE FROM remote_command_terminals WHERE session_id = ?";
        run(self.connection, sql, [session_id])?;
        Ok(())
    }
}
