//! The ledger of what each turn used (`conversation-usage-store.ts`).
//!
//! It outlives the agent's own transcript, and a search index that is made anew does not touch it.

use kangentic_database::write_transaction;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_shared_types::{
    ConversationTurnUsageRecord, Number, SubagentUsageTotals, TaskFanOut, TranscriptBlock,
    TranscriptEntry, TranscriptTurnUsage,
};
use kangentic_usage_stats::GroupedTurnUsageRow;
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};

/// The most turns one transaction writes.
pub const TURNS_PER_TRANSACTION: usize = 200;
/// How far a subagent of a subagent is followed back.
const MAX_SPAWN_CHAIN_DEPTH: usize = 8;

/// What one turn used.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnUsageInput {
    pub turn_uuid: String,
    pub ts: Option<Number>,
    pub model: Option<String>,
    pub usage: TranscriptTurnUsage,
    /// The subagent that ran the turn. None for the conversation's own.
    pub subagent_id: Option<String>,
    pub agent_type: Option<String>,
    pub spawn_depth: Option<Number>,
    pub parent_tool_use_id: Option<String>,
}

/// Whose turns they are.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TurnUsageOwner {
    pub agent_session_id: Option<String>,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
}

/// The call that started a subagent, and the turn that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentSpawnLink {
    pub tool_use_id: String,
    pub turn_uuid: String,
}

/// What one conversation of a task used, its subagents included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskConversationUsageRow {
    pub agent_session_id: Option<String>,
    pub turns: Number,
    pub fresh_input_tokens: Number,
    pub cache_write_tokens: Number,
    pub cache_read_tokens: Number,
    pub output_tokens: Number,
}

/// The turns whose agent said what they used.
#[must_use]
pub fn turn_usage_records(entries: &[TranscriptEntry]) -> Vec<TurnUsageInput> {
    let records = entries.iter().filter_map(|entry| match entry {
        TranscriptEntry::Assistant {
            uuid,
            ts,
            model,
            usage: Some(usage),
            ..
        } => Some(TurnUsageInput {
            turn_uuid: uuid.clone(),
            ts: Some(*ts),
            model: model.clone(),
            usage: *usage,
            subagent_id: None,
            agent_type: None,
            spawn_depth: None,
            parent_tool_use_id: None,
        }),
        _ => None,
    });
    records.collect()
}

/// The calls of the tools that start a subagent.
#[must_use]
pub fn turn_spawn_links(
    entries: &[TranscriptEntry],
    spawn_tool_names: &[&str],
) -> Vec<SubagentSpawnLink> {
    let calls = entries.iter().flat_map(|entry| {
        let (turn_uuid, blocks) = match entry {
            TranscriptEntry::Assistant { uuid, blocks, .. } => (uuid.as_str(), blocks.as_slice()),
            _ => ("", &[][..]),
        };
        blocks.iter().map(move |block| (turn_uuid, block))
    });
    let links = calls.filter_map(|(turn_uuid, block)| match block {
        TranscriptBlock::ToolUse { id, name, .. }
            if spawn_tool_names.contains(&name.as_str()) && !id.is_empty() =>
        {
            Some(SubagentSpawnLink {
                tool_use_id: id.clone(),
                turn_uuid: turn_uuid.to_owned(),
            })
        }
        _ => None,
    });
    links.collect()
}

fn number(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<Number>> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a JavaScript number is one as well"
    )]
    Ok(match row.get_ref(column)? {
        ValueRef::Integer(value) => Some(Number::new(value as f64)),
        ValueRef::Real(value) => Some(Number::new(value)),
        _ => None,
    })
}

/// A sum or a count, which is there in every row.
fn total(row: &Row<'_>, column: &str) -> rusqlite::Result<Number> {
    Ok(number(row, column)?.unwrap_or_default())
}

fn to_record(row: &Row<'_>) -> rusqlite::Result<ConversationTurnUsageRecord> {
    Ok(ConversationTurnUsageRecord {
        turn_uuid: row.get("turn_uuid")?,
        agent_session_id: row.get("agent_session_id")?,
        session_id: row.get("session_id")?,
        task_id: row.get("task_id")?,
        model: row.get("model")?,
        ts: number(row, "ts")?,
        usage: TranscriptTurnUsage {
            input_tokens: total(row, "input_tokens")?,
            output_tokens: total(row, "output_tokens")?,
            cache_creation_input_tokens: total(row, "cache_creation_input_tokens")?,
            cache_read_input_tokens: total(row, "cache_read_input_tokens")?,
        },
        recorded_at: row.get("recorded_at")?,
        subagent_id: row.get("subagent_id")?,
        agent_type: row.get("agent_type")?,
        spawn_depth: number(row, "spawn_depth")?,
        parent_tool_use_id: row.get("parent_tool_use_id")?,
    })
}

