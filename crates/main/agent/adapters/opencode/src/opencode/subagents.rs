//! `subagent-usage.ts`: what the subagents of a session used. Each has a session of its own that names its parent.

use std::collections::{HashMap, HashSet};

use kangentic_shared_types::{Number, TranscriptTurnUsage};
use rusqlite::{Connection, Row, Statement, params_from_iter};
use serde::Serialize;
use serde_json::Value;

use super::history::OpenCodeStore;
use super::messages::{open_code_turn_usage, parse_json_record};
use super::transcript::{OpenCodeMessageStore, open_code_message_store, or_without_table, says};
use crate::js;
use crate::store::{number_column, text_column};

const MAX_DEPTH: u32 = 8;

/// The tool that starts a subagent in OpenCode 1.
pub const OPENCODE_V1_SUBAGENT_TOOL: &str = "task";
/// The tool that starts a subagent in OpenCode 2.
pub const OPENCODE_V2_SUBAGENT_TOOL: &str = "subagent";
const SUBAGENT_TOOLS: [&str; 2] = [OPENCODE_V1_SUBAGENT_TOOL, OPENCODE_V2_SUBAGENT_TOOL];

/// One answer of a subagent: `SubagentUsageTurn` of `agent-adapter.ts`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentUsageTurn {
    pub turn_uuid: String,
    pub subagent_id: String,
    pub agent_type: Option<String>,
    pub spawn_depth: Option<u32>,
    /// The tool call that started the subagent.
    pub parent_tool_use_id: Option<String>,
    pub ts: Option<Number>,
    pub model: Option<String>,
    pub usage: TranscriptTurnUsage,
}

/// The turn a call was made in that started a subagent: `SubagentSpawnLink` of `agent-adapter.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentSpawnLink {
    pub tool_use_id: String,
    pub turn_uuid: String,
}

/// `ParsedSubagentUsage` of `agent-adapter.ts`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSubagentUsage {
    /// Whether the session had a subagent.
    pub directory_present: bool,
    /// Whether everything could be read.
    pub complete: bool,
    pub source_path: String,
    pub turns: Vec<SubagentUsageTurn>,
    /// The calls the subagents made themselves.
    pub spawn_links: Vec<SubagentSpawnLink>,
}

/// It changes when a subagent writes: `SubagentTranscriptSignature` of `agent-adapter.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentTranscriptSignature {
    pub file_count: u32,
    pub total_size: u64,
    pub max_mtime_ms: Number,
}

struct ChildSession {
    id: String,
    depth: u32,
}

/// `None` when the table cannot name a parent.
fn child_statement<'connection>(
    database: &'connection Connection,
    table: &str,
) -> rusqlite::Result<Option<Statement<'connection>>> {
    let sql =
        format!("SELECT id FROM {table} WHERE parent_id = ? ORDER BY time_created ASC, id ASC");
    match database.prepare(&sql) {
        Err(error) if says(&error, "no such table") || says(&error, "no such column") => Ok(None),
        statement => statement.map(Some),
    }
}

/// `childSessions(database, sessionId)`: the subagents, theirs behind them, down to a depth of 8.
fn child_sessions(database: &Connection, session_id: &str) -> rusqlite::Result<Vec<ChildSession>> {
    let mut statements = Vec::new();
    for table in ["session_v2", "session"] {
        statements.extend(child_statement(database, table)?);
    }
    let mut seen = HashSet::from([session_id.to_owned()]);
    let mut children: Vec<ChildSession> = Vec::new();
    let mut frontier = vec![session_id.to_owned()];
    for depth in 1..=MAX_DEPTH {
        let mut next = Vec::new();
        for parent in &frontier {
            for statement in &mut statements {
                let ids = statement.query_map([parent], |row| row.get::<_, String>(0))?;
                for id in ids {
                    let id = id?;
                    if seen.insert(id.clone()) {
                        next.push(id);
                    }
                }
            }
        }
        children.extend(next.iter().map(|id| ChildSession {
            id: id.clone(),
            depth,
        }));
        frontier = next;
    }
    Ok(children)
}

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// The stored bytes of these sessions in a table, and when it was last written to.
fn table_extent(
    database: &Connection,
    table: &str,
    ids: &[&str],
) -> rusqlite::Result<(u64, Number)> {
    let sql = format!(
        "SELECT SUM(octet_length(data)) AS size, MAX(time_updated) AS newest FROM {table} WHERE session_id IN ({})",
        placeholders(ids.len())
    );
    let extent = database.query_row(&sql, params_from_iter(ids), |row| {
        let size: Option<i64> = row.get("size")?;
        let size = size.and_then(|size| u64::try_from(size).ok());
        Ok((
            size.unwrap_or(0),
            number_column(row, "newest")?.unwrap_or_default(),
        ))
    });
    or_without_table(extent, (0, Number::ZERO))
}

