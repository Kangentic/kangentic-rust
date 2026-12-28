//! `transcript-usage.ts`: the tokens and the tool calls of a session.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_i18n::compare_text;
use kangentic_shared_types::{Number, TranscriptToolCounts, TranscriptUsage};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, Row, params_from_iter};
use serde_json::{Map, Value};

use super::history::OpenCodeStore;
use super::messages::{open_code_turn_usage, parse_json_record};
use super::transcript::{OpenCodeMessageStore, open_code_message_store, or_without_table};
use crate::js;
use crate::store::{TimeWindow, text_column, tool_stat};

/// An estimate of the tokens in a text.
const CHARS_PER_TOKEN: u64 = 4;

/// `assistantUsage(tokens)`: what the model read, from the cache or not, and what it wrote.
pub(crate) fn assistant_usage(tokens: Option<&Value>) -> Option<TranscriptUsage> {
    let usage = open_code_turn_usage(tokens)?;
    let input = [
        usage.input_tokens,
        usage.cache_read_input_tokens,
        usage.cache_creation_input_tokens,
    ];
    Some(TranscriptUsage {
        input_tokens: Number::new(input.iter().map(|tokens| tokens.get()).sum()),
        output_tokens: usage.output_tokens,
    })
}

/// The sum of the answers that used something. `None` without one.
pub(crate) fn usage_sum(
    answers: impl IntoIterator<Item = TranscriptUsage>,
) -> Option<TranscriptUsage> {
    let used =
        |usage: &TranscriptUsage| usage.input_tokens.get() + usage.output_tokens.get() != 0.0;
    answers
        .into_iter()
        .filter(used)
        .reduce(|sum, usage| TranscriptUsage {
            input_tokens: Number::new(sum.input_tokens.get() + usage.input_tokens.get()),
            output_tokens: Number::new(sum.output_tokens.get() + usage.output_tokens.get()),
        })
}

/// `toolResultText(state)`: what an OpenCode 2 tool answered.
pub(crate) fn tool_result_text(state: Option<&Value>) -> String {
    let Some(state) = state.and_then(Value::as_object) else {
        return String::new();
    };
    let text = |record: &Map<String, Value>, name: &str| {
        let text = record.get(name).and_then(Value::as_str);
        text.map(str::to_owned)
    };
    if let Some(output) = text(state, "output") {
        return output;
    }
    if let Some(content) = state.get("content").and_then(Value::as_array) {
        let texts = content
            .iter()
            .filter_map(|item| text(item.as_object()?, "text"));
        return texts.collect();
    }
    text(state, "error")
        .or_else(|| text(js::record(state, "error"), "message"))
        .unwrap_or_default()
}

/// One call of a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolCall {
    pub id: String,
    pub name: String,
    /// The size of its result.
    pub characters: u64,
}

/// What holds a query to the window, and the values it needs.
fn window_clause(window: TimeWindow, column: &str) -> (String, Vec<SqlValue>) {
    let bounds = [(window.since_ms, ">="), (window.until_ms, "<")];
    let bounds = bounds
        .into_iter()
        .filter_map(|(bound, sign)| Some((bound?, sign)));
    bounds
        .map(|(bound, sign)| {
            (
                format!(" AND {column} {sign} ?"),
                SqlValue::Real(bound.get()),
            )
        })
        .unzip()
}

/// Runs a query about one session. `values` come after its id.
fn rows_of<T>(
    database: &Connection,
    sql: &str,
    session_id: &str,
    values: Vec<SqlValue>,
    map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let mut statement = database.prepare(sql)?;
    let values = std::iter::once(SqlValue::Text(session_id.to_owned())).chain(values);
    let rows = statement.query_map(params_from_iter(values), map)?;
    rows.collect()
}

/// A call whose id and name are texts.
fn tool_call(row: &Row<'_>) -> rusqlite::Result<Option<ToolCall>> {
    let characters: Option<i64> = row.get("characters")?;
    let (id, name) = (text_column(row, "callId")?, text_column(row, "tool")?);
    Ok(id.zip(name).map(|(id, name)| ToolCall {
        id,
        name,
        characters: characters
            .and_then(|size| u64::try_from(size).ok())
            .unwrap_or(0),
    }))
}

