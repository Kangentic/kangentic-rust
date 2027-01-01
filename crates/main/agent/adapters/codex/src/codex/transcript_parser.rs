//! `transcript-parser.ts`: the conversation in a Codex rollout, and where the rollout is.
//!
//! A rollout has one JSON record to a line. The conversation is in the records of type `response_item`. Codex writes
//! the same texts a second time as `event_msg`, which are left out here.

use std::collections::HashSet;
use std::sync::Mutex;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::js_regex::{JsRegex, escape};
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_agent_launch::conversation::{
    JsonlHistory, JsonlLine, JsonlWindowOptions, TranscriptPageRead, TranscriptPageReadRequest,
    jsonl_earlier_history, prepend_truncation_marker, read_jsonl_history_page, read_jsonl_window,
    split_jsonl_lines, stamp_origin,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::json_view::{JsonView, RecordView, read_record};
use kangentic_shared_types::{
    Number, RemoteTranscriptSearch, TranscriptBlock, TranscriptEntry, TranscriptTurnUsage,
};
use serde_json::{Value, json};

use super::config_toml::codex_home_dir;
use super::transcript_usage::{is_empty_turn_usage, turn_usage_of};
use crate::Machine;
use crate::json::parse;
use crate::shared::{js_regex, locked, names_in_order};

/// An entry is named after its line, because a record has no id.
const NAMES_COUNT_LINES: bool = true;

/// `parseCodexTranscript(agentSessionId, filePath)`: the conversation, or its last `window_bytes`. Reads the disk.
#[must_use]
pub fn parse_codex_transcript(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    window_bytes: u64,
) -> Vec<TranscriptEntry> {
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes: window_bytes,
        count_omitted_lines: NAMES_COUNT_LINES,
    };
    let window = read_jsonl_window(&*machine.disk, path, options);
    if window.total_bytes == 0 {
        return Vec::new();
    }
    let first_line = i64::try_from(window.omitted_line_count).unwrap_or(i64::MAX);
    let lines = split_jsonl_lines(&window.text, window.start_byte, Some(first_line));
    let usage = UsageState {
        owns_next_record: window.omitted_bytes == 0,
        ..UsageState::default()
    };
    let entries = parse_lines(machine, agent_session_id, &lines, Some(usage));
    let history = jsonl_earlier_history(agent_session_id, &window, NAMES_COUNT_LINES);
    prepend_truncation_marker(
        entries,
        window.omitted_bytes,
        window.total_bytes,
        Some(&history),
    )
}

/// `readCodexTranscriptPage(agentSessionId, filePath, request)`: one page of what the end left out. Its entries
/// have no usage, because the record of a response can be on another page. Reads the disk.
#[must_use]
pub fn read_codex_transcript_page(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    request: &TranscriptPageReadRequest,
) -> TranscriptPageRead {
    let history = JsonlHistory {
        disk: &*machine.disk,
        path,
        now_ms: &|| machine.clock.now_ms(),
        count_lines: NAMES_COUNT_LINES,
    };
    read_jsonl_history_page(&history, request, &mut |lines| {
        parse_lines(machine, agent_session_id, lines, None)
    })
}

/// Which entry the next `token_usage_record` belongs to. A response's items come before its record, and the record
/// names none of them.
#[derive(Default)]
struct UsageState {
    /// The newest entry of the agent that no record has claimed.
    unclaimed_entry: Option<usize>,
    /// What responses without an entry used. The next one with an entry takes it over.
    carried: Option<TranscriptTurnUsage>,
    /// Not true while a record may end a response whose items were before the read. An earlier read counted it.
    owns_next_record: bool,
    seen_responses: HashSet<String>,
}

/// `parseCodexLines`. `usage` is `None` for a read that puts none on its entries.
fn parse_lines(
    machine: &Machine,
    agent_session_id: &str,
    lines: &[JsonlLine<'_>],
    usage: Option<UsageState>,
) -> Vec<TranscriptEntry> {
    let mut reader = Reader {
        machine,
        agent_session_id,
        model: None,
        usage,
        entries: Vec::new(),
    };
    for line in lines.iter().filter(|line| !line.text.is_empty()) {
        let line_number = line.line.unwrap_or(0);
        let entry = read_record(line.text, |record| reader.read_record(record, line_number));
        let Some(entry) = entry.flatten() else {
            continue;
        };
        if let (Some(usage), TranscriptEntry::Assistant { .. }) = (&mut reader.usage, &entry) {
            usage.unclaimed_entry = Some(reader.entries.len());
            usage.owns_next_record = true;
        }
        let first_new = reader.entries.len();
        reader.entries.push(entry);
        stamp_origin(
            &mut reader.entries[first_new..],
            agent_session_id,
            line.byte,
        );
    }
    reader.entries
}

struct Reader<'read> {
    machine: &'read Machine,
    agent_session_id: &'read str,
    /// What the last `turn_context` named.
    model: Option<String>,
    usage: Option<UsageState>,
    entries: Vec<TranscriptEntry>,
}

