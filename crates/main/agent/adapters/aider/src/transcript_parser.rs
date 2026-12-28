//! `transcript-parser.ts`: the conversation in Aider's history file, which is markdown.
//!
//! The original measures how long a parse holds its one thread (`timeSyncWork`). Here a parse runs on a thread for
//! blocking work, so it holds nothing.

use kangentic_agent_launch::conversation::{
    JsonlWindowOptions, prepend_truncation_marker, read_jsonl_window,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, TranscriptBlock, TranscriptEntry, TranscriptSystemSubtype, TranscriptUsage,
};

use super::chat_history_markdown::{
    aider_session_start, is_bare_cost_line, is_split_tokens_report, strip_blockquote,
    summarize_aider_history,
};
use super::history_paths::aider_history_path;
use crate::Machine;
use crate::launch::ParsedTranscript;
use crate::shared::{js_regex, lines_of};

/// What a command that carries a message says, such as `/ask why?`. `None` for any other text.
fn message_of_command(text: &str) -> Option<&str> {
    js_regex!(r"^\/(?:ask|code|architect|context)\s+(\S[\s\S]*)$").group(text, 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Writer {
    User,
    Assistant,
    Tool,
}

/// Lines in a row of one writer.
struct PendingLines<'text> {
    writer: Writer,
    first_line_index: u64,
    lines: Vec<&'text str>,
}

struct Reader<'text> {
    conversation_id: &'text str,
    entries: Vec<TranscriptEntry>,
    pending: Option<PendingLines<'text>>,
    last_flushed_was_command: bool,
}

impl<'text> Reader<'text> {
    fn push_system(&mut self, subtype: TranscriptSystemSubtype, line_index: u64, text: String) {
        self.entries.push(TranscriptEntry::System {
            uuid: self.uuid(line_index),
            ts: Number::ZERO,
            ts_precision: None,
            subtype: subtype.into(),
            text,
            origin: None,
            earlier_history: None,
        });
    }

    /// An entry is named after its line, because the file has no ids.
    fn uuid(&self, line_index: u64) -> String {
        format!("{}:{line_index}", self.conversation_id)
    }

    fn append(&mut self, writer: Writer, line_index: u64, line: &'text str) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.writer != writer)
        {
            self.flush();
        }
        let pending = self.pending.get_or_insert_with(|| PendingLines {
            writer,
            first_line_index: line_index,
            lines: Vec::new(),
        });
        pending.lines.push(line);
    }

    fn flush(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let text = pending.lines.join("\n");
        let text = js::trim(&text);
        if text.is_empty() {
            return;
        }
        let line_index = pending.first_line_index;
        match pending.writer {
            Writer::User => self.flush_message(line_index, text),
            Writer::Assistant => {
                self.entries.push(TranscriptEntry::Assistant {
                    uuid: self.uuid(line_index),
                    ts: Number::ZERO,
                    ts_precision: None,
                    model: None,
                    agent_name: None,
                    usage: None,
                    blocks: vec![TranscriptBlock::Text {
                        text: text.to_owned(),
                    }],
                    origin: None,
                });
                self.last_flushed_was_command = false;
            }
            Writer::Tool => {
                if self.last_flushed_was_command {
                    self.push_system(
                        TranscriptSystemSubtype::CommandOutput,
                        line_index,
                        text.to_owned(),
                    );
                }
            }
        }
    }

    fn flush_message(&mut self, line_index: u64, message: &str) {
        // Aider writes the message of a `/ask` a second time without its command.
        if let Some(TranscriptEntry::User { text, .. }) = self.entries.last()
            && message_of_command(text) == Some(message)
        {
            return;
        }
        let is_command = message.starts_with('/') && message_of_command(message).is_none();
        if is_command {
            self.push_system(
                TranscriptSystemSubtype::Command,
                line_index,
                message.to_owned(),
            );
        } else {
            self.entries.push(TranscriptEntry::User {
                uuid: self.uuid(line_index),
                ts: Number::ZERO,
                ts_precision: None,
                text: message.to_owned(),
                origin: None,
                interrupt: None,
            });
        }
        self.last_flushed_was_command = is_command;
    }
}

