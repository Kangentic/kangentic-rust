//! The conversations of a project's Command Terminals (`command-terminal-history-repository.ts`): those that
//! are open, and the ones its Earlier conversations list.

use std::collections::HashSet;

use kangentic_database::Stamps;
use kangentic_shared_types::Number;
use rusqlite::{Connection, Params, params};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::sql::{Row, all, column_of_all, exists, first, from_row, run};

/// A stored conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CommandTerminalHistoryRow {
    /// The agent's own id of the conversation.
    pub agent_session_id: String,
    pub agent_name: String,
    pub label: Option<String>,
    pub first_prompt: Option<String>,
    pub cwd: String,
    pub started_at: String,
    /// When the user first typed in it. `None` for one that was opened and never used.
    pub touched_at: Option<String>,
    /// `None` while its terminal is open.
    pub ended_at: Option<String>,
    pub updated_at: String,
    pub cli_target: Option<String>,
    /// Whether the user gave it its name. The original has 1 for this.
    pub named_by_user: bool,
    pub slot: Option<String>,
    pub task_tag: Option<String>,
    pub last_pty_cols: Option<Number>,
    pub last_pty_rows: Option<Number>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// How wide and high a terminal is, in characters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TerminalGrid {
    pub cols: Number,
    pub rows: Number,
}

/// A conversation that a terminal has just opened.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordConversationInput {
    pub agent_session_id: String,
    pub agent_name: String,
    pub cwd: String,
    pub label: Option<String>,
    /// Whether the user has typed in it.
    pub touched: bool,
    pub cli_target: Option<String>,
    pub slot: Option<String>,
    pub task_tag: Option<String>,
    pub grid: Option<TerminalGrid>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

const SELECT: &str = "SELECT agent_session_id, agent_name, label, first_prompt, cwd, started_at, touched_at, ended_at, updated_at, cli_target, named_by_user, slot, task_tag, last_pty_cols, last_pty_rows, model, effort FROM command_terminal_history";

fn read(row: &Row<'_>) -> rusqlite::Result<CommandTerminalHistoryRow> {
    from_row!(row => CommandTerminalHistoryRow {
        agent_session_id, agent_name, label, first_prompt, cwd, started_at, touched_at, ended_at, updated_at,
        cli_target, named_by_user, slot, task_tag, last_pty_cols, last_pty_rows, model, effort
    })
}