fn v1_tool_calls(
    database: &Connection,
    session_id: &str,
    window: TimeWindow,
    with_characters: bool,
) -> rusqlite::Result<Vec<ToolCall>> {
    let (clause, values) = window_clause(window, "time_created");
    let (characters, order) = if with_characters {
        (
            "length(coalesce(json_extract(data, '$.state.output'), json_extract(data, '$.state.error'), ''))",
            "ORDER BY time_created ASC, id ASC",
        )
    } else {
        ("0", "")
    };
    let sql = format!(
        "SELECT json_extract(data, '$.callID') AS callId, json_extract(data, '$.tool') AS tool, {characters} AS characters
         FROM part WHERE session_id = ? AND json_extract(data, '$.type') = 'tool'{clause} {order}"
    );
    let calls = rows_of(database, &sql, session_id, values, tool_call)?;
    Ok(calls.into_iter().flatten().collect())
}

/// The length of what [`tool_result_text`] reads, for a part. As in the original, `SQLite` counts an emoji here as one
/// character, and a call inside its message counts it as two.
const PART_RESULT_CHARACTERS: &str = "CASE
  WHEN json_type(part.data, '$.state.output') = 'text' THEN length(json_extract(part.data, '$.state.output'))
  WHEN json_type(part.data, '$.state.content') = 'array' THEN (
    SELECT coalesce(SUM(length(json_extract(item.value, '$.text'))), 0) FROM json_each(part.data, '$.state.content') AS item
  )
  WHEN json_type(part.data, '$.state.error') = 'text' THEN length(json_extract(part.data, '$.state.error'))
  ELSE length(coalesce(json_extract(part.data, '$.state.error.message'), ''))
END";

/// The calls inside a message, and the ones beside it since 2.4, in the conversation's order.
fn v2_tool_calls(
    database: &Connection,
    session_id: &str,
    window: TimeWindow,
    with_characters: bool,
) -> rusqlite::Result<Vec<ToolCall>> {
    let (clause, values) = window_clause(window, "time_created");
    let sql = format!(
        "SELECT seq, data FROM session_message WHERE session_id = ? AND type = 'assistant'
         AND CASE WHEN json_valid(data) THEN json_array_length(data, '$.content') ELSE 0 END > 0{clause} ORDER BY seq ASC"
    );
    let messages = rows_of(database, &sql, session_id, values, |row| {
        let seq: i64 = row.get("seq")?;
        Ok((seq, text_column(row, "data")?.unwrap_or_default()))
    })?;
    let mut calls: Vec<((i64, i64), ToolCall)> = Vec::new();
    for (seq, data) in messages {
        let message = parse_json_record(&data).unwrap_or_default();
        let content = message.get("content").and_then(Value::as_array);
        let blocks = content.into_iter().flatten();
        calls.extend((0..).zip(blocks).filter_map(|(index, block)| {
            let text = |name| block.get(name).and_then(Value::as_str);
            let (id, name) = (text("id")?, text("name")?);
            (text("type") == Some("tool")).then(|| {
                let result = with_characters.then(|| tool_result_text(block.get("state")));
                let call = ToolCall {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    characters: result.map_or(0, |result| js::length(&result) as u64),
                };
                ((seq, index), call)
            })
        }));
    }
    let (clause, values) = window_clause(window, "part.time_created");
    let characters = if with_characters {
        PART_RESULT_CHARACTERS
    } else {
        "0"
    };
    let sql = format!(
        "SELECT coalesce(part.call_id, json_extract(part.data, '$.id')) AS callId, json_extract(part.data, '$.name') AS tool,
                {characters} AS characters, message.seq AS seq, part.ordinal AS ordinal
         FROM session_part AS part JOIN session_message AS message ON message.id = part.message_id
         WHERE part.session_id = ? AND part.type = 'tool' AND json_valid(part.data){clause}"
    );
    let parts = rows_of(database, &sql, session_id, values, |row| {
        let place = (row.get("seq")?, row.get("ordinal")?);
        Ok(tool_call(row)?.map(|call| (place, call)))
    });
    calls.extend(or_without_table(parts, Vec::new())?.into_iter().flatten());
    calls.sort_by_key(|(place, _)| *place);
    Ok(calls.into_iter().map(|(_, call)| call).collect())
}