/// `parseAiderHistoryMarkdown(text, conversationId, firstLineIndex)`. A text that does not start the file starts
/// in the middle of a turn, so its first lines count.
#[must_use]
pub fn parse_aider_history_markdown(
    text: &str,
    conversation_id: &str,
    first_line_index: u64,
) -> Vec<TranscriptEntry> {
    let mut reader = Reader {
        conversation_id,
        entries: Vec::new(),
        pending: None,
        last_flushed_was_command: false,
    };
    // What Aider announces at its start, up to the first message.
    let mut in_preamble = first_line_index == 0;
    let mut runs_seen = 0_u32;
    let mut previous_was_tokens_report = false;

    for (line_index, line) in (first_line_index..).zip(lines_of(text)) {
        if let Some(started_at) = aider_session_start(line) {
            reader.flush();
            runs_seen += 1;
            if runs_seen > 1 || !reader.entries.is_empty() {
                let text = format!("Aider chat started at {started_at}");
                reader.push_system(TranscriptSystemSubtype::SessionBoundary, line_index, text);
            }
            in_preamble = true;
            reader.last_flushed_was_command = false;
            previous_was_tokens_report = false;
            continue;
        }
        if line.starts_with("####")
            && let Some(message) = js_regex!(r"^####(?: (.*))?$").captures(line)
        {
            in_preamble = false;
            previous_was_tokens_report = false;
            let message = message.get(1).map_or("", |message| message.as_str());
            reader.append(Writer::User, line_index, js::trim_end(message));
            continue;
        }
        if in_preamble {
            continue;
        }
        if let Some(quoted) = strip_blockquote(line) {
            reader.append(Writer::Tool, line_index, js::trim_end(quoted));
            previous_was_tokens_report = is_split_tokens_report(quoted);
            continue;
        }
        if std::mem::take(&mut previous_was_tokens_report) && is_bare_cost_line(line) {
            reader.append(Writer::Tool, line_index, js::trim_end(line));
            continue;
        }
        if line.starts_with("# ") {
            continue;
        }
        let after_tool = matches!(&reader.pending, Some(pending) if pending.writer == Writer::Tool);
        if after_tool && js::trim(line).is_empty() {
            continue;
        }
        reader.append(Writer::Assistant, line_index, line);
    }
    reader.flush();
    reader.entries
}

/// `parseAiderTranscript(agentSessionId, cwd)`: the conversation, or its last `window_bytes`. Reads the disk.
#[must_use]
pub fn parse_aider_transcript(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    window_bytes: u64,
) -> ParsedTranscript {
    let path = aider_history_path(cwd, Some(agent_session_id), machine.platform);
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes: window_bytes,
        count_omitted_lines: true,
    };
    let window = read_jsonl_window(&*machine.disk, &path, options);
    if window.total_bytes == 0 {
        return ParsedTranscript::default();
    }
    let entries =
        parse_aider_history_markdown(&window.text, agent_session_id, window.omitted_line_count);
    ParsedTranscript {
        entries: prepend_truncation_marker(entries, window.omitted_bytes, window.total_bytes, None),
        source_path: Some(path),
    }
}

/// `aiderTranscriptUsage(agentSessionId, cwd)`: the tokens of the whole file, read a window at a time.
/// Reads the disk.
#[must_use]
pub fn aider_transcript_usage(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    window_bytes: u64,
) -> Option<TranscriptUsage> {
    let path = aider_history_path(cwd, Some(agent_session_id), machine.platform);
    let (mut input_tokens, mut output_tokens, mut report_count) = (0.0, 0.0, 0);
    let mut start_byte = 0;
    loop {
        let options = JsonlWindowOptions {
            start_byte: Some(start_byte),
            max_bytes: window_bytes,
            count_omitted_lines: false,
        };
        let window = read_jsonl_window(&*machine.disk, &path, options);
        let summary = summarize_aider_history(&window.text);
        input_tokens += summary.totals.sent;
        output_tokens += summary.totals.received;
        report_count += summary.report_count;
        if window.next_byte_offset <= start_byte || window.next_byte_offset >= window.total_bytes {
            break;
        }
        start_byte = window.next_byte_offset;
    }
    (report_count > 0).then(|| TranscriptUsage {
        input_tokens: Number::new(input_tokens),
        output_tokens: Number::new(output_tokens),
    })
}
