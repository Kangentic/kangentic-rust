//! The rows a conversation draws: `display-rows.ts`.
//!
//! A result of a tool call is in the row of its call. A row whose turn did not change stays the same row, so the
//! list draws only what is new.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_domain::conversation::{ToolResultForUse, build_results_by_use_id};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_escapes;
use kangentic_shared_types::{Number, TranscriptBlock, TranscriptEntry};
use kangentic_ui_stores_board::Shared;
use serde::Serialize;
use serde_json::Value;

use super::entry::{Entry, EntryParts};

/// A part of a row's search text, in UTF-16 units, and what has to be open to see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSegment {
    pub start: usize,
    pub end: usize,
    pub expand_key: Option<String>,
}

/// What a search looks through in one row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchIndex {
    pub text: String,
    pub segments: Vec<SearchSegment>,
}

/// The results of the tool calls in one turn, by the id of the call.
#[derive(Debug, Clone, Default)]
pub struct RowResults(Rc<IndexMap<String, Entry>>);

impl RowResults {
    #[must_use]
    pub fn get(&self, tool_use_id: &str) -> Option<ToolResultForUse<'_>> {
        self.0.get(tool_use_id).and_then(result_of)
    }

    /// As the functions of `shared-domain` take them.
    #[must_use]
    pub fn by_use_id(&self) -> IndexMap<&str, ToolResultForUse<'_>> {
        let results = self.0.iter();
        results
            .filter_map(|(id, entry)| Some((id.as_str(), result_of(entry)?)))
            .collect()
    }

    /// Whether both hold the same results, not only equal ones.
    fn are_same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
            || (self.0.len() == other.0.len()
                && self
                    .0
                    .iter()
                    .all(|(id, entry)| other.0.get(id) == Some(entry)))
    }
}

/// The result an entry holds for the call it answers.
#[must_use]
pub fn result_of(entry: &Entry) -> Option<ToolResultForUse<'_>> {
    let entry: &TranscriptEntry = entry;
    let entries = std::slice::from_ref(entry);
    build_results_by_use_id(entries)
        .pop()
        .map(|(_, result)| result)
}

/// One row: a turn with the results of its tool calls.
#[derive(Debug)]
pub struct DisplayRow {
    pub uuid: String,
    pub entry: Entry,
    pub results: RowResults,
    /// How high it will be, until it is drawn and measured.
    pub estimated_height: f64,
    /// Tells whether a new version of the turn looks the same.
    pub signature: String,
    /// How long the input of each tool call is as JSON. Writing it takes long, so it is kept for the same turn.
    input_lengths: Rc<[usize]>,
    search: OnceCell<SearchIndex>,
    lower_search_text: OnceCell<String>,
}

impl DisplayRow {
    fn new(
        entry: Entry,
        results: RowResults,
        signature: String,
        input_lengths: Rc<[usize]>,
    ) -> Self {
        Self {
            uuid: entry.uuid().to_owned(),
            estimated_height: estimate_row_height(&entry),
            entry,
            results,
            signature,
            input_lengths,
            search: OnceCell::new(),
            lower_search_text: OnceCell::new(),
        }
    }

    /// Built the first time somebody asks. Most rows are never searched.
    pub fn search(&self) -> &SearchIndex {
        self.search
            .get_or_init(|| build_search_index(&self.entry, &self.results))
    }

    #[must_use]
    pub fn search_text(&self) -> &str {
        &self.search().text
    }

    /// The search text in small letters. Kept, because every row is searched for each letter the user types.
    pub fn lower_search_text(&self) -> &str {
        self.lower_search_text
            .get_or_init(|| self.search_text().to_lowercase())
    }
}

/// A row that is equal only to itself.
pub type Row = Shared<DisplayRow>;
/// All rows. It stays the same list when none of them changed.
pub type DisplayRows = Shared<Vec<Row>>;

/// Whether the user sent a slash command, such as `/commit now`.
#[must_use]
pub fn is_slash_command_row(entry: &TranscriptEntry) -> bool {
    let TranscriptEntry::User { text, .. } = entry else {
        return false;
    };
    let Some(name) = js::trim(text).strip_prefix('/') else {
        return false;
    };
    let is_word =
        |character: &char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-');
    let after = name.chars().find(|character| !is_word(character));
    name.starts_with(|first: char| first.is_ascii_alphabetic())
        && after.is_none_or(|character| js::trim(character.encode_utf8(&mut [0; 4])).is_empty())
}

/// Who a turn is from. Rows of one speaker stand closer together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerGroup {
    User,
    Agent,
    Tool,
    System,
}

impl SpeakerGroup {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
            Self::Tool => "tool",
            Self::System => "system",
        }
    }
}

#[must_use]
pub const fn speaker_group(entry: &TranscriptEntry) -> SpeakerGroup {
    match entry {
        TranscriptEntry::User { .. } => SpeakerGroup::User,
        TranscriptEntry::System { .. } => SpeakerGroup::System,
        TranscriptEntry::ToolResult { .. } => SpeakerGroup::Tool,
        TranscriptEntry::Assistant { .. } | TranscriptEntry::Unknown(_) => SpeakerGroup::Agent,
    }
}

