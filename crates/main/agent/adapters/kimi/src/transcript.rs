//! `wire.jsonl` as the conversation the app shows.

use kangentic_agent_common::clock::Clock;
use kangentic_agent_launch::conversation::{
    JsonlHistory, JsonlLine, JsonlWindowOptions, TranscriptPageRead, TranscriptPageReadRequest,
    jsonl_earlier_history, prepend_truncation_marker, read_jsonl_history_page, read_jsonl_window,
    split_jsonl_lines,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, TranscriptBlock, TranscriptEntry, TranscriptEntryOrigin, TranscriptSystemSubtype,
};
use serde_json::{Map, Value};

use super::wire::{content_parts_text, parse_record_time};
use crate::json::{as_javascript_holds_it, filled_text, is_true, object, parse_record, text};
use crate::{Machine, ParsedTranscriptWindow};

/// An entry is named by the number of its line, so lines are counted.
const UUIDS_NUMBER_LINES: bool = true;

/// `parseKimiTranscript(agentSessionId, filePath)`: the end of the conversation, `parse_window_bytes` of it.
#[must_use]
pub fn parse_kimi_transcript(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    parse_window_bytes: u64,
) -> Vec<TranscriptEntry> {
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes: parse_window_bytes,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(&*machine.disk, path, options);
    if window.total_bytes == 0 {
        return Vec::new();
    }
    let first_line = i64::try_from(window.omitted_line_count).ok();
    let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
    let entries = parse_kimi_lines(&*machine.clock, agent_session_id, &lines);
    let history = jsonl_earlier_history(agent_session_id, &window, UUIDS_NUMBER_LINES);
    prepend_truncation_marker(
        entries,
        window.omitted_bytes,
        window.total_bytes,
        Some(&history),
    )
}

