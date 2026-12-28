//! What each agent session cost (`usage-history-repository.ts`). Its rows stay when the task and the session are
//! deleted, so a total never falls.
//!
//! An agent reports the running cost of its whole conversation, and a resumed session goes on with the
//! conversation of the one before it. So a row stores that running number, and beside it only what this
//! session added.

use kangentic_database::{LINEAGE_DELTA_SET_SQL, Stamps, write_transaction};
use kangentic_shared_types::Number;
use rusqlite::types::Value;
use rusqlite::{Connection, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::error::{RepositoryError, Result};
use crate::sql::{Places, Row, all, at, column, first, places, run};

/// The sums over a stretch of time.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindowTotals {
    pub session_count: Number,
    pub total_cost_usd: Number,
    pub total_input_tokens: Number,
    pub total_output_tokens: Number,
    pub tool_call_count: Number,
    pub lines_added: Number,
    pub lines_removed: Number,
    pub files_changed: Number,
    pub compaction_count: Number,
    pub total_duration_ms: Number,
    /// The sessions that reported a cost.
    pub cost_known_count: Number,
    pub min_session_started_at: Option<String>,
    pub max_session_started_at: Option<String>,
}

/// The sessions of one model, agent and effort.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRollupRow {
    pub model_id: Option<String>,
    pub model_display_name: Option<String>,
    pub agent: Option<String>,
    pub effort: Option<String>,
    /// Tokens of the sessions' own turns, without those of subagents.
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cost_usd: Number,
    pub session_count: Number,
}

/// The same for Design agents.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentGroupRow {
    #[serde(flatten)]
    pub usage: UsageRollupRow,
    pub tool_call_count: Number,
}

/// The sessions of one stretch of time and model.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageCostGroupRow {
    pub bucket_start_ms: Number,
    pub model_id: Option<String>,
    pub cost_usd: Number,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub session_count: Number,
}

/// What some sessions cost together.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepresentedUsage {
    pub cost_usd: Number,
    pub input_tokens: Number,
    pub output_tokens: Number,
}

/// What an agent last reported about a session.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordSessionUsageInput {
    pub session_record_id: String,
    pub session_started_at: String,
    pub session_type: Option<String>,
    /// The agent's own conversation, which a resumed session shares with the one before it.
    pub conversation_id: Option<String>,
    /// The running cost of the whole conversation, not of this session.
    pub cumulative_cost_usd: Number,
    pub total_input_tokens: Number,
    pub total_output_tokens: Number,
    /// The running time of the whole conversation.
    pub cumulative_duration_ms: Option<Number>,
    pub tool_call_count: Number,
    pub model_id: Option<String>,
    pub model_display_name: Option<String>,
    pub compaction_count: Number,
    pub agent: Option<String>,
    pub effort: Option<String>,
}

/// What a session changed in its repository.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageHistoryGitStatsInput {
    pub lines_added: Number,
    pub lines_removed: Number,
    pub files_changed: Number,
}

/// A stretch of time, from `since` up to and without `until`. A bound that is `None` leaves that side open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageWindow<'a> {
    pub since: Option<&'a str>,
    pub until: Option<&'a str>,
}

/// The same in milliseconds since 1970, which is how a turn stores its time.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TurnWindow {
    pub since_ms: Option<Number>,
    pub until_ms: Option<Number>,
}

/// Conditions of a query with the values they need, in order.
#[derive(Default)]
struct Conditions {
    clauses: Vec<String>,
    values: Vec<Value>,
}

impl Conditions {
    fn add(&mut self, clause: impl Into<String>, values: impl IntoIterator<Item = Value>) {
        self.clauses.push(clause.into());
        self.values.extend(values);
    }

    fn add_window(&mut self, window: UsageWindow<'_>) {
        for (bound, clause) in [
            (window.since, "usage_history.session_started_at >= ?"),
            (window.until, "usage_history.session_started_at < ?"),
        ] {
            if let Some(time) = bound {
                self.add(clause, [Value::Text(time.to_owned())]);
            }
        }
    }

    fn add_records(&mut self, session_record_ids: &[String]) {
        let places = places(session_record_ids.len());
        let ids = session_record_ids.iter().cloned().map(Value::Text);
        self.add(format!("session_record_id IN ({places})"), ids);
    }

    /// ` WHERE ...`, or nothing when there is no condition.
    fn to_sql(&self) -> String {
        if self.clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", self.clauses.join(" AND "))
        }
    }
}

