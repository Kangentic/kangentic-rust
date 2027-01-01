//! An agent's answer to one question, read from the JSON lines its command writes.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_print::{
    CliPrintDefaults, CliPrintError, CliRuns, RunCliPrintOptions, parse_json_line,
    pick_string_field,
};
use kangentic_shared_types::{AgentCallUsage, Number};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::js;

type Record = Map<String, Value>;

pub const ANSWER_OUTPUT_BUDGET: usize = 32_768;
pub const ANSWER_TIMEOUT_MS: u64 = 120_000;
/// Room for a stream, which repeats the answer in small parts.
pub const ANSWER_STREAM_OUTPUT_BUDGET: usize = 8 * 1024 * 1024;
pub const ANSWER_JSON_OUTPUT_BUDGET: usize = ANSWER_OUTPUT_BUDGET * 2;

/// What an agent does while it answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AnswerStreamEvent {
    Text { text: String },
    Tool { name: String },
}

/// The agent's own words for why it gave no answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct AnswerFailed(pub String);

fn is_type(record: &Record, name: &str) -> bool {
    record.get("type").and_then(Value::as_str) == Some(name)
}

/// `text.split(/\r?\n/)`
fn lines(text: &str) -> impl DoubleEndedIterator<Item = &str> {
    let last = text.rfind('\n').map_or(0, |end| end + 1);
    let whole = text[..last].split_terminator('\n');
    whole
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .chain(std::iter::once(&text[last..]))
}

fn text_of(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    (!text.is_empty()).then(|| text.to_owned())
}

fn events_of_message(record: &Record) -> Vec<AnswerStreamEvent> {
    let content = record
        .get("message")
        .and_then(|message| message.get("content"));
    let content = content
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let event = |block: &Value| match block.get("type")?.as_str()? {
        "text" => text_of(block.get("text")).map(|text| AnswerStreamEvent::Text { text }),
        "tool_use" => Some(AnswerStreamEvent::Tool {
            name: block.get("name")?.as_str()?.to_owned(),
        }),
        _ => None,
    };
    content.iter().filter_map(event).collect()
}

fn event_of_part(record: &Record) -> Option<AnswerStreamEvent> {
    let event = record.get("event")?;
    match event.get("type")?.as_str()? {
        "content_block_delta" => {
            let delta = event.get("delta")?;
            let is_text = delta.get("type")?.as_str()? == "text_delta";
            let text = text_of(delta.get("text")).filter(|_| is_text)?;
            Some(AnswerStreamEvent::Text { text })
        }
        "content_block_start" => {
            let block = event.get("content_block")?;
            let is_tool = block.get("type")?.as_str()? == "tool_use";
            let name = block.get("name")?.as_str().filter(|_| is_tool)?;
            Some(AnswerStreamEvent::Tool {
                name: name.to_owned(),
            })
        }
        _ => None,
    }
}

/// Puts the lines of a stream together from the parts it arrives in.
#[derive(Debug, Default)]
pub struct StreamLines {
    pending: String,
}

impl StreamLines {
    /// Hands every line that is whole now to `on_line`.
    pub fn push(&mut self, chunk: &str, mut on_line: impl FnMut(&str)) {
        // What waits here has no line end, so only the chunk is searched.
        let end = chunk.rfind('\n').map(|end| self.pending.len() + end);
        self.pending.push_str(chunk);
        let Some(end) = end else {
            return;
        };
        for line in self.pending[..end].split('\n') {
            on_line(line.strip_suffix('\r').unwrap_or(line));
        }
        self.pending.drain(..=end);
    }
}

/// A notice of the API's, which the agent writes as if it were an answer.
fn is_api_error_notice(record: &Record) -> bool {
    let model = record
        .get("message")
        .and_then(|message| message.get("model"));
    record.get("is_api_error_message") == Some(&Value::Bool(true))
        || model.and_then(Value::as_str) == Some("<synthetic>")
}

/// Reads an answer while it is written. A stream that comes in parts repeats them as a whole message, which is
/// then left out.
#[derive(Debug, Default)]
pub struct AnswerStreamReducer {
    saw_partial: bool,
}