/// In UTF-16 units.
const MAX_SEARCH_TEXT_LENGTH: usize = 16_000;

const BASE_HEIGHT: f64 = 56.0;
const LINE_HEIGHT: f64 = 20.0;
const TOOL_CARD_HEIGHT: f64 = 34.0;
const THINKING_TOGGLE_HEIGHT: f64 = 24.0;
const MIN_HEIGHT: f64 = 64.0;
const MAX_HEIGHT: f64 = 900.0;
const LINE_LENGTH: usize = 80;

fn estimate_text_height(text: &str) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let lines = text
        .split('\n')
        .map(|line| js::length(line).div_ceil(LINE_LENGTH).max(1));
    lines.sum::<usize>() as f64 * LINE_HEIGHT
}

fn estimate_row_height(entry: &TranscriptEntry) -> f64 {
    let content = match entry {
        TranscriptEntry::User { text, .. } | TranscriptEntry::System { text, .. } => {
            estimate_text_height(text)
        }
        TranscriptEntry::ToolResult { .. } => TOOL_CARD_HEIGHT,
        TranscriptEntry::Assistant { blocks, .. } => {
            let height = |block: &TranscriptBlock| match block {
                TranscriptBlock::Text { text } => estimate_text_height(text),
                TranscriptBlock::Thinking { .. } => THINKING_TOGGLE_HEIGHT,
                TranscriptBlock::ToolUse { .. } | TranscriptBlock::Unknown(_) => TOOL_CARD_HEIGHT,
            };
            blocks.iter().map(height).sum()
        }
        TranscriptEntry::Unknown(_) => 0.0,
    };
    (BASE_HEIGHT + content).clamp(MIN_HEIGHT, MAX_HEIGHT)
}

fn tool_input_text(input: &Value) -> String {
    match input {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        input => js::stringify(input),
    }
}

/// How long the input of each tool call in the turn is.
fn tool_input_lengths(entry: &TranscriptEntry) -> Rc<[usize]> {
    let TranscriptEntry::Assistant { blocks, .. } = entry else {
        return Rc::default();
    };
    let length = |block: &TranscriptBlock| match block {
        TranscriptBlock::ToolUse { input, .. } => Some(js::length(&tool_input_text(input))),
        _ => None,
    };
    blocks.iter().filter_map(length).collect()
}

#[derive(Default)]
struct SearchIndexBuilder {
    index: SearchIndex,
    length: usize,
}

impl SearchIndexBuilder {
    fn append(&mut self, text: &str, expand_key: Option<&str>) {
        if text.is_empty() {
            return;
        }
        if self.length > 0 {
            self.index.text.push(' ');
            self.length += 1;
        }
        if self.length >= MAX_SEARCH_TEXT_LENGTH {
            return;
        }
        let start = self.length;
        let wanted = js::length(text).min(MAX_SEARCH_TEXT_LENGTH - start);
        let clipped = js::first_units(text, wanted);
        self.index.text.push_str(clipped);
        if js::length(clipped) < wanted {
            // The cut goes through an emoji, and the original keeps its first half.
            self.index.text.push('\u{FFFD}');
        }
        self.length += wanted;
        self.index.segments.push(SearchSegment {
            start,
            end: self.length,
            expand_key: expand_key.map(str::to_owned),
        });
    }
}

fn build_search_index(entry: &TranscriptEntry, results: &RowResults) -> SearchIndex {
    let mut builder = SearchIndexBuilder::default();
    match entry {
        TranscriptEntry::User { text, .. } | TranscriptEntry::System { text, .. } => {
            builder.append(&strip_ansi_escapes(text), None);
        }
        TranscriptEntry::ToolResult { uuid, content, .. } => {
            builder.append(&strip_ansi_escapes(content), Some(&orphan_key(uuid)));
        }
        TranscriptEntry::Assistant { uuid, blocks, .. } => {
            for (index, block) in blocks.iter().enumerate() {
                match block {
                    TranscriptBlock::Text { text } => {
                        builder.append(&strip_ansi_escapes(text), None)
                    }
                    TranscriptBlock::Thinking { text } => {
                        builder.append(&strip_ansi_escapes(text), Some(&thinking_key(uuid, index)));
                    }
                    TranscriptBlock::ToolUse {
                        id, name, input, ..
                    } => {
                        builder.append(name, Some(id));
                        builder.append(&tool_input_text(input), Some(id));
                        if let Some(result) = results.get(id) {
                            builder.append(&strip_ansi_escapes(result.content), Some(id));
                        }
                    }
                    TranscriptBlock::Unknown(_) => {}
                }
            }
        }
        TranscriptEntry::Unknown(_) => {}
    }
    builder.index
}

/// Under this key the result of an unknown call is open.
#[must_use]
pub fn orphan_key(uuid: &str) -> String {
    format!("orphan:{uuid}")
}

/// Under this key the thinking at this place of a turn is open.
#[must_use]
pub fn thinking_key(uuid: &str, block_index: usize) -> String {
    format!("{uuid}:think:{block_index}")
}