/// `session_turns`: the tokens of each session's own turns in a stretch of time.
fn session_turns(window: TurnWindow, only_design_agents: bool) -> (String, Vec<Value>) {
    let mut turns = Conditions::default();
    turns.add("subagent_id IS NULL", []);
    turns.add("ts IS NOT NULL", []);
    if only_design_agents {
        turns.add(
            "session_id IN (SELECT session_id FROM design_agent_usage)",
            [],
        );
    }
    for (bound, clause) in [(window.since_ms, "ts >= ?"), (window.until_ms, "ts < ?")] {
        if let Some(time) = bound {
            turns.add(clause, [Value::Real(time.get())]);
        }
    }
    let sql = format!(
        "WITH session_turns AS (
           SELECT session_id, SUM(input_tokens) AS input_tokens, SUM(output_tokens) AS output_tokens
           FROM conversation_turn_usage{}
           GROUP BY session_id
         )",
        turns.to_sql()
    );
    (sql, turns.values)
}

pub struct UsageHistoryRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> UsageHistoryRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// Writes a session's latest numbers, and works out again what it and every later session of the same
    /// conversation added.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_session_usage(&self, usage: &RecordSessionUsageInput) -> Result<()> {
        write_transaction(self.connection, |connection| {
            let cost = usage.cumulative_cost_usd.get();
            let duration = usage.cumulative_duration_ms.map(Number::get);
            run(
                connection,
                "INSERT INTO usage_history
                   (id, session_record_id, recorded_at, session_started_at, session_type,
                    conversation_id, cumulative_cost_usd, cumulative_duration_ms,
                    total_cost_usd, total_input_tokens, total_output_tokens,
                    total_duration_ms, tool_call_count, model_id, model_display_name,
                    compaction_count, agent, effort)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(session_record_id) DO UPDATE SET
                   recorded_at = excluded.recorded_at,
                   session_started_at = excluded.session_started_at,
                   session_type = excluded.session_type,
                   conversation_id = COALESCE(excluded.conversation_id, usage_history.conversation_id),
                   cumulative_cost_usd = excluded.cumulative_cost_usd,
                   cumulative_duration_ms = excluded.cumulative_duration_ms,
                   total_cost_usd = excluded.total_cost_usd,
                   total_input_tokens = excluded.total_input_tokens,
                   total_output_tokens = excluded.total_output_tokens,
                   total_duration_ms = excluded.total_duration_ms,
                   tool_call_count = excluded.tool_call_count,
                   model_id = excluded.model_id,
                   model_display_name = excluded.model_display_name,
                   compaction_count = excluded.compaction_count,
                   agent = COALESCE(excluded.agent, usage_history.agent),
                   effort = COALESCE(excluded.effort, usage_history.effort)",
                params![
                    self.stamps.new_id(),
                    usage.session_record_id,
                    self.stamps.now(),
                    usage.session_started_at,
                    usage.session_type,
                    usage.conversation_id,
                    cost,
                    duration,
                    cost,
                    usage.total_input_tokens.get(),
                    usage.total_output_tokens.get(),
                    duration,
                    usage.tool_call_count.get(),
                    usage.model_id,
                    usage.model_display_name,
                    usage.compaction_count.get(),
                    usage.agent,
                    usage.effort,
                ],
            )?;
            // KEPT BUG: a row that knows its conversation, written again without one, keeps the conversation and
            // gets the running cost as its own. The original returns here as well.
            let Some(conversation_id) = &usage.conversation_id else {
                return Ok(());
            };
            let sql = format!(
                "UPDATE usage_history SET {LINEAGE_DELTA_SET_SQL}
                 WHERE conversation_id = ?
                   AND (session_started_at > ? OR (session_started_at = ? AND session_record_id >= ?))"
            );
            run(
                connection,
                &sql,
                [
                    conversation_id,
                    &usage.session_started_at,
                    &usage.session_started_at,
                    &usage.session_record_id,
                ],
            )?;
            Ok::<_, RepositoryError>(())
        })
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn update_git_stats(
        &self,
        session_record_id: &str,
        stats: UsageHistoryGitStatsInput,
    ) -> Result<()> {
        set_git_stats(self.connection, session_record_id, stats)?;
        Ok(())
    }

    /// Gives a task's whole change to one of its sessions, and 0 to the others, so no sum counts it twice.
    /// Nothing changes when that session has no row.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_task_git_stats(
        &self,
        record_ids: &[String],
        canonical_record_id: &str,
        stats: UsageHistoryGitStatsInput,
    ) -> Result<()> {
        write_transaction(self.connection, |connection| {
            let changed = set_git_stats(connection, canonical_record_id, stats)?;
            let siblings: Vec<&String> = record_ids
                .iter()
                .filter(|id| *id != canonical_record_id)
                .collect();
            if changed > 0 && !siblings.is_empty() {
                let places = places(siblings.len());
                let sql = format!(
                    "UPDATE usage_history SET lines_added = 0, lines_removed = 0, files_changed = 0
                     WHERE session_record_id IN ({places})"
                );
                run(connection, &sql, params_from_iter(siblings))?;
            }
            Ok::<_, RepositoryError>(())
        })
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_usage_totals(&self, window: UsageWindow<'_>) -> Result<UsageWindowTotals> {
        let mut conditions = Conditions::default();
        conditions.add_window(window);
        let sql = format!(
            "SELECT
               COUNT(*) AS session_count,
               COALESCE(SUM(total_cost_usd), 0) AS total_cost_usd,
               COALESCE(SUM(total_input_tokens), 0) AS total_input_tokens,
               COALESCE(SUM(total_output_tokens), 0) AS total_output_tokens,
               COALESCE(SUM(tool_call_count), 0) AS tool_call_count,
               COALESCE(SUM(lines_added), 0) AS lines_added,
               COALESCE(SUM(lines_removed), 0) AS lines_removed,
               COALESCE(SUM(files_changed), 0) AS files_changed,
               COALESCE(SUM(compaction_count), 0) AS compaction_count,
               COALESCE(SUM(total_duration_ms), 0) AS total_duration_ms,
               COALESCE(SUM(CASE WHEN COALESCE(cumulative_cost_usd, total_cost_usd) > 0 THEN 1 ELSE 0 END), 0) AS cost_known_count,
               MIN(session_started_at) AS min_session_started_at,
               MAX(session_started_at) AS max_session_started_at
             FROM usage_history{}",
            conditions.to_sql()
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        Ok(statement.query_row(params_from_iter(conditions.values), |row| {
            crate::sql::from_row!(&Row::new(row, &Places::default()) => UsageWindowTotals {
                session_count, total_cost_usd, total_input_tokens, total_output_tokens, tool_call_count,
                lines_added, lines_removed, files_changed, compaction_count, total_duration_ms, cost_known_count,
                min_session_started_at, max_session_started_at
            })
        })?)
    }

    /// The sessions of a stretch of time by model, agent and effort. Their tokens are those of the turns in
    /// `turns`, which can be a narrower stretch.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_usage_rollup(
        &self,
        window: UsageWindow<'_>,
        turns: TurnWindow,
    ) -> Result<Vec<UsageRollupRow>> {
        let (with_turns, mut values) = session_turns(turns, false);
        let mut conditions = Conditions::default();
        conditions.add_window(window);
        let sql = format!(
            "{with_turns}
             SELECT
               model_id, model_display_name, agent, effort,
               COALESCE(SUM(session_turns.input_tokens), 0) AS input_tokens,
               COALESCE(SUM(session_turns.output_tokens), 0) AS output_tokens,
               COALESCE(SUM(total_cost_usd), 0) AS cost_usd,
               COUNT(*) AS session_count
             FROM usage_history
             LEFT JOIN session_turns ON session_turns.session_id = usage_history.session_record_id
             {}
             GROUP BY model_id, model_display_name, agent, effort
             ORDER BY MIN(session_started_at) ASC",
            conditions.to_sql()
        );
        values.extend(conditions.values);
        Ok(all(
            self.connection,
            &sql,
            params_from_iter(values),
            read_rollup,
        )?)
    }

    /// The same for the sessions of Design agents. Empty for a database that has no table for them yet, which
    /// the search worker can meet.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_design_agent_groups(
        &self,
        window: UsageWindow<'_>,
        turns: TurnWindow,
    ) -> Result<Vec<DesignAgentGroupRow>> {
        if !self.connection.table_exists(None, "design_agent_usage")? {
            return Ok(Vec::new());
        }
        let (with_turns, mut values) = session_turns(turns, true);
        let mut conditions = Conditions::default();
        conditions.add_window(window);
        let sql = format!(
            "{with_turns}
             SELECT
               usage_history.agent AS agent,
               usage_history.model_id AS model_id,
               usage_history.model_display_name AS model_display_name,
               usage_history.effort AS effort,
               COALESCE(SUM(session_turns.input_tokens), 0) AS input_tokens,
               COALESCE(SUM(session_turns.output_tokens), 0) AS output_tokens,
               COALESCE(SUM(usage_history.total_cost_usd), 0) AS cost_usd,
               COALESCE(SUM(usage_history.tool_call_count), 0) AS tool_call_count,
               COUNT(*) AS session_count
             FROM usage_history
             JOIN design_agent_usage ON design_agent_usage.session_id = usage_history.session_record_id
             LEFT JOIN session_turns ON session_turns.session_id = usage_history.session_record_id
             {}
             GROUP BY usage_history.agent, usage_history.model_id, usage_history.model_display_name, usage_history.effort
             ORDER BY MIN(usage_history.session_started_at) ASC",
            conditions.to_sql()
        );
        values.extend(conditions.values);
        Ok(all(
            self.connection,
            &sql,
            params_from_iter(values),
            |row| {
                Ok(DesignAgentGroupRow {
                    usage: read_rollup(row)?,
                    tool_call_count: column(row, "tool_call_count")?,
                })
            },
        )?)
    }

    /// The sessions of a stretch of time by model, in stretches of `group_ms` counted from 1970.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_usage_cost_groups(
        &self,
        window: UsageWindow<'_>,
        group_ms: Number,
    ) -> Result<Vec<UsageCostGroupRow>> {
        let mut conditions = Conditions::default();
        conditions.add(
            "CAST(strftime('%s', session_started_at) AS INTEGER) IS NOT NULL",
            [],
        );
        conditions.add_window(window);
        let sql = format!(
            "SELECT
               CAST(CAST(strftime('%s', session_started_at) AS INTEGER) * 1000 / ? AS INTEGER) * ? AS bucket_start_ms,
               model_id,
               COALESCE(SUM(total_cost_usd), 0) AS cost_usd,
               COALESCE(SUM(total_input_tokens), 0) AS input_tokens,
               COALESCE(SUM(total_output_tokens), 0) AS output_tokens,
               COUNT(*) AS session_count
             FROM usage_history{}
             GROUP BY bucket_start_ms, model_id
             ORDER BY bucket_start_ms ASC, MIN(session_started_at) ASC",
            conditions.to_sql()
        );
        let mut values = vec![Value::Real(group_ms.get()); 2];
        values.extend(conditions.values);
        Ok(all(
            self.connection,
            &sql,
            params_from_iter(values),
            |row| {
                crate::sql::from_row!(row => UsageCostGroupRow {
                    bucket_start_ms, model_id, cost_usd, input_tokens, output_tokens, session_count
                })
            },
        )?)
    }

    /// How many of these sessions have a row in the stretch of time.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn count_sessions_represented(
        &self,
        window: UsageWindow<'_>,
        session_record_ids: &[String],
    ) -> Result<Number> {
        if session_record_ids.is_empty() {
            return Ok(Number::ZERO);
        }
        let mut conditions = Conditions::default();
        conditions.add_records(session_record_ids);
        conditions.add_window(window);
        let sql = format!("SELECT COUNT(*) FROM usage_history{}", conditions.to_sql());
        let count = first(
            self.connection,
            &sql,
            params_from_iter(conditions.values),
            |row| at(row, 0),
        )?;
        Ok(count.unwrap_or(Number::ZERO))
    }

    /// What these sessions cost in the stretch of time.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn sum_sessions_represented(
        &self,
        window: UsageWindow<'_>,
        session_record_ids: &[String],
    ) -> Result<RepresentedUsage> {
        if session_record_ids.is_empty() {
            return Ok(RepresentedUsage::default());
        }
        let mut conditions = Conditions::default();
        conditions.add_records(session_record_ids);
        conditions.add_window(window);
        let sql = format!(
            "SELECT COALESCE(SUM(total_cost_usd), 0) AS cost_usd,
                    COALESCE(SUM(total_input_tokens), 0) AS input_tokens,
                    COALESCE(SUM(total_output_tokens), 0) AS output_tokens
             FROM usage_history{}",
            conditions.to_sql()
        );
        let sums = first(
            self.connection,
            &sql,
            params_from_iter(conditions.values),
            |row| crate::sql::from_row!(row => RepresentedUsage { cost_usd, input_tokens, output_tokens }),
        )?;
        Ok(sums.unwrap_or_default())
    }
}

fn read_rollup(row: &Row<'_>) -> rusqlite::Result<UsageRollupRow> {
    crate::sql::from_row!(row => UsageRollupRow {
        model_id, model_display_name, agent, effort, input_tokens, output_tokens, cost_usd, session_count
    })
}

fn set_git_stats(
    connection: &Connection,
    session_record_id: &str,
    stats: UsageHistoryGitStatsInput,
) -> rusqlite::Result<usize> {
    let sql = "UPDATE usage_history SET lines_added = ?, lines_removed = ?, files_changed = ? WHERE session_record_id = ?";
    let values = (
        stats.lines_added.get(),
        stats.lines_removed.get(),
        stats.files_changed.get(),
        session_record_id,
    );
    run(connection, sql, values)
}