/// `parseKimiTranscriptWindow(agentSessionId, filePath, startByte, maxBytes)`
#[must_use]
pub fn parse_kimi_transcript_window(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    start_byte: u64,
    max_bytes: u64,
) -> ParsedTranscriptWindow {
    let options = JsonlWindowOptions {
        start_byte: Some(start_byte),
        max_bytes,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(&*machine.disk, path, options);
    let first_line = i64::try_from(window.omitted_line_count).ok();
    let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
    ParsedTranscriptWindow {
        entries: parse_kimi_lines(&*machine.clock, agent_session_id, &lines),
        source_path: Some(path.to_owned()),
        next_byte_offset: window.next_byte_offset,
        total_bytes: window.total_bytes,
        first_byte_offset: window.start_byte,
        end_byte: window.end_byte,
    }
}

/// `readKimiTranscriptPage(agentSessionId, filePath, request)`
#[must_use]
pub fn read_kimi_transcript_page(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    request: &TranscriptPageReadRequest,
) -> TranscriptPageRead {
    let history = JsonlHistory {
        disk: &*machine.disk,
        path,
        now_ms: &|| machine.clock.now_ms(),
        count_lines: UUIDS_NUMBER_LINES,
    };
    let mut parse_lines =
        |lines: &[JsonlLine<'_>]| parse_kimi_lines(&*machine.clock, agent_session_id, lines);
    read_jsonl_history_page(&history, request, &mut parse_lines)
}

fn parse_kimi_lines(
    clock: &dyn Clock,
    conversation_id: &str,
    lines: &[JsonlLine<'_>],
) -> Vec<TranscriptEntry> {
    tracing::trace_span!("transcript:parse-kimi").in_scope(|| {
        let mut entries = Entries {
            conversation_id,
            entries: Vec::new(),
            reply: None,
        };
        for line in lines {
            entries.add_line(clock, line);
        }
        entries.finish_reply();
        entries.entries
    })
}

/// Where a line stands: its entry's name, time and place in the file.
struct Stand {
    uuid: String,
    ts: Number,
    origin: TranscriptEntryOrigin,
}

struct Entries<'id> {
    conversation_id: &'id str,
    entries: Vec<TranscriptEntry>,
    /// The parts of the reply so far, which stands where its first part does.
    reply: Option<(Stand, String)>,
}

impl Entries<'_> {
    fn finish_reply(&mut self) {
        let Some((stand, reply)) = self.reply.take() else {
            return;
        };
        let text = js::trim(&reply);
        if !text.is_empty() {
            let text = text.to_owned();
            self.add_assistant(stand, TranscriptBlock::Text { text });
        }
    }

    fn add_assistant(&mut self, stand: Stand, block: TranscriptBlock) {
        self.entries.push(TranscriptEntry::Assistant {
            uuid: stand.uuid,
            ts: stand.ts,
            ts_precision: None,
            model: None,
            agent_name: None,
            usage: None,
            blocks: vec![block],
            origin: Some(stand.origin),
        });
    }

    fn add_compaction(&mut self, stand: Stand, text: String) {
        self.entries.push(TranscriptEntry::System {
            uuid: stand.uuid,
            ts: stand.ts,
            ts_precision: None,
            subtype: TranscriptSystemSubtype::Compaction.into(),
            text,
            origin: Some(stand.origin),
            earlier_history: None,
        });
    }

    fn add_line(&mut self, clock: &dyn Clock, line: &JsonlLine<'_>) {
        let Some(record) = parse_record(line.text) else {
            return;
        };
        let Some(kind) = text(&record, "type") else {
            return;
        };
        let stand = Stand {
            uuid: format!("{}:{}", self.conversation_id, line.line.unwrap_or(0)),
            ts: parse_record_time(record.get("time"), clock),
            origin: TranscriptEntryOrigin {
                conversation_id: self.conversation_id.to_owned(),
                position: Number::new(line.byte as f64),
            },
        };
        match kind {
            "turn.prompt" | "turn.steer" => {
                self.finish_reply();
                let Some(prompt) = record.get("input").and_then(content_parts_text) else {
                    return;
                };
                let prompt = js::trim(&prompt).to_owned();
                if text(&record, "origin") == Some("compaction_summary") {
                    self.add_compaction(stand, prompt);
                } else {
                    self.entries.push(TranscriptEntry::User {
                        uuid: stand.uuid,
                        ts: stand.ts,
                        ts_precision: None,
                        text: prompt,
                        origin: Some(stand.origin),
                        interrupt: None,
                    });
                }
            }
            "context.apply_compaction" => {
                self.finish_reply();
                let summary = text(&record, "summary").or_else(|| text(&record, "contextSummary"));
                let summary = summary.map(js::trim).filter(|summary| !summary.is_empty());
                self.add_compaction(
                    stand,
                    summary.unwrap_or("Conversation compacted").to_owned(),
                );
            }
            "turn.ended" => self.finish_reply(),
            "context.append_loop_event" => {
                if let Some(event) = object(&record, "event") {
                    self.add_loop_event(stand, event);
                }
            }
            _ => {}
        }
    }

    fn add_loop_event(&mut self, stand: Stand, event: &Map<String, Value>) {
        match text(event, "type") {
            Some("content.part") => {
                let part = object(event, "part").filter(|part| text(part, "type") == Some("text"));
                if let Some(part) = part.and_then(|part| filled_text(part, "text")) {
                    let (_, reply) = self.reply.get_or_insert_with(|| (stand, String::new()));
                    reply.push_str(part);
                }
            }
            Some("step.end") => self.finish_reply(),
            Some("tool.call") => {
                self.finish_reply();
                let input = event.get("args").filter(|arguments| !arguments.is_null());
                let call = TranscriptBlock::ToolUse {
                    id: text(event, "toolCallId").unwrap_or_default().to_owned(),
                    name: filled_text(event, "name").unwrap_or("tool").to_owned(),
                    input: input.map_or_else(|| Value::Object(Map::new()), as_javascript_holds_it),
                    asks_user: None,
                };
                self.add_assistant(stand, call);
            }
            Some("tool.result") => {
                self.finish_reply();
                let result = object(event, "result");
                let output = result.and_then(|result| content_parts_text(result.get("output")?));
                self.entries.push(TranscriptEntry::ToolResult {
                    uuid: stand.uuid,
                    ts: stand.ts,
                    ts_precision: None,
                    tool_use_id: text(event, "toolCallId").unwrap_or_default().to_owned(),
                    content: output.unwrap_or_default(),
                    is_error: Some(result.is_some_and(|result| is_true(result, "isError"))),
                    approval: None,
                    plan: None,
                    answers: None,
                    origin: Some(stand.origin),
                });
            }
            _ => {}
        }
    }
}