/// A tool call that started a subagent, or tried to.
struct SpawnCall {
    call_id: String,
    message_id: String,
    child_id: Option<String>,
    agent_type: Option<String>,
}

fn spawn_call(row: &Row<'_>) -> rusqlite::Result<Option<SpawnCall>> {
    let Some(call_id) = text_column(row, "callId")? else {
        return Ok(None);
    };
    Ok(Some(SpawnCall {
        call_id,
        message_id: row.get("message_id")?,
        child_id: text_column(row, "childId")?,
        agent_type: text_column(row, "agentType")?,
    }))
}

fn spawn_calls(database: &Connection, session_ids: &[&str]) -> rusqlite::Result<Vec<SpawnCall>> {
    let sessions = placeholders(session_ids.len());
    let tools = placeholders(SUBAGENT_TOOLS.len());
    let in_part = format!(
        "SELECT message_id, json_extract(data, '$.callID') AS callId,
                json_extract(data, '$.state.metadata.sessionId') AS childId,
                json_extract(data, '$.state.input.subagent_type') AS agentType
         FROM part WHERE session_id IN ({sessions})
           AND json_extract(data, '$.type') = 'tool' AND json_extract(data, '$.tool') = ?"
    );
    let in_v2_part = format!(
        "SELECT message_id, json_extract(data, '$.id') AS callId,
                coalesce(json_extract(data, '$.state.metadata.sessionID'), json_extract(data, '$.state.metadata.sessionId')) AS childId,
                coalesce(json_extract(data, '$.state.input.agent'), json_extract(data, '$.state.input.subagent_type')) AS agentType
         FROM session_part WHERE session_id IN ({sessions})
           AND type = 'tool' AND json_extract(data, '$.name') IN ({tools})"
    );
    let in_v2_message = format!(
        "SELECT message.id AS message_id, json_extract(item.value, '$.id') AS callId,
                coalesce(json_extract(item.value, '$.state.metadata.sessionID'), json_extract(item.value, '$.state.metadata.sessionId')) AS childId,
                coalesce(json_extract(item.value, '$.state.input.agent'), json_extract(item.value, '$.state.input.subagent_type')) AS agentType
         FROM session_message AS message,
              json_each(CASE WHEN json_valid(message.data) AND json_type(message.data, '$.content') = 'array' THEN message.data ELSE '{{\"content\":[]}}' END, '$.content') AS item
         WHERE message.session_id IN ({sessions}) AND message.type = 'assistant'
           AND json_extract(item.value, '$.type') = 'tool' AND json_extract(item.value, '$.name') IN ({tools})"
    );
    let queries: [(String, &[&str]); 3] = [
        (in_part, &[OPENCODE_V1_SUBAGENT_TOOL]),
        (in_v2_part, &SUBAGENT_TOOLS),
        (in_v2_message, &SUBAGENT_TOOLS),
    ];
    let mut calls = Vec::new();
    for (sql, tools) in queries {
        let read = || {
            let mut statement = database.prepare(&sql)?;
            let values = params_from_iter(session_ids.iter().chain(tools));
            let rows = statement.query_map(values, spawn_call)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        };
        calls.extend(or_without_table(read(), Vec::new())?.into_iter().flatten());
    }
    Ok(calls)
}

struct ChildMessage {
    id: String,
    time_created: Option<Number>,
    data: String,
    kind: Option<String>,
}