/// How often each tool was called, the most used first. A call that was stored twice counts once.
pub(crate) fn tool_counts_of<'call>(
    calls: impl IntoIterator<Item = &'call ToolCall>,
) -> Option<TranscriptToolCounts> {
    let mut seen = HashSet::new();
    let mut count_by_name: IndexMap<&str, u32> = IndexMap::new();
    for call in calls {
        if seen.insert(call.id.as_str()) {
            *count_by_name.entry(&call.name).or_default() += 1;
        }
    }
    if seen.is_empty() {
        return None;
    }
    count_by_name.sort_by(|name, count, other_name, other_count| {
        other_count
            .cmp(count)
            .then_with(|| compare_text(name, other_name))
    });
    let breakdown = count_by_name
        .iter()
        .map(|(name, count)| tool_stat(name, *count, None));
    Some(TranscriptToolCounts {
        tool_call_count: Number::from(seen.len() as u64),
        tool_breakdown: breakdown.collect(),
    })
}

/// The tokens each tool answered. A call that was stored twice counts at its last result.
pub(crate) fn tool_result_tokens_of<'call>(
    calls: impl IntoIterator<Item = &'call ToolCall>,
) -> IndexMap<String, Number> {
    let last_by_id: IndexMap<&str, &ToolCall> = calls
        .into_iter()
        .map(|call| (call.id.as_str(), call))
        .collect();
    let mut tokens_by_name: IndexMap<String, u64> = IndexMap::new();
    for call in last_by_id.values() {
        *tokens_by_name.entry(call.name.clone()).or_default() +=
            call.characters.div_ceil(CHARS_PER_TOKEN);
    }
    let tokens = tokens_by_name.into_iter();
    tokens
        .map(|(name, tokens)| (name, Number::from(tokens)))
        .collect()
}

impl OpenCodeStore {
    /// `readOpenCodeTranscriptUsageAtPath(dbPath, sessionId)`
    #[must_use]
    pub fn transcript_usage(&self, db_path: &str, session_id: &str) -> Option<TranscriptUsage> {
        self.with_database(db_path, None, |database| {
            let sql = match open_code_message_store(database, session_id)? {
                OpenCodeMessageStore::V1 => {
                    "SELECT json_extract(data, '$.tokens') AS tokens FROM message WHERE session_id = ? AND json_extract(data, '$.role') = 'assistant'"
                }
                OpenCodeMessageStore::V2 => {
                    "SELECT json_extract(data, '$.tokens') AS tokens FROM session_message WHERE session_id = ? AND type = 'assistant'"
                }
            };
            let answers = rows_of(database, sql, session_id, Vec::new(), |row| text_column(row, "tokens"))?;
            let usages = answers.into_iter().filter_map(|tokens| {
                let tokens = parse_json_record(&tokens?)?;
                assistant_usage(Some(&Value::Object(tokens)))
            });
            Ok(usage_sum(usages))
        })
    }

    /// `None` for a database that cannot be read.
    fn tool_calls(
        &self,
        db_path: &str,
        session_id: &str,
        window: TimeWindow,
        with_characters: bool,
    ) -> Option<Vec<ToolCall>> {
        self.with_database(db_path, None, |database| {
            let read = match open_code_message_store(database, session_id)? {
                OpenCodeMessageStore::V1 => v1_tool_calls,
                OpenCodeMessageStore::V2 => v2_tool_calls,
            };
            read(database, session_id, window, with_characters).map(Some)
        })
    }

    /// `readOpenCodeToolResultTokensAtPath(dbPath, sessionId, timeWindow)`
    #[must_use]
    pub fn tool_result_tokens(
        &self,
        db_path: &str,
        session_id: &str,
        window: TimeWindow,
    ) -> Option<IndexMap<String, Number>> {
        let calls = self.tool_calls(db_path, session_id, window, true)?;
        Some(tool_result_tokens_of(&calls))
    }

    /// `readOpenCodeToolCountsAtPath(dbPath, sessionId, timeWindow)`
    #[must_use]
    pub fn tool_counts(
        &self,
        db_path: &str,
        session_id: &str,
        window: TimeWindow,
    ) -> Option<TranscriptToolCounts> {
        tool_counts_of(&self.tool_calls(db_path, session_id, window, false)?)
    }
}
