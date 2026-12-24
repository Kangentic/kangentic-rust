//! `session-history-parser.ts`: how full Claude's context is, from the conversation it writes.

use std::time::Duration;

use kangentic_agent_claude::claude::model_display_name::humanize_claude_model_id;
use kangentic_agent_claude::claude::transcript_locator::{ClaudeTranscriptLocator, ClaudeTranscriptQuery};
use kangentic_agent_common::agent::cli_print::parse_json_line;
use kangentic_shared_types::{Number, SessionUsageModel, SessionUsagePatch, SessionUsagePatchContextWindow};
use serde_json::{Map, Value};

const LOCATE_ATTEMPTS: usize = 120;
const LOCATE_INTERVAL: Duration = Duration::from_millis(500);

/// `ClaudeSessionHistoryParser.locate(options)`: the conversation's file, which Claude may write only later. `None`
/// when it is not there after a minute.
pub async fn locate_claude_session_history(
    locator: &ClaudeTranscriptLocator,
    query: &ClaudeTranscriptQuery,
) -> Option<String> {
    for _ in 0..LOCATE_ATTEMPTS {
        let (locator, query) = (locator.clone(), query.clone());
        let found = tokio::task::spawn_blocking(move || locator.find(&query)).await;
        if let Ok(Some(path)) = found {
            return Some(path);
        }
        tokio::time::sleep(LOCATE_INTERVAL).await;
    }
    None
}

/// `numberOrZero(record[key])`
fn number_or_zero(record: &Map<String, Value>, key: &str) -> f64 {
    record.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// What an answer of the main conversation says it used.
fn usage_of(line: &str) -> Option<SessionUsagePatch> {
    let record = parse_json_line(line)?;
    let is_side_chain = record.get("isSidechain") == Some(&Value::Bool(true));
    if record.get("type")?.as_str() != Some("assistant") || is_side_chain {
        return None;
    }
    let message = record.get("message")?.as_object()?;
    let model = message.get("model")?.as_str()?;
    if model.is_empty() || model == "<synthetic>" {
        return None;
    }
    let usage = message.get("usage")?.as_object()?;
    let cache_tokens = number_or_zero(usage, "cache_creation_input_tokens")
        + number_or_zero(usage, "cache_read_input_tokens");
    let input = number_or_zero(usage, "input_tokens") + cache_tokens;
    if input <= 0.0 {
        return None;
    }
    let window = SessionUsagePatchContextWindow {
        used_tokens: Some(Number::new(input)),
        cache_tokens: Some(Number::new(cache_tokens)),
        total_input_tokens: Some(Number::new(input)),
        total_output_tokens: Some(Number::new(number_or_zero(usage, "output_tokens"))),
        ..SessionUsagePatchContextWindow::default()
    };
    Some(SessionUsagePatch {
        context_window: Some(window),
        model: Some(SessionUsageModel {
            id: model.to_owned(),
            display_name: humanize_claude_model_id(model).unwrap_or_else(|| model.to_owned()),
            effort: None,
            reported_by_agent: None,
        }),
        ..SessionUsagePatch::default()
    })
}

/// `ClaudeSessionHistoryParser.parse(content, mode)`: the usage of the last answer in this part of the file. It has
/// no size of the window, because the file does not say it. The original's list of events is always empty and its
/// activity always `null`, and the mode changes nothing.
#[must_use]
pub fn parse_claude_session_history(content: &str) -> Option<SessionUsagePatch> {
    content.split('\n').rev().find_map(usage_of)
}