impl AnswerStreamReducer {
    pub fn read(&mut self, line: &str) -> Vec<AnswerStreamEvent> {
        let Some(record) = parse_json_line(line) else {
            return Vec::new();
        };
        if is_type(&record, "stream_event") {
            self.saw_partial = true;
            return event_of_part(&record).into_iter().collect();
        }
        if is_type(&record, "assistant") && !self.saw_partial && !is_api_error_notice(&record) {
            return events_of_message(&record);
        }
        Vec::new()
    }
}

/// `if (isError) throw`
fn check_result(record: &Record, result: Option<&str>) -> Result<(), AnswerFailed> {
    if record.get("is_error") != Some(&Value::Bool(true)) {
        return Ok(());
    }
    let message = result.map(str::to_owned).or_else(|| error_text(record));
    Err(AnswerFailed(message.unwrap_or_else(|| {
        "the agent reported an error".to_owned()
    })))
}

fn error_text(record: &Record) -> Option<String> {
    fn filled(text: &str) -> Option<String> {
        let text = js::trim(text);
        (!text.is_empty()).then(|| text.to_owned())
    }
    fn describe(value: &Value) -> Option<String> {
        match value {
            Value::String(text) => filled(text),
            Value::Array(parts) => {
                let parts: Vec<String> = parts.iter().filter_map(describe).collect();
                (!parts.is_empty()).then(|| parts.join("; "))
            }
            Value::Object(error) => filled(error.get("message")?.as_str()?),
            _ => None,
        }
    }
    let named = ["error", "errors", "message"]
        .into_iter()
        .find_map(|key| record.get(key).and_then(describe));
    named.or_else(|| {
        let subtype = record.get("subtype")?.as_str()?;
        (!subtype.is_empty() && subtype != "success").then(|| subtype.replace('_', " "))
    })
}

/// What `typeof value === 'object'` lets through. An array has none of the names that are read.
fn members(value: &Value) -> Option<&Record> {
    static NOTHING: LazyLock<Record> = LazyLock::new(Record::new);
    match value {
        Value::Object(members) => Some(members),
        Value::Array(_) => Some(&NOTHING),
        _ => None,
    }
}

fn token_count(record: &Record, key: &str) -> f64 {
    let count = record.get(key).and_then(Value::as_f64);
    count.filter(|count| *count >= 0.0).unwrap_or_default()
}

/// What an answer cost, from the record that ends it. The model is the one that wrote the most.
#[must_use]
pub fn usage_from_result_record(record: &Record) -> Option<AgentCallUsage> {
    let reported_cost = record.get("total_cost_usd").and_then(Value::as_f64);
    if let Some(usage) = usage_by_model(record, reported_cost) {
        return Some(usage);
    }
    let usage = members(record.get("usage")?)?;
    Some(AgentCallUsage {
        model: None,
        input_tokens: Number::new(token_count(usage, "input_tokens")),
        cache_creation_input_tokens: Number::new(token_count(usage, "cache_creation_input_tokens")),
        cache_read_input_tokens: Number::new(token_count(usage, "cache_read_input_tokens")),
        output_tokens: Number::new(token_count(usage, "output_tokens")),
        cost_usd: reported_cost.map(Number::new),
    })
}

fn usage_by_model(record: &Record, reported_cost: Option<f64>) -> Option<AgentCallUsage> {
    let by_index: Record;
    let models = match record.get("modelUsage")? {
        Value::Object(models) => models,
        // `Object.entries` names the parts of an array by their index.
        Value::Array(models) => {
            let named = models.iter().enumerate();
            by_index = named
                .map(|(index, usage)| (index.to_string(), usage.clone()))
                .collect();
            &by_index
        }
        _ => return None,
    };
    let [mut input, mut created, mut read, mut output] = [0.0; 4];
    let mut most: Option<(f64, &String)> = None;
    let mut summed_cost: Option<f64> = None;
    for (model, usage) in js::in_property_order(models) {
        let Some(usage) = members(usage) else {
            continue;
        };
        let written = token_count(usage, "outputTokens");
        input += token_count(usage, "inputTokens");
        created += token_count(usage, "cacheCreationInputTokens");
        read += token_count(usage, "cacheReadInputTokens");
        output += written;
        if most.is_none_or(|(tokens, _)| written > tokens) {
            most = Some((written, model));
        }
        if let Some(cost) = usage.get("costUSD").and_then(Value::as_f64) {
            summed_cost = Some(summed_cost.unwrap_or_default() + cost);
        }
    }
    let (_, model) = most?;
    Some(AgentCallUsage {
        model: Some(model.clone()),
        input_tokens: Number::new(input),
        cache_creation_input_tokens: Number::new(created),
        cache_read_input_tokens: Number::new(read),
        output_tokens: Number::new(output),
        cost_usd: reported_cost.or(summed_cost).map(Number::new),
    })
}