pub struct CommandTerminalHistoryRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> CommandTerminalHistoryRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// Records a conversation as open. A known one keeps its name and its first use. Of the rest, a value that
    /// is `None` here keeps the stored one, except `cli_target`.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_conversation(&self, entry: &RecordConversationInput) -> Result<()> {
        let now = self.stamps.now();
        self.change(
            "INSERT INTO command_terminal_history (agent_session_id, agent_name, label, first_prompt, cwd, started_at, touched_at, ended_at, updated_at, cli_target, named_by_user, slot, task_tag, last_pty_cols, last_pty_rows, model, effort)
             VALUES (?, ?, ?, NULL, ?, ?, ?, NULL, ?, ?, 0, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(agent_session_id) DO UPDATE SET
               agent_name = excluded.agent_name,
               cwd = excluded.cwd,
               label = COALESCE(command_terminal_history.label, excluded.label),
               touched_at = COALESCE(command_terminal_history.touched_at, excluded.touched_at),
               ended_at = NULL,
               updated_at = excluded.updated_at,
               cli_target = excluded.cli_target,
               slot = COALESCE(excluded.slot, command_terminal_history.slot),
               task_tag = COALESCE(excluded.task_tag, command_terminal_history.task_tag),
               last_pty_cols = COALESCE(excluded.last_pty_cols, command_terminal_history.last_pty_cols),
               last_pty_rows = COALESCE(excluded.last_pty_rows, command_terminal_history.last_pty_rows),
               model = COALESCE(excluded.model, command_terminal_history.model),
               effort = COALESCE(excluded.effort, command_terminal_history.effort)",
            params![
                entry.agent_session_id,
                entry.agent_name,
                entry.label,
                entry.cwd,
                now,
                entry.touched.then_some(&now),
                now,
                entry.cli_target,
                entry.slot,
                entry.task_tag,
                entry.grid.map(|grid| grid.cols.get()),
                entry.grid.map(|grid| grid.rows.get()),
                entry.model,
                entry.effort,
            ],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_grid(&self, agent_session_id: &str, grid: TerminalGrid) -> Result<()> {
        self.change(
            "UPDATE command_terminal_history SET last_pty_cols = ?, last_pty_rows = ? WHERE agent_session_id = ?",
            (grid.cols.get(), grid.rows.get(), agent_session_id),
        )
    }

    /// Records the model and effort the agent runs with. A value that is `None` keeps the stored one.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_runtime_settings(
        &self,
        agent_session_id: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<()> {
        self.change(
            "UPDATE command_terminal_history SET model = COALESCE(?, model), effort = COALESCE(?, effort) WHERE agent_session_id = ?",
            (model, effort, agent_session_id),
        )
    }

    /// The user typed in the conversation.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_touched(&self, agent_session_id: &str) -> Result<()> {
        let now = self.stamps.now();
        self.change(
            "UPDATE command_terminal_history SET touched_at = COALESCE(touched_at, ?), updated_at = ? WHERE agent_session_id = ?",
            [now.as_str(), now.as_str(), agent_session_id],
        )
    }

    /// Names a conversation. Once `named_by_user` was true it stays true.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_label(
        &self,
        agent_session_id: &str,
        label: Option<&str>,
        named_by_user: bool,
    ) -> Result<()> {
        self.change(
            "UPDATE command_terminal_history SET label = ?, named_by_user = MAX(named_by_user, ?) WHERE agent_session_id = ?",
            (label, named_by_user, agent_session_id),
        )
    }

    /// Records the first message, if there is none yet.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_first_prompt(&self, agent_session_id: &str, first_prompt: &str) -> Result<()> {
        self.change(
            "UPDATE command_terminal_history SET first_prompt = COALESCE(first_prompt, ?) WHERE agent_session_id = ?",
            [first_prompt, agent_session_id],
        )
    }

    /// The conversation's terminal closed, at `ended_at` or now. One that was never used is deleted.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_ended(&self, agent_session_id: &str, ended_at: Option<&str>) -> Result<()> {
        let ended_at = ended_at.map_or_else(|| self.stamps.now(), str::to_owned);
        self.change(
            "DELETE FROM command_terminal_history WHERE agent_session_id = ? AND touched_at IS NULL",
            [agent_session_id],
        )?;
        self.change(
            "UPDATE command_terminal_history SET ended_at = ?, updated_at = ? WHERE agent_session_id = ?",
            [ended_at.as_str(), ended_at.as_str(), agent_session_id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn delete(&self, agent_session_id: &str) -> Result<()> {
        self.change(
            "DELETE FROM command_terminal_history WHERE agent_session_id = ?",
            [agent_session_id],
        )
    }

    /// Deletes the conversations that were never used and never closed, except those in `live`.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_unused_except(&self, live: &HashSet<String>) -> Result<()> {
        let sql = "SELECT agent_session_id FROM command_terminal_history WHERE touched_at IS NULL AND ended_at IS NULL";
        for id in column_of_all::<String>(self.connection, sql, [])? {
            if !live.contains(&id) {
                self.delete(&id)?;
            }
        }
        Ok(())
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get(&self, agent_session_id: &str) -> Result<Option<CommandTerminalHistoryRow>> {
        let sql = format!("{SELECT} WHERE agent_session_id = ?");
        Ok(first(self.connection, &sql, [agent_session_id], read)?)
    }

    /// Every conversation that was used, the latest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_used(&self) -> Result<Vec<CommandTerminalHistoryRow>> {
        let sql = format!(
            "{SELECT} WHERE touched_at IS NOT NULL ORDER BY COALESCE(ended_at, updated_at) DESC, rowid DESC"
        );
        Ok(all(self.connection, &sql, [], read)?)
    }

    /// The conversations that were used and are still open, the latest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_open_used(&self) -> Result<Vec<CommandTerminalHistoryRow>> {
        let sql = format!(
            "{SELECT} WHERE touched_at IS NOT NULL AND ended_at IS NULL ORDER BY updated_at DESC, rowid DESC"
        );
        Ok(all(self.connection, &sql, [], read)?)
    }

    /// Whether the conversation is a task's or a workflow's, so a Command Terminal must not list it.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn is_owned_elsewhere(&self, agent_session_id: &str) -> Result<bool> {
        let of_a_task = "SELECT 1 FROM sessions WHERE agent_session_id = ? LIMIT 1";
        let of_a_workflow = "SELECT 1 FROM workflows WHERE agent_session_id = ? LIMIT 1";
        Ok(exists(self.connection, of_a_task, [agent_session_id])?
            || exists(self.connection, of_a_workflow, [agent_session_id])?)
    }

    fn change(&self, sql: &str, values: impl Params) -> Result<()> {
        run(self.connection, sql, values)?;
        Ok(())
    }
}
