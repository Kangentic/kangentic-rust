//! A task as the index holds it (`task-record.ts`): its title, labels, summary and description.
//!
//! Only what it says. Its column, cost and pull request are read from the board when a question needs them, so
//! moving a task changes no passage and embeds nothing.

use std::borrow::Cow;

use jiff::tz::TimeZone;
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::Deserialize;
use serde_json::Value;

use crate::chunk::{passages, windows};

/// One more when the text or its passages change, so that every record is read again.
pub const TASK_RECORD_VERSION: u32 = 1;

/// How much of a description goes in one passage, under the title.
const CHUNK_UNITS: usize = 1_600;
/// How much of a paragraph that was cut is said again in the next passage.
const OVERLAP_UNITS: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskRecordSource {
    /// The task's id, or `backlog:<id>`.
    pub doc_id: String,
    /// None for an item of the backlog.
    pub task_id: Option<String>,
    pub title: String,
    pub description: String,
    pub labels: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub summary: Option<String>,
    pub summary_at: Option<String>,
}

/// When a record last changed: when it was edited, or when a summary of it was written.
#[must_use]
pub fn record_changed_ms(
    updated_at: &str,
    summary_at: Option<&str>,
    zone: &TimeZone,
) -> Option<Number> {
    [Some(updated_at), summary_at]
        .into_iter()
        .flatten()
        .filter_map(|time| js::parse_date(time, zone))
        .max()
        .map(Number::from)
}

/// A description in pieces: whole paragraphs where they fit.
fn split_description(description: &str) -> Vec<String> {
    let description = if description.contains('\r') {
        Cow::Owned(description.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(description)
    };
    let mut pieces = Vec::new();
    let mut buffer = String::new();
    let mut units = 0;
    // A third line end in a row goes to the next paragraph, and the trim takes it off.
    for paragraph in description.split("\n\n").map(js::trim) {
        if paragraph.is_empty() {
            continue;
        }
        let paragraph_units = js::length(paragraph);
        if !buffer.is_empty() && units + 2 + paragraph_units > CHUNK_UNITS {
            pieces.push(std::mem::take(&mut buffer));
        }
        if paragraph_units > CHUNK_UNITS {
            let windows = windows(paragraph, CHUNK_UNITS, OVERLAP_UNITS);
            pieces.extend(windows.into_iter().map(Cow::into_owned));
        } else if buffer.is_empty() {
            buffer.push_str(paragraph);
            units = paragraph_units;
        } else {
            buffer.push_str("\n\n");
            buffer.push_str(paragraph);
            units += 2 + paragraph_units;
        }
    }
    if !buffer.is_empty() {
        pieces.push(buffer);
    }
    pieces
}

/// A record as passages. Each opens with the title, so that one from the middle of a long description still says
/// which task it is about.
#[must_use]
pub fn task_record_chunks(record: &TaskRecordSource, zone: &TimeZone) -> Vec<ChunkInput> {
    let title = js::trim(&record.title);
    let mut header = if title.is_empty() { "Untitled" } else { title }.to_owned();
    let labels = record.labels.iter().map(|label| js::trim(label));
    let labels: Vec<&str> = labels.filter(|label| !label.is_empty()).collect();
    if !labels.is_empty() {
        header.push_str(&format!("\nLabels: {}", labels.join(", ")));
    }
    let summary = record.summary.as_deref().map(js::trim);
    if let Some(summary) = summary.filter(|summary| !summary.is_empty()) {
        header.push_str(&format!("\nSummary: {summary}"));
    }
    let pieces = split_description(&record.description);
    let texts = if pieces.is_empty() {
        vec![header]
    } else {
        let piece = |piece| format!("{header}\n\n{piece}");
        pieces.into_iter().map(piece).collect()
    };
    // When it was made, which stays when the task moves.
    let at = js::parse_date(&record.created_at, zone).map(Number::from);
    passages(texts, "record", at)
}

/// The labels of a task, which the database has as a JSON list. Anything else is no label.
#[must_use]
pub fn parse_labels(raw: Option<&str>) -> Vec<String> {
    let parsed = raw.and_then(|raw| serde_json::from_str::<Vec<Value>>(raw).ok());
    let labels = parsed
        .into_iter()
        .flatten()
        .filter_map(|label| match label {
            Value::String(label) => Some(label),
            _ => None,
        });
    labels.collect()
}