/// The answer in the last result record of the output, or nothing without one. `on_usage` gets what it cost, also
/// when the answer failed.
///
/// # Errors
/// When the agent reported an error.
pub fn extract_json_result(
    stdout: &str,
    on_usage: impl FnOnce(AgentCallUsage),
) -> Result<String, AnswerFailed> {
    let mut records = lines(stdout).rev().filter_map(parse_json_line);
    let Some(record) = records.find(|record| is_type(record, "result")) else {
        return Ok(String::new());
    };
    if let Some(usage) = usage_from_result_record(&record) {
        on_usage(usage);
    }
    let result = pick_string_field(&record, "result");
    check_result(&record, result)?;
    Ok(result.unwrap_or_default().to_owned())
}

fn message_text(record: &Record) -> String {
    let text = |event| match event {
        AnswerStreamEvent::Text { text } => text,
        AnswerStreamEvent::Tool { .. } => String::new(),
    };
    events_of_message(record).into_iter().map(text).collect()
}

/// The messages of an answer so far.
#[derive(Default)]
struct Messages {
    last: String,
    all: String,
}

impl Messages {
    fn add(&mut self, record: &Record) {
        let text = message_text(record);
        if text.is_empty() {
            return;
        }
        if !self.all.is_empty() {
            self.all.push('\n');
        }
        self.all.push_str(&text);
        self.last = text;
    }
}

/// The answer in a stream: its first result that says something, else the last message, else every message of a
/// stream that was cut off.
///
/// # Errors
/// When the agent reported an error.
pub fn extract_streamed_answer(
    stdout: &str,
    mut on_usage: impl FnMut(AgentCallUsage),
) -> Result<String, AnswerFailed> {
    let mut messages = Messages::default();
    let mut saw_result = false;
    for record in lines(stdout).filter_map(parse_json_line) {
        if is_type(&record, "result") {
            saw_result = true;
            if let Some(usage) = usage_from_result_record(&record) {
                on_usage(usage);
            }
            let result = pick_string_field(&record, "result");
            check_result(&record, result)?;
            if let Some(result) = result {
                return Ok(result.to_owned());
            }
        } else if is_type(&record, "assistant") {
            messages.add(&record);
        }
    }
    Ok(if saw_result {
        messages.last
    } else {
        messages.all
    })
}

/// The agent's last message, which is the answer of an agent whose result holds every message.
///
/// # Errors
/// When the agent reported an error.
pub fn extract_last_turn_answer(stdout: &str) -> Result<String, AnswerFailed> {
    let mut messages = Messages::default();
    let mut result_text = String::new();
    for record in lines(stdout).filter_map(parse_json_line) {
        if is_type(&record, "result") {
            let result = pick_string_field(&record, "result");
            check_result(&record, result)?;
            if let Some(result) = result {
                result.clone_into(&mut result_text);
            }
        } else if is_type(&record, "assistant") {
            messages.add(&record);
        }
    }
    let answers = [messages.last, result_text, messages.all];
    Ok(answers
        .into_iter()
        .find(|answer| !answer.is_empty())
        .unwrap_or_default())
}

/// What a run gets that says nothing else about it.
pub const ANSWER_DEFAULTS: CliPrintDefaults = CliPrintDefaults {
    timeout: Duration::from_millis(ANSWER_TIMEOUT_MS),
    output_budget: ANSWER_OUTPUT_BUDGET,
    shape: |raw| clean_answer_output(raw).to_owned(),
};

/// `runCliPrintAnswer`: gives the CLI a question, and answers with all it says.
///
/// The original has no `shape` among these options, so one that is given is not used.
pub fn run_cli_print_answer(
    runs: &Arc<CliRuns>,
    options: RunCliPrintOptions,
) -> impl Future<Output = Result<String, CliPrintError>> + Send + 'static {
    runs.run_cli_print(
        RunCliPrintOptions {
            shape: None,
            ..options
        },
        ANSWER_DEFAULTS,
    )
}

/// The answer as it came, for it may hold code and several paragraphs.
#[must_use]
pub fn clean_answer_output(raw: &str) -> &str {
    js::trim(raw)
}
