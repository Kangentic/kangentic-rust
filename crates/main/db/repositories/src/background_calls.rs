//! The agent calls Kangentic makes on its own (`background-call-repository.ts`): a check, a summary, a title.
//! None of them is a session.
//!
//! Tokens and cost are missing, never 0, when the agent reported none.

use kangentic_shared_types::{
    AgentCallUsage, BackgroundCallJob, BackgroundCallOutcome, Number, OrUnknown,
};
use rusqlite::{Connection, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::sql::{all, column, run};
use kangentic_shared_domain::js::round;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordBackgroundCallInput {
    pub id: String,
    pub job: BackgroundCallJob,
    pub task_id: Option<String>,
    pub swimlane_id: Option<String>,
    pub agent: String,
    /// The model that was asked for, or `None` for the agent's own default.
    pub requested_model: Option<String>,
    pub effort: Option<String>,
    /// What the agent reported, if anything.
    pub usage: Option<AgentCallUsage>,
    pub duration_ms: Number,
    pub outcome: BackgroundCallOutcome,
    /// Why the call failed.
    pub detail: Option<String>,
    pub started_at: String,
}

/// The calls of one stretch of time, job, agent and model.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCallGroupRow {
    pub bucket_start_ms: Number,
    pub job: OrUnknown<BackgroundCallJob>,
    pub agent: String,
    /// The model that answered, else the one that was asked for.
    pub model_id: Option<String>,
    pub calls: Number,
    pub failed_calls: Number,
    /// The calls that reported their tokens. The sums cover only these.
    pub reported_calls: Number,
    pub input_tokens: Number,
    pub cache_creation_input_tokens: Number,
    pub cache_read_input_tokens: Number,
    pub output_tokens: Number,
    pub cost_usd: Option<Number>,
    pub duration_ms: Number,
}

/// One call made for a task.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskBackgroundCallRow {
    pub id: String,
    pub job: OrUnknown<BackgroundCallJob>,
    pub swimlane_id: Option<String>,
    /// The model that answered, else the one that was asked for.
    pub model_id: Option<String>,
    pub effort: Option<String>,
    pub tokens: Option<Number>,
    pub cost_usd: Option<Number>,
    pub duration_ms: Number,
    pub started_at: String,
}

pub struct BackgroundCallRepository<'a> {
    connection: &'a Connection,
}

