//! What each Design agent session spent (`design-agent-usage-repository.ts`). A Design agent has no row in
//! `sessions`.

use kangentic_database::Stamps;
use kangentic_shared_types::Number;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::sql::{all, at, column, first, run};

/// What an agent last reported about a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordDesignAgentUsageInput {
    /// The terminal's session id.
    pub session_id: String,
    /// The task it draws for.
    pub task_id: String,
    /// The agent's own conversation, which a resumed session shares with the one before it.
    pub conversation_id: Option<String>,
    pub agent: Option<String>,
    pub model_id: Option<String>,
    pub model_display_name: Option<String>,
    /// `None` is the agent's own level.
    pub effort: Option<String>,
    pub session_started_at: String,
    /// The running cost of the whole conversation, not of this session.
    pub cumulative_cost_usd: Number,
    /// The running time of the whole conversation.
    pub cumulative_duration_ms: Option<Number>,
    /// What the context window held last, not the tokens used.
    pub context_input_tokens: Number,
    pub context_output_tokens: Number,
    pub tool_call_count: Number,
    pub compaction_count: Number,
}

/// A stored session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentUsageRow {
    #[serde(flatten)]
    pub usage: RecordDesignAgentUsageInput,
    pub recorded_at: String,
}

pub struct DesignAgentUsageRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> DesignAgentUsageRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// Writes a session's latest numbers. A value the agent stopped reporting keeps the one stored.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record(&self, input: &RecordDesignAgentUsageInput) -> Result<()> {
        run(
            self.connection,
            "INSERT INTO design_agent_usage (
               session_id, task_id, conversation_id, agent, model_id, model_display_name, effort,
               session_started_at, recorded_at, cumulative_cost_usd, cumulative_duration_ms,
               context_input_tokens, context_output_tokens, tool_call_count, compaction_count
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(session_id) DO UPDATE SET
               conversation_id = COALESCE(excluded.conversation_id, design_agent_usage.conversation_id),
               agent = COALESCE(excluded.agent, design_agent_usage.agent),
               model_id = COALESCE(excluded.model_id, design_agent_usage.model_id),
               model_display_name = COALESCE(excluded.model_display_name, design_agent_usage.model_display_name),
               effort = COALESCE(excluded.effort, design_agent_usage.effort),
               recorded_at = excluded.recorded_at,
               cumulative_cost_usd = excluded.cumulative_cost_usd,
               cumulative_duration_ms = COALESCE(excluded.cumulative_duration_ms, design_agent_usage.cumulative_duration_ms),
               context_input_tokens = excluded.context_input_tokens,
               context_output_tokens = excluded.context_output_tokens,
               tool_call_count = excluded.tool_call_count,
               compaction_count = excluded.compaction_count",
            params![
                input.session_id,
                input.task_id,
                input.conversation_id,
                input.agent,
                input.model_id,
                input.model_display_name,
                input.effort,
                input.session_started_at,
                self.stamps.now(),
                input.cumulative_cost_usd.get(),
                input.cumulative_duration_ms.map(Number::get),
                input.context_input_tokens.get(),
                input.context_output_tokens.get(),
                input.tool_call_count.get(),
                input.compaction_count.get(),
            ],
        )?;
        Ok(())
    }

    /// The task a session drew for, by the session's id or its conversation's.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn task_of_session(&self, any_id: &str) -> Result<Option<String>> {
        let sql = "SELECT task_id FROM design_agent_usage WHERE session_id = ? OR conversation_id = ? ORDER BY session_started_at DESC LIMIT 1";
        Ok(first(self.connection, sql, [any_id, any_id], |row| {
            at(row, 0)
        })?)
    }

    /// A task's sessions, oldest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_task(&self, task_id: &str) -> Result<Vec<DesignAgentUsageRow>> {
        let sql = "SELECT * FROM design_agent_usage WHERE task_id = ? ORDER BY session_started_at, session_id";
        Ok(all(self.connection, sql, [task_id], |row| {
            Ok(DesignAgentUsageRow {
                usage: RecordDesignAgentUsageInput {
                    session_id: column(row, "session_id")?,
                    task_id: column(row, "task_id")?,
                    conversation_id: column(row, "conversation_id")?,
                    agent: column(row, "agent")?,
                    model_id: column(row, "model_id")?,
                    model_display_name: column(row, "model_display_name")?,
                    effort: column(row, "effort")?,
                    session_started_at: column(row, "session_started_at")?,
                    cumulative_cost_usd: column(row, "cumulative_cost_usd")?,
                    cumulative_duration_ms: column(row, "cumulative_duration_ms")?,
                    context_input_tokens: column(row, "context_input_tokens")?,
                    context_output_tokens: column(row, "context_output_tokens")?,
                    tool_call_count: column(row, "tool_call_count")?,
                    compaction_count: column(row, "compaction_count")?,
                },
                recorded_at: column(row, "recorded_at")?,
            })
        })?)
    }
}
