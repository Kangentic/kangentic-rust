//! The sessions of a project's tasks (`session-repository.ts` and `session-own-record.ts`): one row for each time
//! an agent was started, with its state, its numbers, and what the app still owes it.

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::{
    Number, PerToolStat, SessionRecord, SessionRecordStatus, SessionSummary, StartBlockedReason,
    SuspendedBy,
};
use rusqlite::types::Value;
use rusqlite::{Connection, Params, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::command_terminal_history::TerminalGrid;
use crate::error::{RepositoryError, Result, as_json, not_json};
use crate::session_marks::{
    CarriedOwnerTurn, HELD_PAUSE_SOURCES, OwedMessage, StoredTurnPosition,
    parse_carried_owner_turn, parse_stored_turn_position, serialize_owed_messages,
};
use crate::sql::{Row, all, at, column, column_of_all, exists, first, from_row, places, run};
use crate::tool_breakdowns::{
    MergeToolBreakdowns, StoredBreakdown, ToolCallTotals, parse_tool_breakdown,
};
use crate::usage_history::UsageHistoryGitStatsInput;

/// A session that is about to start, or to wait for its turn to.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SessionInput {
    pub id: String,
    pub task_id: String,
    pub session_type: String,
    pub isolated_swimlane_id: Option<String>,
    pub agent_session_id: Option<String>,
    pub command: String,
    pub cwd: String,
    pub permission_mode: Option<String>,
    pub prompt: Option<String>,
    pub status: SessionRecordStatus,
    pub exit_code: Option<Number>,
    pub started_at: String,
    pub suspended_at: Option<String>,
    pub exited_at: Option<String>,
    pub suspended_by: Option<SuspendedBy>,
    pub cli_target: Option<String>,
    pub start_head_sha: Option<String>,
    /// `None` takes the one of the latest session with the same conversation.
    pub transcript_path: Option<String>,
    pub account_id: Option<String>,
}

/// What a change of status writes besides the status. A `None` leaves its column as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StatusChange<'a> {
    pub exit_code: Option<Number>,
    pub suspended_at: Option<&'a str>,
    pub exited_at: Option<&'a str>,
    /// `Some(None)` clears it.
    pub suspended_by: Option<Option<SuspendedBy>>,
    /// Forgets the agent's conversation.
    pub clear_agent_session_id: bool,
}

/// The model and effort a session runs with. An outer `None` leaves its column as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppliedSettings<'a> {
    pub model: Option<Option<&'a str>>,
    pub effort: Option<Option<&'a str>>,
}

/// A session's numbers. A `None` keeps the stored one, except for the tool calls.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMetricsInput {
    pub total_cost_usd: Option<Number>,
    pub total_input_tokens: Option<Number>,
    pub total_output_tokens: Option<Number>,
    pub model_id: Option<String>,
    pub model_display_name: Option<String>,
    pub total_duration_ms: Option<Number>,
    pub tool_call_count: Option<Number>,
    pub tool_breakdown: Option<String>,
    pub compaction_count: Number,
    pub used_percentage: Option<Number>,
}

/// A task's session before the one that is shown.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EarlierRunRecord {
    pub id: String,
    pub session_type: String,
    pub agent_session_id: Option<String>,
    pub cwd: String,
    pub started_at: String,
    pub tool_call_count: Option<Number>,
    pub tool_breakdown: Option<String>,
    pub result_tokens_read_at: Option<String>,
    pub cli_target: Option<String>,
}

/// A session as a task's report reads it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskReportSessionRecord {
    pub id: String,
    pub session_type: String,
    pub isolated_swimlane_id: Option<String>,
    pub agent_session_id: Option<String>,
    pub permission_mode: Option<String>,
    pub started_at: String,
    pub suspended_at: Option<String>,
    pub exited_at: Option<String>,
    pub exit_code: Option<Number>,
    pub total_cost_usd: Option<Number>,
    pub total_input_tokens: Option<Number>,
    pub total_output_tokens: Option<Number>,
    pub total_duration_ms: Option<Number>,
    pub model_id: Option<String>,
    pub model_display_name: Option<String>,
    pub applied_effort: Option<String>,
    pub tool_call_count: Option<Number>,
    pub compaction_count: Number,
    pub tool_breakdown: Option<String>,
}

/// A session that a column ran apart from the task's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IsolatedRunRecord {
    pub id: String,
    pub isolated_swimlane_id: Option<String>,
    pub agent_session_id: Option<String>,
    pub start_head_sha: Option<String>,
    pub started_at: String,
}

/// A task's latest session whose agent began a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LatestAgentSessionRecord {
    pub session_type: String,
    pub agent_session_id: String,
    pub cwd: String,
    pub cli_target: Option<String>,
    pub transcript_path: Option<String>,
}

/// How many tasks one query asks for, because `SQLite` limits how many values a statement takes.
const CLI_TARGET_QUERY_CHUNK: usize = 500;

fn read(row: &Row<'_>) -> rusqlite::Result<SessionRecord> {
    from_row!(row => SessionRecord {
        id, task_id, session_type, isolated_swimlane_id, start_head_sha, agent_session_id, command, cwd,
        permission_mode, prompt, status, exit_code, started_at, suspended_at, exited_at, suspended_by,
        launch_failed_at, agent_never_ran_at, conversation_missing_at, prompt_owed_swimlane_id, owed_messages,
        queued_at, start_blocked_reason, total_cost_usd, total_input_tokens, total_output_tokens, model_id,
        model_display_name, used_percentage, applied_model, applied_effort, total_duration_ms, tool_call_count,
        lines_added, lines_removed, files_changed, tool_breakdown, compaction_count, last_pty_cols,
        last_pty_rows, result_tokens_read_at, transcript_path, cli_target;
        account_id: Some(column(row, "account_id")?),
        open_turn: Some(column(row, "open_turn")?),
        carried_owner_turn: Some(column(row, "carried_owner_turn")?),
    })
}