fn child_messages(
    database: &Connection,
    store: OpenCodeMessageStore,
    child_id: &str,
) -> rusqlite::Result<Vec<ChildMessage>> {
    let sql = match store {
        OpenCodeMessageStore::V1 => {
            "SELECT id, time_created, data, NULL AS type FROM message WHERE session_id = ? ORDER BY time_created ASC, id ASC"
        }
        OpenCodeMessageStore::V2 => {
            "SELECT id, time_created, data, type FROM session_message WHERE session_id = ? ORDER BY seq ASC, id ASC"
        }
    };
    let read = || {
        let mut statement = database.prepare(sql)?;
        let rows = statement.query_map([child_id], |row| {
            Ok(ChildMessage {
                id: row.get("id")?,
                time_created: number_column(row, "time_created")?,
                data: text_column(row, "data")?.unwrap_or_default(),
                kind: text_column(row, "type")?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>()
    };
    or_without_table(read(), Vec::new())
}

/// One answer as a turn. `None` for a message that is no answer, or an answer that used nothing yet.
fn turn_of(
    message: &ChildMessage,
    store: OpenCodeMessageStore,
    child: &ChildSession,
    spawn: Option<&SpawnCall>,
) -> Option<SubagentUsageTurn> {
    let data = parse_json_record(&message.data)?;
    let text = |name: &str| data.get(name).and_then(Value::as_str);
    let is_v2 = store == OpenCodeMessageStore::V2;
    let kind = if is_v2 {
        message.kind.as_deref()
    } else {
        text("role")
    };
    let usage = open_code_turn_usage(data.get("tokens")).filter(|_| kind == Some("assistant"))?;
    let used = [
        usage.input_tokens,
        usage.output_tokens,
        usage.cache_creation_input_tokens,
        usage.cache_read_input_tokens,
    ];
    if used.iter().all(|tokens| *tokens == Number::ZERO) {
        return None;
    }
    let own_agent = text(if is_v2 { "agent" } else { "mode" });
    let model = if is_v2 {
        js::record(&data, "model").get("id").and_then(Value::as_str)
    } else {
        text("modelID")
    };
    let spawn_type = spawn.and_then(|spawn| spawn.agent_type.as_deref());
    Some(SubagentUsageTurn {
        turn_uuid: message.id.clone(),
        subagent_id: child.id.clone(),
        agent_type: spawn_type.or(own_agent).map(str::to_owned),
        spawn_depth: Some(child.depth),
        parent_tool_use_id: spawn.map(|spawn| spawn.call_id.clone()),
        ts: js::number(js::record(&data, "time").get("created")).or(message.time_created),
        model: model.map(str::to_owned),
        usage,
    })
}

impl OpenCodeStore {
    /// `statOpenCodeSubagentsAtPath(dbPath, sessionId)`. `None` for a session without a subagent.
    #[must_use]
    pub fn subagent_signature(
        &self,
        db_path: &str,
        session_id: &str,
    ) -> Option<SubagentTranscriptSignature> {
        self.with_database(db_path, None, |database| {
            let children = child_sessions(database, session_id)?;
            if children.is_empty() {
                return Ok(None);
            }
            let ids: Vec<&str> = children.iter().map(|child| child.id.as_str()).collect();
            let mut signature = SubagentTranscriptSignature {
                file_count: u32::try_from(ids.len()).unwrap_or(u32::MAX),
                total_size: 0,
                max_mtime_ms: Number::ZERO,
            };
            for table in ["message", "part", "session_message", "session_part"] {
                let (size, newest) = table_extent(database, table, &ids)?;
                signature.total_size += size;
                if newest > signature.max_mtime_ms {
                    signature.max_mtime_ms = newest;
                }
            }
            Ok(Some(signature))
        })
    }

    /// `readOpenCodeSubagentUsageAtPath(dbPath, sessionId)`
    #[must_use]
    pub fn subagent_usage(&self, db_path: &str, session_id: &str) -> ParsedSubagentUsage {
        let nothing = |complete| ParsedSubagentUsage {
            directory_present: false,
            complete,
            source_path: db_path.to_owned(),
            turns: Vec::new(),
            spawn_links: Vec::new(),
        };
        self.with_database(db_path, nothing(false), |database| {
            let children = child_sessions(database, session_id)?;
            if children.is_empty() {
                return Ok(nothing(true));
            }
            let sessions: Vec<&str> = std::iter::once(session_id)
                .chain(children.iter().map(|child| child.id.as_str()))
                .collect();
            let calls = spawn_calls(database, &sessions)?;
            let spawn_by_child: HashMap<&str, &SpawnCall> = calls
                .iter()
                .filter_map(|call| {
                    let child_id = call.child_id.as_deref().filter(|id| !id.is_empty())?;
                    Some((child_id, call))
                })
                .collect();
            let mut subagent_messages = HashSet::new();
            let mut turns = Vec::new();
            for child in &children {
                let spawn = spawn_by_child.get(child.id.as_str()).copied();
                let store = open_code_message_store(database, &child.id)?;
                for message in child_messages(database, store, &child.id)? {
                    turns.extend(turn_of(&message, store, child, spawn));
                    subagent_messages.insert(message.id);
                }
            }
            let own_calls = calls
                .iter()
                .filter(|call| subagent_messages.contains(&call.message_id));
            let spawn_links = own_calls.map(|call| SubagentSpawnLink {
                tool_use_id: call.call_id.clone(),
                turn_uuid: call.message_id.clone(),
            });
            Ok(ParsedSubagentUsage {
                directory_present: true,
                complete: true,
                source_path: db_path.to_owned(),
                spawn_links: spawn_links.collect(),
                turns,
            })
        })
    }
}
