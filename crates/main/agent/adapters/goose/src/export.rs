//! `export-reader.ts`: the conversation of a Goose on a host, as `goose session export` prints it.

use indexmap::IndexMap;
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::conversation::cap_to_newest_entries;
use kangentic_shared_types::{Number, TranscriptEntry, TranscriptToolCounts, TranscriptUsage};
use serde_json::{Map, Value};

use super::messages::{
    GooseMessageRow, MapGooseRowsOptions, ToolCallTally, map_goose_rows, tally_tool_rows,
};
use crate::js;
use crate::store::TimeWindow;

/// One export, as the rows the database would hold.
#[derive(Debug, Clone)]
pub struct GooseExport {
    pub rows: Vec<GooseMessageRow>,
    pub model: Option<String>,
    pub usage: Option<TranscriptUsage>,
}

fn lifetime_usage(document: &Map<String, Value>) -> Option<TranscriptUsage> {
    let accumulated = js::record(document, "accumulated_usage");
    let latest = js::record(document, "usage");
    let tokens = |name| js::number(accumulated.get(name)).or_else(|| js::number(latest.get(name)));
    let (input_tokens, output_tokens) = (tokens("input_tokens"), tokens("output_tokens"));
    (input_tokens.is_some() || output_tokens.is_some()).then(|| TranscriptUsage {
        input_tokens: input_tokens.unwrap_or_default(),
        output_tokens: output_tokens.unwrap_or_default(),
    })
}

/// `parseGooseExport(text)`. `None` for anything that is not an export.
#[must_use]
pub fn parse_goose_export(text: &str) -> Option<GooseExport> {
    let document = js::parse_json(text)?;
    let document = document.as_object()?;
    let messages = document.get("conversation")?.as_array()?;
    let rows = (1..).zip(messages).filter_map(|(id, message)| {
        let message = message.as_object()?;
        let content = message.get("content").filter(|content| !content.is_null());
        Some(GooseMessageRow {
            id,
            role: message.get("role")?.as_str()?.to_owned(),
            content_json: content.map_or_else(|| "[]".to_owned(), Value::to_string),
            created_timestamp: js::number(message.get("created")).unwrap_or_default(),
            metadata_json: message
                .get("metadata")
                .filter(|metadata| metadata.is_object())
                .map(Value::to_string),
        })
    });
    let model_name = js::record(document, "model_config").get("model_name");
    Some(GooseExport {
        rows: rows.collect(),
        model: js::full_text(model_name).map(str::to_owned),
        usage: lifetime_usage(document),
    })
}

/// `readGooseExportFile(filePath)`
#[must_use]
pub fn read_goose_export_file(files: &dyn Files, path: &str) -> Option<GooseExport> {
    parse_goose_export(&files.read_text(path).ok()?)
}

impl GooseExport {
    /// `gooseExportEntries(exported)`: the newest entries that fit in `window_bytes`.
    #[must_use]
    pub fn entries(&self, window_bytes: u64) -> Vec<TranscriptEntry> {
        let options = MapGooseRowsOptions {
            model: self.model.as_deref(),
            origin: None,
        };
        cap_to_newest_entries(map_goose_rows(&self.rows, &options), window_bytes)
    }

    fn tally(&self, window: TimeWindow) -> ToolCallTally {
        let rows = self.rows.iter();
        tally_tool_rows(
            rows.map(|row| (row.content_json.as_str(), row.created_timestamp)),
            window,
        )
    }

    /// `gooseExportToolCounts(exported, sinceMs, untilMs)`
    #[must_use]
    pub fn tool_counts(&self, window: TimeWindow) -> Option<TranscriptToolCounts> {
        self.tally(window).counts()
    }

    /// `gooseExportToolResultTokens(exported, sinceMs, untilMs)`
    #[must_use]
    pub fn tool_result_tokens(&self, window: TimeWindow) -> IndexMap<String, Number> {
        self.tally(window).result_tokens_by_tool
    }
}