/// The ledger of one project.
#[derive(Debug, Clone, Copy)]
pub struct ConversationUsageStore<'connection>(&'connection Connection);

impl<'connection> ConversationUsageStore<'connection> {
    #[must_use]
    pub const fn new(connection: &'connection Connection) -> Self {
        Self(connection)
    }

    /// Writes the turns, each once by its id: a conversation that was resumed repeats those before it. A turn that is
    /// there as it is stays unwritten.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn record_turns(
        &self,
        owner: &TurnUsageOwner,
        turns: &[TurnUsageInput],
        now: &str,
    ) -> Result<(), IndexError> {
        for batch in turns.chunks(TURNS_PER_TRANSACTION) {
            write_transaction(self.0, |connection| {
                let mut upsert = connection.prepare_cached(UPSERT_TURN)?;
                for turn in batch {
                    upsert.execute(params![
                        turn.turn_uuid,
                        owner.agent_session_id,
                        owner.session_id,
                        owner.task_id,
                        turn.model,
                        turn.ts.map(Number::get),
                        turn.usage.input_tokens.get(),
                        turn.usage.output_tokens.get(),
                        turn.usage.cache_creation_input_tokens.get(),
                        turn.usage.cache_read_input_tokens.get(),
                        now,
                        turn.subagent_id,
                        turn.agent_type,
                        turn.spawn_depth.map(Number::get),
                        turn.parent_tool_use_id,
                    ])?;
                }
                Ok::<_, IndexError>(())
            })?;
        }
        Ok(())
    }

    /// # Errors
    /// When the database cannot be written.
    pub fn record_spawn_links(
        &self,
        links: &[SubagentSpawnLink],
        now: &str,
    ) -> Result<(), IndexError> {
        for batch in links.chunks(TURNS_PER_TRANSACTION) {
            write_transaction(self.0, |connection| {
                let mut upsert = connection.prepare_cached(
                    "INSERT INTO turn_spawn_links (tool_use_id, turn_uuid, recorded_at)
                     VALUES (?, ?, ?)
                     ON CONFLICT(tool_use_id) DO UPDATE SET
                       turn_uuid = excluded.turn_uuid,
                       recorded_at = excluded.recorded_at
                     WHERE turn_uuid IS NOT excluded.turn_uuid",
                )?;
                for link in batch {
                    upsert.execute(params![link.tool_use_id, link.turn_uuid, now])?;
                }
                Ok::<_, IndexError>(())
            })?;
        }
        Ok(())
    }

    /// The task's own turns, without those of its subagents.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn for_task(&self, task_id: &str) -> Result<Vec<ConversationTurnUsageRecord>, IndexError> {
        let sql = "SELECT * FROM conversation_turn_usage
                   WHERE task_id = ? AND subagent_id IS NULL ORDER BY ts ASC";
        self.rows(sql, vec![task_id.to_owned().into()], to_record)
    }

    /// The session's own turns, without those of its subagents.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn for_session(
        &self,
        session_id: &str,
    ) -> Result<Vec<ConversationTurnUsageRecord>, IndexError> {
        let sql = "SELECT * FROM conversation_turn_usage
                   WHERE session_id = ? AND subagent_id IS NULL ORDER BY ts ASC";
        self.rows(sql, vec![session_id.to_owned().into()], to_record)
    }

    /// These turns, without any of a subagent.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn for_turns(
        &self,
        turn_uuids: &[String],
    ) -> Result<Vec<ConversationTurnUsageRecord>, IndexError> {
        if turn_uuids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; turn_uuids.len()].join(",");
        let sql = format!(
            "SELECT * FROM conversation_turn_usage WHERE turn_uuid IN ({placeholders}) AND subagent_id IS NULL"
        );
        let turns = turn_uuids.iter().cloned().map(Value::from).collect();
        self.rows(&sql, turns, to_record)
    }

    /// The turns from `since_ms` until `until_ms`, by groups of `group_ms` and model. Each has its share of the cost of
    /// the sessions that began from `cost_since` until `cost_until`.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn grouped_usage_since(
        &self,
        since_ms: Option<Number>,
        group_ms: Number,
        until_ms: Option<Number>,
        cost_since: Option<&str>,
        cost_until: Option<&str>,
    ) -> Result<Vec<GroupedTurnUsageRow>, IndexError> {
        let mut turn_where = "subagent_id IS NULL AND ts IS NOT NULL".to_owned();
        let mut turn_window: Vec<Value> = Vec::new();
        for (clause, bound) in [(" AND ts >= ?", since_ms), (" AND ts < ?", until_ms)] {
            if let Some(bound) = bound {
                turn_where.push_str(clause);
                turn_window.push(bound.get().into());
            }
        }
        let mut cost_where = String::new();
        let mut cost_window: Vec<Value> = Vec::new();
        for (clause, bound) in [
            ("session_started_at >= ?", cost_since),
            ("session_started_at < ?", cost_until),
        ] {
            if let Some(bound) = bound {
                cost_where.push_str(if cost_window.is_empty() {
                    " WHERE "
                } else {
                    " AND "
                });
                cost_where.push_str(clause);
                cost_window.push(bound.to_owned().into());
            }
        }
        let sql = format!(
            "WITH session_tokens AS (
               SELECT session_id AS sessionId, SUM(input_tokens + output_tokens) AS totalTokens
               FROM conversation_turn_usage
               WHERE {turn_where}
               GROUP BY session_id
             ),
             session_cost AS (
               SELECT session_record_id AS sessionId, total_cost_usd AS costUsd
               FROM usage_history{cost_where}
             )
             SELECT
               CAST(ts / ? AS INTEGER) * ? AS bucketStartMs,
               model AS modelId,
               SUM(input_tokens) AS inputTokens,
               SUM(output_tokens) AS outputTokens,
               SUM(cache_creation_input_tokens) AS cacheCreationTokens,
               SUM(cache_read_input_tokens) AS cacheReadTokens,
               COUNT(*) AS turnCount,
               SUM(CASE
                 WHEN session_cost.costUsd IS NOT NULL
                  AND session_cost.costUsd != 0
                  AND session_tokens.totalTokens > 0
                 THEN session_cost.costUsd * ((input_tokens + output_tokens) * 1.0 / session_tokens.totalTokens)
                 ELSE 0
               END) AS allocatedCostUsd
             FROM conversation_turn_usage
             LEFT JOIN session_tokens ON session_tokens.sessionId = conversation_turn_usage.session_id
             LEFT JOIN session_cost ON session_cost.sessionId = conversation_turn_usage.session_id
             WHERE {turn_where}
             GROUP BY bucketStartMs, model
             ORDER BY bucketStartMs ASC, MIN(ts) ASC"
        );
        let group = Value::from(group_ms.get());
        let values = [
            turn_window.clone(),
            cost_window,
            vec![group.clone(), group],
            turn_window,
        ]
        .concat();
        self.rows(&sql, values, |row| {
            Ok(GroupedTurnUsageRow {
                bucket_start_ms: total(row, "bucketStartMs")?,
                model_id: row.get("modelId")?,
                input_tokens: total(row, "inputTokens")?,
                output_tokens: total(row, "outputTokens")?,
                cache_creation_tokens: total(row, "cacheCreationTokens")?,
                cache_read_tokens: total(row, "cacheReadTokens")?,
                turn_count: total(row, "turnCount")?,
                allocated_cost_usd: total(row, "allocatedCostUsd")?,
            })
        })
    }

    /// When the first turn was, of those that say when they were.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn earliest_turn_ms(&self) -> Result<Option<Number>, IndexError> {
        let sql = "SELECT MIN(ts) AS earliestMs FROM conversation_turn_usage WHERE ts IS NOT NULL";
        Ok(self.0.query_row(sql, [], |row| number(row, "earliestMs"))?)
    }

    /// What each conversation of a task used, the first one first.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn task_conversation_usage(
        &self,
        task_id: &str,
    ) -> Result<Vec<TaskConversationUsageRow>, IndexError> {
        let sql = "SELECT
               agent_session_id AS agentSessionId,
               COUNT(*) AS turns,
               SUM(input_tokens) AS freshInputTokens,
               SUM(cache_creation_input_tokens) AS cacheWriteTokens,
               SUM(cache_read_input_tokens) AS cacheReadTokens,
               SUM(output_tokens) AS outputTokens
             FROM conversation_turn_usage
             WHERE task_id = ?
               AND (input_tokens + output_tokens + cache_creation_input_tokens + cache_read_input_tokens) > 0
               AND (model IS NULL OR NOT (model LIKE '<%' AND model LIKE '%>'))
             GROUP BY agent_session_id
             ORDER BY MIN(ts) ASC";
        self.rows(sql, vec![task_id.to_owned().into()], |row| {
            Ok(TaskConversationUsageRow {
                agent_session_id: row.get("agentSessionId")?,
                turns: total(row, "turns")?,
                fresh_input_tokens: total(row, "freshInputTokens")?,
                cache_write_tokens: total(row, "cacheWriteTokens")?,
                cache_read_tokens: total(row, "cacheReadTokens")?,
                output_tokens: total(row, "outputTokens")?,
            })
        })
    }

    /// What the subagents used, by their type.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn subagent_totals_by_type(
        &self,
        since_ms: Option<Number>,
        until_ms: Option<Number>,
        task_id: Option<&str>,
    ) -> Result<Vec<SubagentUsageTotals>, IndexError> {
        let mut clauses = "subagent_id IS NOT NULL".to_owned();
        let mut values: Vec<Value> = Vec::new();
        for (clause, bound) in [
            (
                " AND task_id = ?",
                task_id.map(|task_id| task_id.to_owned().into()),
            ),
            (
                " AND ts IS NOT NULL AND ts >= ?",
                since_ms.map(|bound| bound.get().into()),
            ),
            (
                " AND ts IS NOT NULL AND ts < ?",
                until_ms.map(|bound| bound.get().into()),
            ),
        ] {
            if let Some(bound) = bound {
                clauses.push_str(clause);
                values.push(bound);
            }
        }
        let sql = format!(
            "SELECT
               agent_type AS agentType,
               SUM(input_tokens) AS inputTokens,
               SUM(output_tokens) AS outputTokens,
               SUM(cache_creation_input_tokens) AS cacheCreationTokens,
               SUM(cache_read_input_tokens) AS cacheReadTokens,
               COUNT(*) AS turnCount,
               COUNT(DISTINCT subagent_id) AS subagentCount,
               SUM(CASE WHEN spawn_depth >= 2 THEN 1 ELSE 0 END) AS nestedTurnCount,
               COUNT(DISTINCT CASE WHEN spawn_depth >= 2 THEN subagent_id END) AS nestedSubagentCount,
               MAX(spawn_depth) AS maxSpawnDepth
             FROM conversation_turn_usage
             WHERE {clauses}
             GROUP BY agent_type
             ORDER BY cacheReadTokens DESC, outputTokens DESC"
        );
        self.rows(&sql, values, |row| {
            Ok(SubagentUsageTotals {
                agent_type: row.get("agentType")?,
                input_tokens: total(row, "inputTokens")?,
                output_tokens: total(row, "outputTokens")?,
                cache_creation_tokens: total(row, "cacheCreationTokens")?,
                cache_read_tokens: total(row, "cacheReadTokens")?,
                turn_count: total(row, "turnCount")?,
                subagent_count: total(row, "subagentCount")?,
                nested_turn_count: total(row, "nestedTurnCount")?,
                nested_subagent_count: total(row, "nestedSubagentCount")?,
                max_spawn_depth: number(row, "maxSpawnDepth")?,
            })
        })
    }

    /// What the subagents of a task used, by the turn of the conversation that started them, however many subagents
    /// are in between.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn task_fan_outs(&self, task_id: &str) -> Result<Vec<TaskFanOut>, IndexError> {
        let sql = format!(
            "WITH RECURSIVE
             subagent_parent AS (
               SELECT DISTINCT subagent_id, parent_tool_use_id
               FROM conversation_turn_usage
               WHERE task_id = ? AND subagent_id IS NOT NULL
             ),
             root AS (
               SELECT sp.subagent_id AS subagent_id, parent.turn_uuid AS root_turn_uuid, 1 AS level
               FROM subagent_parent sp
               JOIN turn_spawn_links link ON link.tool_use_id = sp.parent_tool_use_id
               JOIN conversation_turn_usage parent ON parent.turn_uuid = link.turn_uuid
               WHERE parent.subagent_id IS NULL
               UNION ALL
               SELECT sp.subagent_id, ancestor.root_turn_uuid, ancestor.level + 1
               FROM subagent_parent sp
               JOIN turn_spawn_links link ON link.tool_use_id = sp.parent_tool_use_id
               JOIN conversation_turn_usage parent ON parent.turn_uuid = link.turn_uuid
               JOIN root ancestor ON ancestor.subagent_id = parent.subagent_id
               WHERE parent.subagent_id IS NOT NULL AND ancestor.level < {MAX_SPAWN_CHAIN_DEPTH}
             )
             SELECT
               root.root_turn_uuid AS driverTurnUuid,
               MIN(driver.ts) AS driverTs,
               SUM(usage.input_tokens) AS inputTokens,
               SUM(usage.output_tokens) AS outputTokens,
               SUM(usage.cache_creation_input_tokens) AS cacheCreationTokens,
               SUM(usage.cache_read_input_tokens) AS cacheReadTokens,
               COUNT(*) AS turnCount,
               COUNT(DISTINCT usage.subagent_id) AS subagentCount,
               MAX(usage.spawn_depth) AS maxSpawnDepth,
               GROUP_CONCAT(DISTINCT usage.agent_type) AS agentTypesCsv
             FROM conversation_turn_usage usage
             LEFT JOIN (
               SELECT subagent_id, MIN(root_turn_uuid) AS root_turn_uuid
               FROM root
               GROUP BY subagent_id
             ) root ON root.subagent_id = usage.subagent_id
             LEFT JOIN conversation_turn_usage driver ON driver.turn_uuid = root.root_turn_uuid
             WHERE usage.task_id = ? AND usage.subagent_id IS NOT NULL
             GROUP BY root.root_turn_uuid
             ORDER BY cacheReadTokens DESC, outputTokens DESC"
        );
        let task = Value::from(task_id.to_owned());
        self.rows(&sql, vec![task.clone(), task], |row| {
            let agent_types: Option<String> = row.get("agentTypesCsv")?;
            Ok(TaskFanOut {
                driver_turn_uuid: row.get("driverTurnUuid")?,
                driver_ts: number(row, "driverTs")?,
                input_tokens: total(row, "inputTokens")?,
                output_tokens: total(row, "outputTokens")?,
                cache_creation_tokens: total(row, "cacheCreationTokens")?,
                cache_read_tokens: total(row, "cacheReadTokens")?,
                turn_count: total(row, "turnCount")?,
                subagent_count: total(row, "subagentCount")?,
                max_spawn_depth: number(row, "maxSpawnDepth")?,
                agent_types: agent_types
                    .filter(|types| !types.is_empty())
                    .map(|types| types.split(',').map(str::to_owned).collect())
                    .unwrap_or_default(),
            })
        })
    }

    fn rows<T>(
        &self,
        sql: &str,
        values: Vec<Value>,
        read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, IndexError> {
        let mut statement = self.0.prepare_cached(sql)?;
        let rows = statement.query_map(params_from_iter(values), read)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

const UPSERT_TURN: &str = "INSERT INTO conversation_turn_usage
     (turn_uuid, agent_session_id, session_id, task_id, model, ts,
      input_tokens, output_tokens, cache_creation_input_tokens,
      cache_read_input_tokens, recorded_at,
      subagent_id, agent_type, spawn_depth, parent_tool_use_id)
   VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
   ON CONFLICT(turn_uuid) DO UPDATE SET
     agent_session_id = excluded.agent_session_id,
     session_id = excluded.session_id,
     task_id = excluded.task_id,
     model = excluded.model,
     ts = excluded.ts,
     input_tokens = excluded.input_tokens,
     output_tokens = excluded.output_tokens,
     cache_creation_input_tokens = excluded.cache_creation_input_tokens,
     cache_read_input_tokens = excluded.cache_read_input_tokens,
     recorded_at = excluded.recorded_at,
     subagent_id = excluded.subagent_id,
     agent_type = excluded.agent_type,
     spawn_depth = excluded.spawn_depth,
     parent_tool_use_id = excluded.parent_tool_use_id
   WHERE agent_session_id IS NOT excluded.agent_session_id
     OR session_id IS NOT excluded.session_id
     OR task_id IS NOT excluded.task_id
     OR model IS NOT excluded.model
     OR ts IS NOT excluded.ts
     OR input_tokens IS NOT excluded.input_tokens
     OR output_tokens IS NOT excluded.output_tokens
     OR cache_creation_input_tokens IS NOT excluded.cache_creation_input_tokens
     OR cache_read_input_tokens IS NOT excluded.cache_read_input_tokens
     OR subagent_id IS NOT excluded.subagent_id
     OR agent_type IS NOT excluded.agent_type
     OR spawn_depth IS NOT excluded.spawn_depth
     OR parent_tool_use_id IS NOT excluded.parent_tool_use_id";