fn compute_signature(
    entry: &TranscriptEntry,
    results: &RowResults,
    input_lengths: &[usize],
) -> String {
    let flag = |is_on: bool| if is_on { "1" } else { "0" };
    let time = Number::new(entry.ts());
    match entry {
        TranscriptEntry::User { text, .. } => format!("user|{time}|{}", js::length(text)),
        TranscriptEntry::System { subtype, text, .. } => {
            format!("system|{time}|{}|{}", subtype.as_str(), js::length(text))
        }
        TranscriptEntry::ToolResult {
            tool_use_id,
            content,
            is_error,
            ..
        } => {
            let is_error = flag(*is_error == Some(true));
            format!(
                "tool_result|{time}|{tool_use_id}|{}|{is_error}",
                js::length(content)
            )
        }
        TranscriptEntry::Assistant {
            model,
            agent_name,
            blocks,
            ..
        } => {
            let (model, agent) = (model.as_deref(), agent_name.as_deref());
            let mut signature = format!(
                "assistant|{time}|{}|{}",
                model.unwrap_or_default(),
                agent.unwrap_or_default()
            );
            let mut input_lengths = input_lengths.iter();
            for block in blocks {
                signature.push('|');
                match block {
                    TranscriptBlock::Text { text } => {
                        signature.push_str(&format!("text:{}", js::length(text)));
                    }
                    TranscriptBlock::Thinking { text } => {
                        signature.push_str(&format!("thinking:{}", js::length(text)));
                    }
                    TranscriptBlock::ToolUse { id, name, .. } => {
                        let input = input_lengths.next().copied().unwrap_or_default();
                        signature.push_str(&format!("tool:{id}:{name}:{input}"));
                        signature.push_str(&results.get(id).map_or_else(
                            || ":none".to_owned(),
                            |result| {
                                let approval = result.approval.map(|approval| approval.as_str());
                                format!(
                                    ":{}:{}:{}",
                                    js::length(result.content),
                                    flag(result.is_error),
                                    approval.unwrap_or_default()
                                )
                            },
                        ));
                    }
                    TranscriptBlock::Unknown(value) => signature.push_str(&js::stringify(value)),
                }
            }
            signature
        }
        TranscriptEntry::Unknown(value) => js::stringify(value),
    }
}

/// The id of the call an entry answers.
fn answered_call(entry: &TranscriptEntry) -> Option<&str> {
    match entry {
        TranscriptEntry::ToolResult { tool_use_id, .. } if !tool_use_id.is_empty() => {
            Some(tool_use_id)
        }
        _ => None,
    }
}

/// The ids of the tool calls in a turn.
fn calls_of(entry: &TranscriptEntry) -> impl Iterator<Item = &str> {
    let blocks = match entry {
        TranscriptEntry::Assistant { blocks, .. } => blocks.as_slice(),
        _ => &[],
    };
    blocks.iter().filter_map(|block| match block {
        TranscriptBlock::ToolUse { id, .. } => Some(id.as_str()),
        _ => None,
    })
}

/// The rows of these turns. What is unchanged since `previous` stays the same row, and the same list when
/// nothing changed.
///
/// As in the original, a turn that only looks the same keeps its old row, with the old entry in it.
#[must_use]
pub fn reconcile_display_rows(previous: &DisplayRows, entries: &[Entry]) -> DisplayRows {
    let previous_by_uuid: HashMap<&str, &Row> = previous
        .iter()
        .map(|row| (row.uuid.as_str(), row))
        .collect();
    let results_by_use_id: HashMap<&str, &Entry> = entries
        .iter()
        .filter_map(|entry| Some((answered_call(entry)?, entry)))
        .collect();
    let owned: HashSet<&str> = entries.iter().flat_map(|entry| calls_of(entry)).collect();
    let mut seen = HashSet::new();
    let mut rows = Vec::with_capacity(entries.len());
    for entry in entries {
        if answered_call(entry).is_some_and(|id| owned.contains(id)) || !seen.insert(entry.uuid()) {
            continue;
        }
        let known = previous_by_uuid.get(entry.uuid()).copied();
        let results = calls_of(entry)
            .filter_map(|id| Some((id.to_owned(), (*results_by_use_id.get(id)?).clone())));
        let results = RowResults(Rc::new(results.collect()));
        let same_entry = known.filter(|row| row.entry == *entry);
        if let Some(row) = same_entry.filter(|row| row.results.are_same(&results)) {
            rows.push(row.clone());
            continue;
        }
        let input_lengths = same_entry.map_or_else(
            || tool_input_lengths(entry),
            |row| Rc::clone(&row.input_lengths),
        );
        let signature = compute_signature(entry, &results, &input_lengths);
        rows.push(match known.filter(|row| row.signature == signature) {
            Some(row) => row.clone(),
            None => Shared::new(DisplayRow::new(
                entry.clone(),
                results,
                signature,
                input_lengths,
            )),
        });
    }
    if rows == **previous {
        previous.clone()
    } else {
        Shared::new(rows)
    }
}