impl Reader<'_> {
    /// `parseCodexRecord`. No record makes more than one entry.
    fn read_record(
        &mut self,
        record: &RecordView<'_>,
        line_number: i64,
    ) -> Option<TranscriptEntry> {
        let payload = record.object("payload")?;
        match record.text("type")? {
            "turn_context" => {
                if let Some(model) = payload.filled_text("model") {
                    self.model = Some(model.to_owned());
                }
                None
            }
            "token_usage_record" => {
                self.attribute_usage(payload, line_number);
                None
            }
            "response_item" => {
                let uuid = format!("{}:{line_number}", self.agent_session_id);
                self.entry_of_item(payload, uuid, self.time_of(record))
            }
            _ => None,
        }
    }

    fn time_of(&self, record: &RecordView<'_>) -> Number {
        let time = record
            .text("timestamp")
            .and_then(|text| js::parse_date(text, &self.machine.zone));
        Number::new(time.unwrap_or_else(|| self.machine.clock.now_ms()) as f64)
    }

    fn entry_of_item(
        &self,
        payload: &RecordView<'_>,
        uuid: String,
        ts: Number,
    ) -> Option<TranscriptEntry> {
        let call_id = || payload.text("call_id").unwrap_or_default().to_owned();
        let tool_use = |name: &str, input: Value| {
            vec![TranscriptBlock::ToolUse {
                id: call_id(),
                name: name.to_owned(),
                input,
                asks_user: None,
            }]
        };
        let blocks = match payload.text("type")? {
            "message" => {
                let role = payload
                    .text("role")
                    .filter(|role| matches!(*role, "user" | "assistant"))?;
                let text = join_content_text(payload.get("content"));
                if text.is_empty() {
                    return None;
                }
                if role == "user" {
                    return (!is_context_wrapper(&text)).then_some(TranscriptEntry::User {
                        uuid,
                        ts,
                        ts_precision: None,
                        text,
                        origin: None,
                        interrupt: None,
                    });
                }
                vec![TranscriptBlock::Text { text }]
            }
            "reasoning" => {
                let summary = payload.list("summary").unwrap_or_default();
                let thoughts = summary.iter().filter_map(|item| {
                    let text = item.as_object()?.filled_text("text")?.to_owned();
                    Some(TranscriptBlock::Thinking { text })
                });
                thoughts.collect()
            }
            "function_call" => {
                let input = match payload.get("arguments") {
                    Some(JsonView::Text(arguments)) => parse(arguments)
                        .filter(|input| !input.is_null())
                        .unwrap_or_else(|| (&**arguments).into()),
                    // The original leaves `input` out when there are none. Codex always writes them.
                    arguments => arguments.map_or(Value::Null, JsonView::to_value),
                };
                tool_use(payload.text("name").unwrap_or("function"), input)
            }
            "custom_tool_call" => {
                let name = payload.text("name").unwrap_or("tool");
                let input = stringify_output(payload.get("input"));
                let input = if name == CODEX_PATCH_TOOL {
                    patch_tool_input(input)
                } else {
                    input.into()
                };
                tool_use(name, input)
            }
            kind @ ("local_shell_call" | "web_search_call") => {
                let action = payload
                    .get("action")
                    .filter(|action| **action != JsonView::Null);
                let input = action.map_or_else(|| json!({}), JsonView::to_value);
                tool_use(kind.trim_end_matches("_call"), input)
            }
            "function_call_output" | "custom_tool_call_output" => {
                return Some(TranscriptEntry::ToolResult {
                    uuid,
                    ts,
                    ts_precision: None,
                    tool_use_id: call_id(),
                    content: stringify_output(payload.get("output")),
                    is_error: None,
                    approval: None,
                    plan: None,
                    answers: None,
                    origin: None,
                });
            }
            _ => return None,
        };
        (!blocks.is_empty()).then(|| TranscriptEntry::Assistant {
            uuid,
            ts,
            ts_precision: None,
            model: self.model.clone(),
            agent_name: None,
            usage: None,
            blocks,
            origin: None,
        })
    }

    /// `attributeTurnUsage`: once for each response, and only for the session's own thread.
    fn attribute_usage(&mut self, payload: &RecordView<'_>, line_number: i64) {
        let Some(state) = &mut self.usage else {
            return;
        };
        if payload
            .text("thread_id")
            .is_some_and(|thread_id| thread_id != self.agent_session_id)
        {
            return;
        }
        let response_id = payload
            .filled_text("response_id")
            .map_or_else(|| format!("line-{line_number}"), str::to_owned);
        if !state.seen_responses.insert(response_id) || !state.owns_next_record {
            return;
        }
        // A record without usage still ends its response. Another response's tokens must not land on its entry.
        let mut owed = payload
            .object("usage")
            .map(turn_usage_of)
            .unwrap_or(NO_TURN_USAGE);
        if let Some(carried) = state.carried.take() {
            owed.input_tokens += carried.input_tokens;
            owed.output_tokens += carried.output_tokens;
            owed.cache_creation_input_tokens += carried.cache_creation_input_tokens;
            owed.cache_read_input_tokens += carried.cache_read_input_tokens;
        }
        let entry = state
            .unclaimed_entry
            .take()
            .and_then(|index| self.entries.get_mut(index));
        match entry {
            Some(TranscriptEntry::Assistant { usage, .. }) => {
                if !is_empty_turn_usage(&owed) {
                    *usage = Some(owed);
                }
            }
            _ => state.carried = Some(owed),
        }
    }
}

