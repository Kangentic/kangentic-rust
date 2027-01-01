//! What the board knows of each task: what it cost, how long it ran, how it ended (`board-task-facts.ts`).

use jiff::tz::TimeZone;
use kangentic_shared_content::retrieval::task_fields::KnowledgeGraphTaskFacts;
use kangentic_shared_domain::js;
use kangentic_shared_types::{KnowledgeGraphNodeOutcome, Number};
use rusqlite::{Connection, Row};
use serde::{Deserialize, Serialize};

use crate::store::connection::IndexError;
use crate::store::number;

/// One row for each task. A conversation that was resumed has several sessions, and each counts its cost from
/// the conversation's start, so the highest of them is the conversation's. Tokens come from its latest session
/// that has any, and are null, never zero, when none has.
const BOARD_TASK_FACTS_SQL: &str = "WITH lineage_totals AS (
  SELECT task_id,
         SUM(lineage_cost_usd) AS cost_usd,
         SUM(lineage_duration_ms) AS duration_ms
  FROM (
    SELECT task_id,
           MAX(total_cost_usd) AS lineage_cost_usd,
           MAX(total_duration_ms) AS lineage_duration_ms
    FROM sessions
    WHERE total_cost_usd IS NOT NULL
    GROUP BY task_id, COALESCE(agent_session_id, id)
  )
  GROUP BY task_id
),
lineage_tokens AS (
  SELECT task_id,
         SUM(COALESCE(total_input_tokens, 0) + COALESCE(total_output_tokens, 0)) AS tokens
  FROM (
    SELECT task_id, total_input_tokens, total_output_tokens,
           ROW_NUMBER() OVER (
             PARTITION BY task_id, COALESCE(agent_session_id, id)
             ORDER BY started_at DESC, id DESC
           ) AS rn
    FROM sessions
    WHERE total_cost_usd IS NOT NULL
      AND (total_input_tokens IS NOT NULL OR total_output_tokens IS NOT NULL)
  )
  WHERE rn = 1
  GROUP BY task_id
),
latest_model AS (
  SELECT task_id,
         COALESCE(applied_model, model_display_name) AS model,
         ROW_NUMBER() OVER (PARTITION BY task_id ORDER BY started_at DESC, id DESC) AS rn
  FROM sessions
  WHERE COALESCE(applied_model, model_display_name) IS NOT NULL
)
SELECT t.id AS taskId,
       t.display_id AS displayId,
       t.title AS title,
       CASE
         WHEN w.role = 'done' OR t.archived_at IS NOT NULL THEN 'done'
         ELSE 'active'
       END AS outcome,
       COUNT(s.id) AS sessions,
       lineage_totals.cost_usd AS costUsd,
       lineage_totals.duration_ms AS durationMs,
       lineage_tokens.tokens AS tokens,
       MAX(COALESCE(s.exited_at, s.suspended_at, s.started_at, t.updated_at)) AS lastActivity,
       MAX(s.session_type) AS agent,
       latest_model.model AS model,
       MAX(s.files_changed) AS filesChanged,
       SUM(s.lines_added) AS linesAdded,
       SUM(s.lines_removed) AS linesRemoved,
       t.pr_number AS prNumber,
       t.pr_state AS prState
FROM tasks t
LEFT JOIN swimlanes w ON w.id = t.swimlane_id
LEFT JOIN sessions s ON s.task_id = t.id
LEFT JOIN lineage_totals ON lineage_totals.task_id = t.id
LEFT JOIN lineage_tokens ON lineage_tokens.task_id = t.id
LEFT JOIN latest_model ON latest_model.task_id = t.id AND latest_model.rn = 1
GROUP BY t.id";

/// A task as the answers to a question know it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardTaskFacts {
    pub task_id: String,
    pub display_id: Option<Number>,
    pub title: String,
    pub outcome: KnowledgeGraphNodeOutcome,
    pub sessions: Number,
    pub cost_usd: Option<Number>,
    pub duration_ms: Option<Number>,
    pub tokens: Option<Number>,
    pub last_activity_ms: Option<Number>,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub files_changed: Option<Number>,
    pub lines_added: Option<Number>,
    pub lines_removed: Option<Number>,
    pub pr_number: Option<Number>,
    pub pr_state: Option<String>,
}

impl BoardTaskFacts {
    /// The same as the columns of a table. The board knows no region of the map.
    #[must_use]
    pub fn facts(&self) -> KnowledgeGraphTaskFacts {
        KnowledgeGraphTaskFacts {
            display_id: self.display_id,
            sessions: Some(self.sessions),
            cost_usd: self.cost_usd,
            duration_ms: self.duration_ms,
            tokens: self.tokens,
            outcome: Some(self.outcome),
            last_activity_ms: self.last_activity_ms,
            region: None,
            agent: self.agent.clone(),
            model: self.model.clone(),
            files_changed: self.files_changed,
            lines_added: self.lines_added,
            lines_removed: self.lines_removed,
            pr_number: self.pr_number,
            pr_state: self.pr_state.clone(),
        }
    }
}

/// Every task of the project (`boardTaskFacts` of the store, and `toBoardTaskFacts`). `zone` reads a stored
/// time that names none.
///
/// # Errors
/// When the database does not answer.
pub fn board_task_facts(
    connection: &Connection,
    zone: &TimeZone,
) -> Result<Vec<BoardTaskFacts>, IndexError> {
    let mut statement = connection.prepare_cached(BOARD_TASK_FACTS_SQL)?;
    let rows = statement.query_map([], |row| read_facts(row, zone))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Both queries that give an outcome say `done` or `active`.
pub(crate) fn outcome_of(text: &str) -> KnowledgeGraphNodeOutcome {
    if text == "done" {
        KnowledgeGraphNodeOutcome::Done
    } else {
        KnowledgeGraphNodeOutcome::Active
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a time in milliseconds fits a JavaScript number"
)]
fn read_facts(row: &Row<'_>, zone: &TimeZone) -> rusqlite::Result<BoardTaskFacts> {
    let outcome: String = row.get("outcome")?;
    let last_activity: Option<String> = row.get("lastActivity")?;
    Ok(BoardTaskFacts {
        task_id: row.get("taskId")?,
        display_id: number(row, "displayId")?,
        title: row.get("title")?,
        outcome: outcome_of(&outcome),
        sessions: number(row, "sessions")?.unwrap_or(Number::ZERO),
        cost_usd: number(row, "costUsd")?,
        duration_ms: number(row, "durationMs")?,
        tokens: number(row, "tokens")?,
        last_activity_ms: last_activity
            .and_then(|text| js::parse_date(&text, zone))
            .map(|ms| Number::new(ms as f64)),
        agent: row.get("agent")?,
        model: row.get("model")?,
        files_changed: number(row, "filesChanged")?,
        lines_added: number(row, "linesAdded")?,
        lines_removed: number(row, "linesRemoved")?,
        pr_number: number(row, "prNumber")?,
        pr_state: row.get("prState")?,
    })
}