impl<'a> BackgroundCallRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// # Errors
    /// When the id is taken, or `SQLite` fails.
    pub fn record(&self, input: &RecordBackgroundCallInput) -> Result<()> {
        let usage = input.usage.as_ref();
        let duration_ms = round(input.duration_ms.get()).max(0.0);
        run(
            self.connection,
            "INSERT INTO background_calls
               (id, job, task_id, swimlane_id, agent, requested_model, model, effort,
                input_tokens, cache_creation_input_tokens, cache_read_input_tokens, output_tokens, cost_usd,
                duration_ms, outcome, detail, started_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                input.id,
                input.job.as_str(),
                input.task_id,
                input.swimlane_id,
                input.agent,
                input.requested_model,
                usage.and_then(|usage| usage.model.as_ref()),
                input.effort,
                usage.map(|usage| usage.input_tokens.get()),
                usage.map(|usage| usage.cache_creation_input_tokens.get()),
                usage.map(|usage| usage.cache_read_input_tokens.get()),
                usage.map(|usage| usage.output_tokens.get()),
                usage.and_then(|usage| usage.cost_usd).map(Number::get),
                duration_ms,
                input.outcome.as_str(),
                input.detail,
                input.started_at,
            ],
        )?;
        Ok(())
    }

    /// Every call made for a task, oldest first. Empty for a database that has no table for them yet, which
    /// the search worker can meet.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_task(&self, task_id: &str) -> Result<Vec<TaskBackgroundCallRow>> {
        if !self.has_table()? {
            return Ok(Vec::new());
        }
        let sql = "
            SELECT id, job, swimlane_id, COALESCE(model, requested_model) AS model_id, effort,
                   CASE
                     WHEN input_tokens IS NULL AND output_tokens IS NULL
                       AND cache_creation_input_tokens IS NULL AND cache_read_input_tokens IS NULL THEN NULL
                     ELSE COALESCE(input_tokens, 0) + COALESCE(output_tokens, 0)
                       + COALESCE(cache_creation_input_tokens, 0) + COALESCE(cache_read_input_tokens, 0)
                   END AS tokens,
                   cost_usd, duration_ms, started_at
            FROM background_calls
            WHERE task_id = ?
            ORDER BY started_at ASC";
        Ok(all(self.connection, sql, [task_id], |row| {
            Ok(TaskBackgroundCallRow {
                id: column(row, "id")?,
                job: column(row, "job")?,
                swimlane_id: column(row, "swimlane_id")?,
                model_id: column(row, "model_id")?,
                effort: column(row, "effort")?,
                tokens: column(row, "tokens")?,
                cost_usd: column(row, "cost_usd")?,
                duration_ms: column(row, "duration_ms")?,
                started_at: column(row, "started_at")?,
            })
        })?)
    }

    /// The calls from `since` up to and without `until`, in stretches of `group_ms` counted from 1970, by job,
    /// agent and model. A bound that is `None` leaves that side open.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_groups(
        &self,
        since: Option<&str>,
        until: Option<&str>,
        group_ms: Number,
    ) -> Result<Vec<BackgroundCallGroupRow>> {
        if !self.has_table()? {
            return Ok(Vec::new());
        }
        let mut conditions = "CAST(strftime('%s', started_at) AS INTEGER) IS NOT NULL".to_owned();
        let mut values = vec![Value::Real(group_ms.get()), Value::Real(group_ms.get())];
        for (bound, condition) in [
            (since, " AND started_at >= ?"),
            (until, " AND started_at < ?"),
        ] {
            if let Some(time) = bound {
                conditions.push_str(condition);
                values.push(Value::Text(time.to_owned()));
            }
        }
        let sql = format!(
            "SELECT
               CAST(CAST(strftime('%s', started_at) AS INTEGER) * 1000 / ? AS INTEGER) * ? AS bucketStartMs,
               job,
               agent,
               COALESCE(model, requested_model) AS modelId,
               COUNT(*) AS calls,
               SUM(CASE WHEN outcome = 'succeeded' THEN 0 ELSE 1 END) AS failedCalls,
               COUNT(input_tokens) AS reportedCalls,
               COALESCE(SUM(input_tokens), 0) AS inputTokens,
               COALESCE(SUM(cache_creation_input_tokens), 0) AS cacheCreationInputTokens,
               COALESCE(SUM(cache_read_input_tokens), 0) AS cacheReadInputTokens,
               COALESCE(SUM(output_tokens), 0) AS outputTokens,
               SUM(cost_usd) AS costUsd,
               COALESCE(SUM(duration_ms), 0) AS durationMs
             FROM background_calls
             WHERE {conditions}
             GROUP BY bucketStartMs, job, agent, modelId
             ORDER BY bucketStartMs ASC, job ASC"
        );
        Ok(all(
            self.connection,
            &sql,
            params_from_iter(values),
            |row| {
                Ok(BackgroundCallGroupRow {
                    bucket_start_ms: column(row, "bucketStartMs")?,
                    job: column(row, "job")?,
                    agent: column(row, "agent")?,
                    model_id: column(row, "modelId")?,
                    calls: column(row, "calls")?,
                    failed_calls: column(row, "failedCalls")?,
                    reported_calls: column(row, "reportedCalls")?,
                    input_tokens: column(row, "inputTokens")?,
                    cache_creation_input_tokens: column(row, "cacheCreationInputTokens")?,
                    cache_read_input_tokens: column(row, "cacheReadInputTokens")?,
                    output_tokens: column(row, "outputTokens")?,
                    cost_usd: column(row, "costUsd")?,
                    duration_ms: column(row, "durationMs")?,
                })
            },
        )?)
    }

    fn has_table(&self) -> Result<bool> {
        Ok(self.connection.table_exists(None, "background_calls")?)
    }
}