const NO_TURN_USAGE: TranscriptTurnUsage = TranscriptTurnUsage {
    input_tokens: Number::ZERO,
    output_tokens: Number::ZERO,
    cache_creation_input_tokens: Number::ZERO,
    cache_read_input_tokens: Number::ZERO,
};

/// Whether Codex wrote this message of the user itself.
pub(super) fn is_context_wrapper(text: &str) -> bool {
    text.starts_with("<environment_context>") || text.starts_with("<user_instructions>")
}

/// `joinContentText`: a text alone keeps the spaces around it.
pub(super) fn join_content_text(content: Option<&JsonView<'_>>) -> String {
    match content {
        Some(JsonView::Text(text)) => text.clone().into_owned(),
        Some(JsonView::List(parts)) => js::trim(&texts_of(parts).collect::<String>()).to_owned(),
        _ => String::new(),
    }
}

fn texts_of<'items>(items: &'items [JsonView<'_>]) -> impl Iterator<Item = &'items str> {
    items
        .iter()
        .filter_map(|item| item.as_object()?.text("text"))
}

/// The text of a tool's output: a text, or a list of items that may hold some.
fn stringify_output(value: Option<&JsonView<'_>>) -> String {
    match value {
        None | Some(JsonView::Null) => String::new(),
        Some(JsonView::Text(text)) => text.clone().into_owned(),
        Some(value) => {
            let texts: Vec<&str> = value
                .as_list()
                .into_iter()
                .flat_map(|items| texts_of(items))
                .collect();
            if texts.is_empty() {
                js::stringify_pretty(&value.to_value())
            } else {
                texts.join("\n")
            }
        }
    }
}

/// `CODEX_PATCH_TOOL`: the tool that edits files. Its input is the text of a patch.
pub const CODEX_PATCH_TOOL: &str = "apply_patch";
/// `CODEX_PATCH_PATH_FIELD`: the field of its input that names the file.
pub const CODEX_PATCH_PATH_FIELD: &str = "file_path";

/// `patchFilePaths(patch)`: the files a patch names, in its order.
#[must_use]
pub fn patch_file_paths(patch: &str) -> Vec<&str> {
    let header = js_regex!(
        r"^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+?)\s*$",
        "gm"
    );
    let mut paths = Vec::new();
    for path in header
        .captures_iter(patch)
        .filter_map(|header| Some(header.get(1)?.as_str()))
    {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// The first file comes before the patch, because the memory index cuts an input after 200 characters.
fn patch_tool_input(patch: String) -> Value {
    match patch_file_paths(&patch).first() {
        Some(path) => json!({ CODEX_PATCH_PATH_FIELD: path, "patch": patch }),
        None => patch.into(),
    }
}

/// `locateCodexTranscriptFile(agentSessionId, place)`: the rollout of a session, the newest day first. The place
/// is where the CLI ran, when that was not this computer. Reads the disk.
#[must_use]
pub fn locate_codex_transcript_file(
    machine: &Machine,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> Option<String> {
    let root = sessions_dir(machine, place);
    let pattern = JsRegex::new(&rollout_file_pattern(agent_session_id), "");
    let join = |folder: &str, name: &str| machine.platform.join(&[folder, name]);
    for year in names_descending(machine, &root) {
        let year = join(&root, &year);
        for month in names_descending(machine, &year) {
            let month = join(&year, &month);
            for day in names_descending(machine, &month) {
                let day = join(&month, &day);
                let names =
                    names_in_order(&*machine.disk, machine.platform, &day).unwrap_or_default();
                if let Some(name) = names.iter().find(|name| pattern.is_match(name)) {
                    return Some(join(&day, name));
                }
            }
        }
    }
    None
}

/// `<codexHome>/sessions`
pub(super) fn sessions_dir(machine: &Machine, place: Option<&CliPlace>) -> String {
    machine
        .platform
        .join(&[&codex_home_dir(machine, place), "sessions"])
}

fn names_descending(machine: &Machine, folder: &str) -> Vec<String> {
    let mut names = machine.disk.names_in(folder).unwrap_or_default();
    names.sort_by(|left, right| js::compare_units(right, left));
    names
}

/// Codex writes `rollout-<time>-<session id>.jsonl`.
pub(super) fn rollout_file_pattern(agent_session_id: &str) -> String {
    format!(r"^rollout-.*-{}\.jsonl$", escape(agent_session_id))
}

const FOUND_ROLLOUTS_LIMIT: usize = 256;
const FOUND_ROLLOUTS_BYTE_BUDGET: u64 = 64 * 1024;

/// `findCodexTranscriptFile`, with the places it remembers. The app holds one.
///
/// A list of earlier conversations asks for the same rollouts each time it opens.
#[derive(Debug, Default)]
pub struct FoundCodexRollouts {
    /// By the sessions folder and the id.
    by_session: Mutex<IndexMap<(String, String), String>>,
}

impl FoundCodexRollouts {
    /// The same answer as [`locate_codex_transcript_file`]. A rollout it found before is only looked at again.
    /// Reads the disk.
    #[must_use]
    pub fn find(
        &self,
        machine: &Machine,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        let key = (sessions_dir(machine, place), agent_session_id.to_owned());
        let known = locked(&self.by_session).get(&key).cloned();
        if let Some(known) = known
            && machine.disk.stat(&known).is_ok()
        {
            return Some(known);
        }
        locked(&self.by_session).shift_remove(&key);
        let found = locate_codex_transcript_file(machine, agent_session_id, place)?;
        let options = BoundedLruOptions {
            limit: FOUND_ROLLOUTS_LIMIT,
            byte_budget: FOUND_ROLLOUTS_BYTE_BUDGET,
            size_of: |path: &String| js::length(path) as u64,
            min_retained: 0,
        };
        touch_bounded(&mut locked(&self.by_session), key, found.clone(), &options);
        Some(found)
    }
}

/// Where the copies of rollouts on a host go, as deep as the readers look. No rollout is of this day, so a resume
/// on a later day finds the same copy.
const HOST_COPY_FOLDERS: [&str; 3] = ["0000", "00", "00"];

/// `codexHostRolloutSearch(agentSessionId, place)`: how a rollout on a host is found, and where its copy goes.
#[must_use]
pub fn codex_host_rollout_search(
    machine: &Machine,
    agent_session_id: &str,
    place: &CliPlace,
) -> RemoteTranscriptSearch {
    let directory = sessions_dir(machine, Some(place));
    let [year, month, day] = HOST_COPY_FOLDERS;
    let copy_name = format!("rollout-copy-{agent_session_id}.jsonl");
    RemoteTranscriptSearch {
        depth: Number::new(HOST_COPY_FOLDERS.len() as f64),
        file_name: rollout_file_pattern(agent_session_id),
        local_path: machine
            .platform
            .join(&[&directory, year, month, day, &copy_name]),
        directory,
    }
}