/// The session a stored id names, or the task's latest one. The id can be the app's or the agent's own.
///
/// # Errors
/// When `SQLite` fails.
pub fn resolve_own_session_record(
    sessions: &SessionRepository<'_>,
    session_id: Option<&str>,
    task_id: &str,
) -> Result<Option<SessionRecord>> {
    if let Some(session_id) = session_id.filter(|id| !id.is_empty())
        && let Some(record) = sessions.find_by_any_id(session_id)?
    {
        return Ok(Some(record));
    }
    sessions.get_latest_for_task(task_id)
}

pub struct SessionRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> SessionRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// # Errors
    /// When the id is taken, there is no such task, or `SQLite` fails.
    pub fn insert(&self, input: SessionInput) -> Result<SessionRecord> {
        let mut transcript_path = input.transcript_path;
        if transcript_path.is_none()
            && let Some(conversation) = input.agent_session_id.as_ref().filter(|id| !id.is_empty())
        {
            let sql = "SELECT transcript_path FROM sessions WHERE agent_session_id = ? AND transcript_path IS NOT NULL ORDER BY started_at DESC LIMIT 1";
            transcript_path = first(self.connection, sql, [conversation], |row| at(row, 0))?;
        }
        let queued_at = (input.status == SessionRecordStatus::Queued).then(|| self.stamps.now());
        run(
            self.connection,
            "INSERT INTO sessions (id, task_id, session_type, isolated_swimlane_id, agent_session_id, command, cwd, permission_mode, prompt, status, exit_code, started_at, suspended_at, exited_at, suspended_by, cli_target, transcript_path, start_head_sha, account_id, queued_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                input.id,
                input.task_id,
                input.session_type,
                input.isolated_swimlane_id,
                input.agent_session_id,
                input.command,
                input.cwd,
                input.permission_mode,
                input.prompt,
                input.status.as_str(),
                input.exit_code.map(Number::get),
                input.started_at,
                input.suspended_at,
                input.exited_at,
                input.suspended_by.map(SuspendedBy::as_str),
                input.cli_target,
                transcript_path,
                input.start_head_sha,
                input.account_id,
                queued_at,
            ],
        )?;
        Ok(SessionRecord {
            id: input.id,
            task_id: input.task_id,
            session_type: input.session_type,
            isolated_swimlane_id: input.isolated_swimlane_id,
            start_head_sha: input.start_head_sha,
            agent_session_id: input.agent_session_id,
            command: input.command,
            cwd: input.cwd,
            permission_mode: input.permission_mode,
            prompt: input.prompt,
            status: input.status.into(),
            exit_code: input.exit_code,
            started_at: input.started_at,
            suspended_at: input.suspended_at,
            exited_at: input.exited_at,
            suspended_by: input.suspended_by.map(Into::into),
            launch_failed_at: None,
            agent_never_ran_at: None,
            conversation_missing_at: None,
            prompt_owed_swimlane_id: None,
            owed_messages: None,
            queued_at,
            start_blocked_reason: None,
            total_cost_usd: None,
            total_input_tokens: None,
            total_output_tokens: None,
            model_id: None,
            model_display_name: None,
            used_percentage: None,
            applied_model: None,
            applied_effort: None,
            total_duration_ms: None,
            tool_call_count: None,
            lines_added: None,
            lines_removed: None,
            files_changed: None,
            tool_breakdown: None,
            compaction_count: Number::ZERO,
            last_pty_cols: None,
            last_pty_rows: None,
            result_tokens_read_at: None,
            transcript_path,
            cli_target: input.cli_target,
            account_id: Some(input.account_id),
            open_turn: None,
            carried_owner_turn: None,
        })
    }

    /// Changes a session's status if it is one of `expected`. Answers whether it was, so of two callers only
    /// one goes on.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn compare_and_update_status(
        &self,
        id: &str,
        expected: &[SessionRecordStatus],
        to: SessionRecordStatus,
        change: StatusChange<'_>,
    ) -> Result<bool> {
        let mut sets = vec!["status = ?"];
        let mut values: Vec<Value> = vec![to.as_str().to_owned().into()];
        if change.clear_agent_session_id {
            sets.push("agent_session_id = NULL");
        }
        if let Some(exit_code) = change.exit_code {
            sets.push("exit_code = ?");
            values.push(exit_code.get().into());
        }
        if let Some(suspended_at) = change.suspended_at {
            sets.push("suspended_at = ?");
            values.push(suspended_at.to_owned().into());
        }
        if let Some(exited_at) = change.exited_at {
            sets.push("exited_at = ?");
            values.push(exited_at.to_owned().into());
        }
        if let Some(suspended_by) = change.suspended_by {
            sets.push("suspended_by = ?");
            values.push(suspended_by.map(|by| by.as_str().to_owned()).into());
        }
        values.push(id.to_owned().into());
        values.extend(
            expected
                .iter()
                .map(|status| status.as_str().to_owned().into()),
        );
        let sql = format!(
            "UPDATE sessions SET {} WHERE id = ? AND status IN ({})",
            sets.join(", "),
            places(expected.len())
        );
        self.changes(&sql, params_from_iter(values))
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_agent_session_id(&self, id: &str, agent_session_id: &str) -> Result<()> {
        self.change(
            "UPDATE sessions SET agent_session_id = ? WHERE id = ?",
            [agent_session_id, id],
        )
    }

    /// Answers whether there is such a session.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_transcript_path(&self, id: &str, transcript_path: &str) -> Result<bool> {
        self.changes(
            "UPDATE sessions SET transcript_path = ? WHERE id = ?",
            [transcript_path, id],
        )
    }

    /// Records a path if there is none yet. Answers whether it did.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn fill_transcript_path(&self, id: &str, transcript_path: &str) -> Result<bool> {
        self.changes(
            "UPDATE sessions SET transcript_path = ? WHERE id = ? AND transcript_path IS NULL",
            [transcript_path, id],
        )
    }

    /// Records where the turn that is open began, or that none is.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_open_turn(&self, id: &str, position: Option<&StoredTurnPosition>) -> Result<()> {
        let value = position.map(as_json).transpose()?;
        self.change(
            "UPDATE sessions SET open_turn = ? WHERE id = ? AND open_turn IS NOT ?",
            (&value, id, &value),
        )
    }

    /// Hands the owner's open turn from one session to the one that goes on with its conversation. `None` when
    /// there is none to hand on, or no session to take it.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn carry_open_turn(&self, from_id: &str, to_id: &str) -> Result<Option<CarriedOwnerTurn>> {
        write_transaction(self.connection, |connection| {
            let sql = "SELECT open_turn, carried_owner_turn FROM sessions WHERE id = ?";
            let stored: Option<(Option<String>, Option<String>)> =
                first(connection, sql, [from_id], |row| {
                    Ok((at(row, 0)?, at(row, 1)?))
                })?;
            let Some((open_turn, carried_turn)) = stored else {
                return Ok(None);
            };
            let open_turn = parse_stored_turn_position(open_turn.as_deref());
            let earlier = parse_carried_owner_turn(carried_turn.as_deref()).filter(|carried| {
                open_turn
                    .as_ref()
                    .is_none_or(|open| open.agent_session_id == carried.position.agent_session_id)
            });
            let carried = match (earlier, open_turn) {
                (Some(mut carried), _) => {
                    carried.record_ids.push(from_id.to_owned());
                    Some(carried)
                }
                (None, Some(position)) => Some(CarriedOwnerTurn {
                    position,
                    record_ids: vec![from_id.to_owned()],
                }),
                (None, None) => None,
            };
            if let Some(carried) = &carried {
                let sql = "UPDATE sessions SET carried_owner_turn = ? WHERE id = ?";
                if run(connection, sql, [&as_json(carried)?, to_id])? == 0 {
                    return Ok(None);
                }
            }
            let sql =
                "UPDATE sessions SET open_turn = NULL, carried_owner_turn = NULL WHERE id = ?";
            run(connection, sql, [from_id])?;
            Ok::<_, RepositoryError>(carried)
        })
    }

    /// Takes the owner's turn that was handed to this session, so it is taken once.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn take_carried_owner_turn(&self, id: &str) -> Result<Option<CarriedOwnerTurn>> {
        let carried = |connection: &Connection| -> Result<Option<String>> {
            let sql = "SELECT carried_owner_turn FROM sessions WHERE id = ?";
            let stored: Option<Option<String>> = first(connection, sql, [id], |row| at(row, 0))?;
            Ok(stored.flatten().filter(|text| !text.is_empty()))
        };
        // Most sessions have none, and a read takes no lock.
        if carried(self.connection)?.is_none() {
            return Ok(None);
        }
        write_transaction(self.connection, |connection| {
            let Some(text) = carried(connection)? else {
                return Ok(None);
            };
            let sql = "UPDATE sessions SET carried_owner_turn = NULL WHERE id = ?";
            run(connection, sql, [id])?;
            Ok::<_, RepositoryError>(parse_carried_owner_turn(Some(&text)))
        })
    }

    /// The paused sessions of agents.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_resumable(&self) -> Result<Vec<SessionRecord>> {
        self.many(
            "SELECT * FROM sessions WHERE status = 'suspended' AND session_type != 'run_script'",
            [],
        )
    }

    /// Marks every session that was running or waiting as cut off, when the app starts.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_all_running_as_orphaned(&self) -> Result<()> {
        self.mark_running_as_orphaned_excluding(&HashSet::new(), &HashSet::new())
    }

    /// The same, except for the sessions of these tasks and these sessions.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_running_as_orphaned_excluding(
        &self,
        task_ids: &HashSet<String>,
        session_ids: &HashSet<String>,
    ) -> Result<()> {
        let mut sql =
            "UPDATE sessions SET status = 'orphaned' WHERE status IN ('running', 'queued')"
                .to_owned();
        for (name, ids) in [("task_id", task_ids), ("id", session_ids)] {
            if !ids.is_empty() {
                sql.push_str(&format!(" AND {name} NOT IN ({})", places(ids.len())));
            }
        }
        self.change(&sql, params_from_iter(task_ids.iter().chain(session_ids)))
    }

    /// The agent of a paused session still runs, so its row says so again. Answers whether it was paused.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_running_again(&self, id: &str) -> Result<bool> {
        self.changes(
            "UPDATE sessions
             SET status = 'running', suspended_at = NULL, suspended_by = NULL, agent_never_ran_at = NULL
             WHERE id = ? AND status = 'suspended'",
            [id],
        )
    }

    /// Marks that a session's agent never began, so its conversation does not exist. Answers whether it did:
    /// not when another session of the task has the same conversation.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_agent_never_ran(&self, id: &str) -> Result<bool> {
        self.changes(
            "UPDATE sessions SET agent_never_ran_at = ?
             WHERE id = ?
               AND agent_never_ran_at IS NULL
               AND agent_session_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM sessions other
                                WHERE other.task_id = sessions.task_id
                                  AND other.agent_session_id = sessions.agent_session_id
                                  AND other.id <> sessions.id)",
            [&self.stamps.now(), id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn clear_agent_never_ran(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE sessions SET agent_never_ran_at = NULL WHERE id = ?",
            [id],
        )
    }

    /// Marks that a waiting session has a prompt it was not sent yet, for the task's stay in this column.
    /// Answers whether it does.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_prompt_owed(&self, id: &str, swimlane_id: &str) -> Result<bool> {
        self.changes(
            "UPDATE sessions SET prompt_owed_swimlane_id = ?
             WHERE id = ? AND status = 'queued' AND prompt IS NOT NULL AND TRIM(prompt) <> ''",
            [swimlane_id, id],
        )
    }

    /// Records the messages a waiting session is sent once it runs. Answers whether it is waiting.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_messages_owed(
        &self,
        id: &str,
        swimlane_id: &str,
        messages: &[OwedMessage],
    ) -> Result<bool> {
        let owed = serialize_owed_messages(swimlane_id, messages).map_err(not_json)?;
        self.changes(
            "UPDATE sessions SET owed_messages = ? WHERE id = ? AND status = 'queued'",
            [&owed, id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn clear_queued_marks(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE sessions SET prompt_owed_swimlane_id = NULL, owed_messages = NULL, queued_at = NULL WHERE id = ?",
            [id],
        )
    }

    /// The running sessions of agents on a host.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_running_remote(&self) -> Result<Vec<SessionRecord>> {
        self.many(
            r#"SELECT * FROM sessions WHERE status = 'running' AND session_type != 'run_script' AND cli_target LIKE '%"kind":"ssh"%'"#,
            [],
        )
    }

    /// The sessions of agents that were cut off.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_orphaned(&self) -> Result<Vec<SessionRecord>> {
        self.many(
            "SELECT * FROM sessions WHERE status = 'orphaned' AND session_type != 'run_script'",
            [],
        )
    }

    /// The latest session of each kind of each task, where its agent ended with a failure.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_interrupted_exited(&self) -> Result<Vec<SessionRecord>> {
        self.many(
            "SELECT * FROM sessions AS s
             WHERE s.status = 'exited'
               AND s.session_type != 'run_script'
               AND s.agent_session_id IS NOT NULL
               AND s.exit_code IS NOT NULL
               AND s.exit_code != 0
               AND s.started_at = (
                 SELECT MAX(s2.started_at) FROM sessions AS s2
                 WHERE s2.task_id = s.task_id
                   AND s2.session_type = s.session_type
                   AND s2.isolated_swimlane_id IS s.isolated_swimlane_id
               )",
            [],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_ids_for_task(&self, task_id: &str) -> Result<Vec<String>> {
        let sql = "SELECT id FROM sessions WHERE task_id = ?";
        Ok(column_of_all(self.connection, sql, [task_id])?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_by_task_id(&self, task_id: &str) -> Result<()> {
        self.change("DELETE FROM sessions WHERE task_id = ?", [task_id])
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_cwd(&self, id: &str, cwd: &str) -> Result<()> {
        self.change("UPDATE sessions SET cwd = ? WHERE id = ?", [cwd, id])
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_all(&self) -> Result<Vec<SessionRecord>> {
        self.many("SELECT * FROM sessions", [])
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_latest_for_task(&self, task_id: &str) -> Result<Option<SessionRecord>> {
        self.one(
            "SELECT * FROM sessions WHERE task_id = ? ORDER BY started_at DESC LIMIT 1",
            [task_id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_task_newest_first(&self, task_id: &str) -> Result<Vec<SessionRecord>> {
        self.many(
            "SELECT * FROM sessions WHERE task_id = ? ORDER BY started_at DESC",
            [task_id],
        )
    }

    /// A task's sessions for its report, the latest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_task_report_records(&self, task_id: &str) -> Result<Vec<TaskReportSessionRecord>> {
        let sql =
            "SELECT id, session_type, isolated_swimlane_id, agent_session_id, permission_mode,
                    started_at, suspended_at, exited_at, exit_code,
                    total_cost_usd, total_input_tokens, total_output_tokens, total_duration_ms,
                    model_id, model_display_name, applied_effort,
                    tool_call_count, compaction_count, tool_breakdown
             FROM sessions WHERE task_id = ? ORDER BY started_at DESC, id DESC";
        Ok(all(self.connection, sql, [task_id], |row| {
            from_row!(row => TaskReportSessionRecord {
                id, session_type, isolated_swimlane_id, agent_session_id, permission_mode, started_at,
                suspended_at, exited_at, exit_code, total_cost_usd, total_input_tokens, total_output_tokens,
                total_duration_ms, model_id, model_display_name, applied_effort, tool_call_count,
                compaction_count, tool_breakdown
            })
        })?)
    }

    /// Every place an agent of these tasks ran in, once each.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_cli_targets_of_tasks(&self, task_ids: &[String]) -> Result<IndexSet<String>> {
        let mut targets = IndexSet::new();
        for chunk in task_ids.chunks(CLI_TARGET_QUERY_CHUNK) {
            let sql = format!(
                "SELECT DISTINCT cli_target FROM sessions WHERE cli_target IS NOT NULL AND task_id IN ({})",
                places(chunk.len())
            );
            let found: Vec<String> = column_of_all(self.connection, &sql, params_from_iter(chunk))?;
            targets.extend(found);
        }
        Ok(targets)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_latest_agent_session_for_task(
        &self,
        task_id: &str,
    ) -> Result<Option<LatestAgentSessionRecord>> {
        let sql =
            "SELECT session_type, agent_session_id, cwd, cli_target, transcript_path FROM sessions
             WHERE task_id = ? AND agent_session_id IS NOT NULL
             ORDER BY started_at DESC, id DESC LIMIT 1";
        Ok(first(self.connection, sql, [task_id], |row| {
            from_row!(row => LatestAgentSessionRecord {
                session_type, agent_session_id, cwd, cli_target, transcript_path
            })
        })?)
    }

    /// The task's latest session of a kind, in its own conversation or in a column's. One that ended before its
    /// agent did anything is passed over.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_latest_for_task_by_type_and_isolation(
        &self,
        task_id: &str,
        session_type: &str,
        isolated_swimlane_id: Option<&str>,
    ) -> Result<Option<SessionRecord>> {
        self.one(
            "SELECT * FROM sessions
             WHERE task_id = ? AND session_type = ? AND isolated_swimlane_id IS ?
               AND NOT (status = 'exited' AND agent_session_id IS NULL
                        AND (agent_never_ran_at IS NOT NULL OR prompt_owed_swimlane_id IS NOT NULL OR owed_messages IS NOT NULL))
             ORDER BY started_at DESC LIMIT 1",
            (task_id, session_type, isolated_swimlane_id),
        )
    }

    /// The task's sessions apart from its own since a time, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_isolated_since(
        &self,
        task_id: &str,
        since: &str,
    ) -> Result<Vec<IsolatedRunRecord>> {
        let sql = "SELECT id, isolated_swimlane_id, agent_session_id, start_head_sha, started_at
             FROM sessions WHERE task_id = ? AND isolated_swimlane_id IS NOT NULL AND started_at >= ? ORDER BY started_at";
        Ok(all(self.connection, sql, [task_id, since], |row| {
            from_row!(row => IsolatedRunRecord {
                id, isolated_swimlane_id, agent_session_id, start_head_sha, started_at
            })
        })?)
    }

    /// The task's other sessions in the same conversation or column, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_earlier_run_records(
        &self,
        task_id: &str,
        isolated_swimlane_id: Option<&str>,
        exclude_id: &str,
    ) -> Result<Vec<EarlierRunRecord>> {
        let sql = "SELECT id, session_type, agent_session_id, cwd, started_at, tool_call_count, tool_breakdown, result_tokens_read_at, cli_target
             FROM sessions WHERE task_id = ? AND isolated_swimlane_id IS ? AND id != ? ORDER BY started_at";
        let values = (task_id, isolated_swimlane_id, exclude_id);
        Ok(all(self.connection, sql, values, |row| {
            from_row!(row => EarlierRunRecord {
                id, session_type, agent_session_id, cwd, started_at, tool_call_count, tool_breakdown,
                result_tokens_read_at, cli_target
            })
        })?)
    }

    /// Whether an earlier session has the same conversation.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn has_earlier_record_of_conversation(
        &self,
        id: &str,
        agent_session_id: &str,
    ) -> Result<bool> {
        let sql = "SELECT 1 AS found FROM sessions
             WHERE agent_session_id = ? AND id != ?
               AND started_at < (SELECT started_at FROM sessions WHERE id = ?)
             LIMIT 1";
        Ok(exists(self.connection, sql, [agent_session_id, id, id])?)
    }

    /// The tool calls of the sessions [`list_earlier_run_records`](Self::list_earlier_run_records) gives.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_earlier_run_tool_totals(
        &self,
        task_id: &str,
        isolated_swimlane_id: Option<&str>,
        exclude_id: &str,
        merge: MergeToolBreakdowns<'_>,
    ) -> Result<ToolCallTotals> {
        let records = self.list_earlier_run_records(task_id, isolated_swimlane_id, exclude_id)?;
        let mut tool_call_count = Number::ZERO;
        let mut breakdowns = Vec::with_capacity(records.len());
        for record in &records {
            tool_call_count += record.tool_call_count.unwrap_or(Number::ZERO);
            breakdowns.push(parse_tool_breakdown(record.tool_breakdown.as_deref()));
        }
        Ok(ToolCallTotals {
            tool_call_count,
            tool_breakdown: merge(breakdowns),
        })
    }

    /// The latest session with this id, the app's or the agent's own.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn find_by_any_id(&self, session_id: &str) -> Result<Option<SessionRecord>> {
        self.one(
            "SELECT * FROM sessions WHERE id = ? OR agent_session_id = ? ORDER BY started_at DESC LIMIT 1",
            [session_id, session_id],
        )
    }

    /// The tasks whose latest session is paused until someone resumes it.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_held_paused_task_ids(&self) -> Result<IndexSet<String>> {
        let sql = format!(
            "SELECT s.task_id FROM sessions s
             INNER JOIN (
               SELECT task_id, MAX(started_at) as max_started_at
               FROM sessions GROUP BY task_id
             ) latest ON s.task_id = latest.task_id AND s.started_at = latest.max_started_at
             WHERE s.status = 'suspended' AND s.suspended_by IN ({})",
            places(HELD_PAUSE_SOURCES.len())
        );
        let sources = params_from_iter(HELD_PAUSE_SOURCES.map(SuspendedBy::as_str));
        let ids: Vec<String> = column_of_all(self.connection, &sql, sources)?;
        Ok(ids.into_iter().collect())
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_all_session_ids(&self) -> Result<Vec<String>> {
        Ok(column_of_all(
            self.connection,
            "SELECT DISTINCT id FROM sessions",
            [],
        )?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_metrics(&self, id: &str, metrics: &SessionMetricsInput) -> Result<()> {
        self.change(
            "UPDATE sessions SET
               total_cost_usd = COALESCE(?, total_cost_usd),
               total_input_tokens = COALESCE(?, total_input_tokens),
               total_output_tokens = COALESCE(?, total_output_tokens),
               model_id = COALESCE(?, model_id),
               model_display_name = COALESCE(?, model_display_name),
               total_duration_ms = COALESCE(?, total_duration_ms),
               tool_call_count = ?,
               tool_breakdown = ?,
               compaction_count = ?,
               used_percentage = COALESCE(?, used_percentage)
             WHERE id = ?",
            params![
                metrics.total_cost_usd.map(Number::get),
                metrics.total_input_tokens.map(Number::get),
                metrics.total_output_tokens.map(Number::get),
                metrics.model_id,
                metrics.model_display_name,
                metrics.total_duration_ms.map(Number::get),
                metrics.tool_call_count.map(Number::get),
                metrics.tool_breakdown,
                metrics.compaction_count.get(),
                metrics.used_percentage.map(Number::get),
                id,
            ],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_applied_settings(&self, id: &str, applied: AppliedSettings<'_>) -> Result<()> {
        let (sets, mut values): (Vec<&str>, Vec<Option<&str>>) = [
            applied.model.map(|model| ("applied_model = ?", model)),
            applied.effort.map(|effort| ("applied_effort = ?", effort)),
        ]
        .into_iter()
        .flatten()
        .unzip();
        if sets.is_empty() {
            return Ok(());
        }
        values.push(Some(id));
        let sql = format!("UPDATE sessions SET {} WHERE id = ?", sets.join(", "));
        self.change(&sql, params_from_iter(values))
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_pty_grid(&self, id: &str, grid: TerminalGrid) -> Result<()> {
        self.change(
            "UPDATE sessions SET last_pty_cols = ?, last_pty_rows = ? WHERE id = ?",
            (grid.cols.get(), grid.rows.get(), id),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_launch_failed(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE sessions SET launch_failed_at = ? WHERE id = ?",
            [&self.stamps.now(), id],
        )
    }

    /// The agent has no record of the conversation any more.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_conversation_missing(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE sessions SET conversation_missing_at = ? WHERE id = ?",
            [&self.stamps.now(), id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_start_blocked_reason(&self, id: &str, reason: StartBlockedReason) -> Result<()> {
        self.change(
            "UPDATE sessions SET start_blocked_reason = ? WHERE id = ?",
            [reason.as_str(), id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_transcript_tokens(
        &self,
        id: &str,
        total_input_tokens: Number,
        total_output_tokens: Number,
    ) -> Result<()> {
        self.change(
            "UPDATE sessions SET total_input_tokens = ?, total_output_tokens = ? WHERE id = ?",
            (total_input_tokens.get(), total_output_tokens.get(), id),
        )
    }

    /// Records the tool calls counted from the agent's own record. A session that has a count keeps it, and
    /// takes only the tokens of each tool's results.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn update_transcript_tool_counts(&self, id: &str, counts: &ToolCallTotals) -> Result<()> {
        let breakdown = match counts.tool_breakdown.as_slice() {
            [] => None,
            rows => Some(as_json(&rows)?),
        };
        let filled = self.changes(
            "UPDATE sessions SET tool_call_count = ?, tool_breakdown = ?
             WHERE id = ? AND (tool_call_count IS NULL OR tool_call_count = 0)",
            (counts.tool_call_count.get(), breakdown, id),
        )?;
        if !filled {
            let result_tokens = counts
                .tool_breakdown
                .iter()
                .filter_map(|stat| Some((stat.tool_name.clone(), stat.result_tokens?)))
                .collect();
            self.merge_transcript_result_tokens(id, &result_tokens)?;
        }
        Ok(())
    }

    /// Writes how many tokens each tool's results had. Answers whether anything changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn merge_transcript_result_tokens(
        &self,
        id: &str,
        result_tokens_by_tool: &HashMap<String, Number>,
    ) -> Result<bool> {
        self.change_tool_breakdown(id, |stored| stored.set_result_tokens(result_tokens_by_tool))
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_result_tokens_read(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE sessions SET result_tokens_read_at = ? WHERE id = ?",
            [&self.stamps.now(), id],
        )
    }

    /// The sessions that ended or are paused, and have a tool breakdown, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_tool_breakdown_record_ids(&self) -> Result<Vec<String>> {
        let sql = "SELECT id FROM sessions
             WHERE tool_breakdown IS NOT NULL AND status IN ('exited', 'suspended')
             ORDER BY started_at";
        Ok(column_of_all(self.connection, sql, [])?)
    }

    /// Repairs how long each tool ran, where the stored calls are the same as the replayed ones. Answers
    /// whether anything changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn patch_tool_breakdown_durations(
        &self,
        id: &str,
        replayed: &[PerToolStat],
    ) -> Result<bool> {
        self.change_tool_breakdown(id, |stored| stored.set_durations(replayed))
    }

    fn change_tool_breakdown(
        &self,
        id: &str,
        change: impl FnOnce(&mut StoredBreakdown) -> bool,
    ) -> Result<bool> {
        let sql = "SELECT tool_breakdown FROM sessions WHERE id = ?";
        let stored: Option<Option<String>> = first(self.connection, sql, [id], |row| at(row, 0))?;
        let Some(mut stored) = stored
            .flatten()
            .and_then(|text| StoredBreakdown::read(&text))
        else {
            return Ok(false);
        };
        if !change(&mut stored) {
            return Ok(false);
        }
        let text = stored.to_text().map_err(not_json)?;
        self.change(
            "UPDATE sessions SET tool_breakdown = ? WHERE id = ?",
            [&text, id],
        )?;
        Ok(true)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_git_stats(&self, id: &str, stats: UsageHistoryGitStatsInput) -> Result<()> {
        set_git_stats(self.connection, id, stats)?;
        Ok(())
    }

    /// Gives a task's whole change to one of its sessions, and 0 to the others, so no sum counts it twice.
    ///
    /// KEPT BUG: the others get 0 even when that session has no row, and then the change is lost. The usage
    /// history checks for that, and this does not.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_task_git_stats(
        &self,
        record_ids: &[String],
        canonical_id: &str,
        stats: UsageHistoryGitStatsInput,
    ) -> Result<()> {
        write_transaction(self.connection, |connection| {
            set_git_stats(connection, canonical_id, stats)?;
            let siblings: Vec<&String> =
                record_ids.iter().filter(|id| *id != canonical_id).collect();
            if !siblings.is_empty() {
                let sql = format!(
                    "UPDATE sessions SET lines_added = 0, lines_removed = 0, files_changed = 0 WHERE id IN ({})",
                    places(siblings.len())
                );
                run(connection, &sql, params_from_iter(siblings))?;
            }
            Ok::<_, RepositoryError>(())
        })
    }

    /// What a task's agents cost and did in all. `None` when no session reported a cost, and its Design agent
    /// neither.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_summary_for_task(
        &self,
        task_id: &str,
        merge: MergeToolBreakdowns<'_>,
    ) -> Result<Option<SessionSummary>> {
        let summaries = self.summaries(Some(task_id), merge)?;
        Ok(summaries.into_values().next())
    }

    /// The same for every task, by its id.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_all_summaries(
        &self,
        merge: MergeToolBreakdowns<'_>,
    ) -> Result<IndexMap<String, SessionSummary>> {
        self.summaries(None, merge)
    }

    fn summaries(
        &self,
        task_id: Option<&str>,
        merge: MergeToolBreakdowns<'_>,
    ) -> Result<IndexMap<String, SessionSummary>> {
        let sql = self.summary_sql(task_id.is_some())?;
        let mut summaries: IndexMap<String, SessionSummary> =
            all(self.connection, &sql, params_from_iter(task_id), |row| {
                Ok((column(row, "task_id")?, read_summary(row)?))
            })?
            .into_iter()
            .collect();
        let mut sql = "SELECT task_id, tool_breakdown FROM sessions WHERE total_cost_usd IS NOT NULL AND tool_breakdown IS NOT NULL".to_owned();
        if task_id.is_some() {
            sql.push_str(" AND task_id = ?1");
        }
        let rows: Vec<(String, String)> =
            all(self.connection, &sql, params_from_iter(task_id), |row| {
                Ok((at(row, 0)?, at(row, 1)?))
            })?;
        let mut by_task: HashMap<String, Vec<Vec<PerToolStat>>> = HashMap::new();
        for (task_id, breakdown) in rows {
            let groups = by_task.entry(task_id).or_default();
            groups.push(parse_tool_breakdown(Some(&breakdown)));
        }
        for (task_id, groups) in by_task {
            if let Some(summary) = summaries.get_mut(&task_id) {
                summary.tool_breakdown = merge(groups);
            }
        }
        Ok(summaries)
    }

    /// The summary's query. A resumed session goes on with the numbers of the one before it, so of each
    /// conversation the largest cost counts, once.
    fn summary_sql(&self, of_one_task: bool) -> Result<String> {
        let (costed_filter, task_where) = if of_one_task {
            (" AND task_id = ?1", "WHERE task_id = ?1")
        } else {
            ("", "")
        };
        let design_source = if self.connection.table_exists(None, "design_agent_usage")? {
            format!(
                "SELECT task_id,
                        COALESCE(SUM(lineage_cost_usd), 0) AS design_cost_usd,
                        MIN(lineage_started_at) AS design_started_at,
                        MAX(lineage_session_id) AS design_session_id
                 FROM (
                   SELECT task_id,
                          MAX(cumulative_cost_usd) AS lineage_cost_usd,
                          MIN(session_started_at) AS lineage_started_at,
                          MAX(session_id) AS lineage_session_id
                   FROM design_agent_usage
                   {task_where}
                   GROUP BY task_id, COALESCE(conversation_id, session_id)
                 )
                 GROUP BY task_id"
            )
        } else {
            "SELECT NULL AS task_id, 0 AS design_cost_usd, NULL AS design_started_at, NULL AS design_session_id WHERE 0".to_owned()
        };
        Ok(format!(
            "WITH costed AS (
               SELECT id, task_id, agent_session_id, total_cost_usd, total_input_tokens,
                      total_output_tokens, model_display_name, total_duration_ms, exit_code,
                      started_at, exited_at, suspended_at, tool_call_count, compaction_count
               FROM sessions
               WHERE total_cost_usd IS NOT NULL{costed_filter}
             ),
             design_totals AS (
               {design_source}
             ),
             -- A task whose only spend is its Design agent still gets a summary.
             summary_tasks AS (
               SELECT task_id FROM costed
               UNION
               SELECT task_id FROM design_totals
             ),
             lineage_totals AS (
               SELECT task_id,
                      COALESCE(SUM(lineage_cost_usd), 0) AS total_cost_usd,
                      COALESCE(SUM(lineage_duration_ms), 0) AS total_duration_ms
               FROM (
                 SELECT task_id,
                        MAX(total_cost_usd) AS lineage_cost_usd,
                        MAX(total_duration_ms) AS lineage_duration_ms
                 FROM costed
                 GROUP BY task_id, COALESCE(agent_session_id, id)
               )
               GROUP BY task_id
             ),
             counters AS (
               SELECT task_id,
                      COALESCE(SUM(tool_call_count), 0) AS total_tool_calls,
                      COALESCE(SUM(compaction_count), 0) AS total_compactions,
                      MIN(started_at) AS earliest_started_at,
                      MAX(COALESCE(exited_at, suspended_at)) AS latest_ended_at
               FROM costed
               GROUP BY task_id
             ),
             churn AS (
               SELECT task_id,
                      COALESCE(SUM(lines_added), 0) AS total_lines_added,
                      COALESCE(SUM(lines_removed), 0) AS total_lines_removed,
                      MAX(COALESCE(files_changed, 0)) AS max_files_changed
               FROM sessions
               {task_where}
               GROUP BY task_id
             ),
             lineage_tokens AS (
               SELECT task_id,
                      COALESCE(SUM(input_tokens), 0) AS total_input_tokens,
                      COALESCE(SUM(output_tokens), 0) AS total_output_tokens
               FROM (
                 SELECT task_id,
                        total_input_tokens AS input_tokens,
                        total_output_tokens AS output_tokens,
                        ROW_NUMBER() OVER (
                          PARTITION BY task_id, COALESCE(agent_session_id, id)
                          ORDER BY started_at DESC, id DESC
                        ) AS rn
                 FROM costed
                 -- A row with no tokens is no reading, not zero: the lineage keeps its last real one.
                 WHERE total_input_tokens IS NOT NULL OR total_output_tokens IS NOT NULL
               )
               WHERE rn = 1
               GROUP BY task_id
             ),
             latest AS (
               SELECT task_id, agent_session_id, id AS record_id, model_display_name,
                      exit_code,
                      ROW_NUMBER() OVER (PARTITION BY task_id ORDER BY started_at DESC, id DESC) AS rn
               FROM costed
             )
             SELECT
               summary_tasks.task_id,
               t.created_at AS task_created_at,
               COALESCE(lineage_totals.total_cost_usd, 0) + COALESCE(design_totals.design_cost_usd, 0) AS total_cost_usd,
               COALESCE(design_totals.design_cost_usd, 0) AS design_agent_cost_usd,
               COALESCE(lineage_totals.total_duration_ms, 0) AS total_duration_ms,
               COALESCE(counters.total_tool_calls, 0) AS total_tool_calls,
               COALESCE(counters.total_compactions, 0) AS total_compactions,
               COALESCE(churn.total_lines_added, 0) AS total_lines_added,
               COALESCE(churn.total_lines_removed, 0) AS total_lines_removed,
               COALESCE(churn.max_files_changed, 0) AS max_files_changed,
               COALESCE(counters.earliest_started_at, design_totals.design_started_at) AS earliest_started_at,
               counters.latest_ended_at,
               COALESCE(lineage_tokens.total_input_tokens, 0) AS total_input_tokens,
               COALESCE(lineage_tokens.total_output_tokens, 0) AS total_output_tokens,
               latest.agent_session_id,
               COALESCE(latest.record_id, design_totals.design_session_id) AS record_id,
               latest.model_display_name,
               latest.exit_code
             FROM summary_tasks
             JOIN tasks t ON t.id = summary_tasks.task_id
             LEFT JOIN counters ON counters.task_id = summary_tasks.task_id
             LEFT JOIN lineage_totals ON lineage_totals.task_id = summary_tasks.task_id
             LEFT JOIN lineage_tokens ON lineage_tokens.task_id = summary_tasks.task_id
             LEFT JOIN latest ON latest.task_id = summary_tasks.task_id AND latest.rn = 1
             LEFT JOIN design_totals ON design_totals.task_id = summary_tasks.task_id
             LEFT JOIN churn ON churn.task_id = summary_tasks.task_id"
        ))
    }

    fn one(&self, sql: &str, values: impl Params) -> Result<Option<SessionRecord>> {
        Ok(first(self.connection, sql, values, read)?)
    }

    fn many(&self, sql: &str, values: impl Params) -> Result<Vec<SessionRecord>> {
        Ok(all(self.connection, sql, values, read)?)
    }

    fn change(&self, sql: &str, values: impl Params) -> Result<()> {
        run(self.connection, sql, values)?;
        Ok(())
    }

    /// Runs a statement, and answers whether it changed a row.
    fn changes(&self, sql: &str, values: impl Params) -> Result<bool> {
        Ok(run(self.connection, sql, values)? > 0)
    }
}

/// A summary with no tool breakdown yet.
fn read_summary(row: &Row<'_>) -> rusqlite::Result<SessionSummary> {
    let agent_session_id: Option<String> = column(row, "agent_session_id")?;
    let model_display_name: Option<String> = column(row, "model_display_name")?;
    Ok(SessionSummary {
        session_id: match agent_session_id {
            Some(id) => id,
            None => column(row, "record_id")?,
        },
        total_cost_usd: column(row, "total_cost_usd")?,
        design_agent_cost_usd: column(row, "design_agent_cost_usd")?,
        total_input_tokens: column(row, "total_input_tokens")?,
        total_output_tokens: column(row, "total_output_tokens")?,
        model_display_name: model_display_name.unwrap_or_default(),
        duration_ms: column(row, "total_duration_ms")?,
        tool_call_count: column(row, "total_tool_calls")?,
        compaction_count: column(row, "total_compactions")?,
        lines_added: column(row, "total_lines_added")?,
        lines_removed: column(row, "total_lines_removed")?,
        files_changed: column(row, "max_files_changed")?,
        task_created_at: column(row, "task_created_at")?,
        started_at: column(row, "earliest_started_at")?,
        exited_at: column(row, "latest_ended_at")?,
        exit_code: column(row, "exit_code")?,
        tool_breakdown: Vec::new(),
    })
}

fn set_git_stats(
    connection: &Connection,
    id: &str,
    stats: UsageHistoryGitStatsInput,
) -> rusqlite::Result<usize> {
    let sql =
        "UPDATE sessions SET lines_added = ?, lines_removed = ?, files_changed = ? WHERE id = ?";
    let values = (
        stats.lines_added.get(),
        stats.lines_removed.get(),
        stats.files_changed.get(),
        id,
    );
    run(connection, sql, values)
}
