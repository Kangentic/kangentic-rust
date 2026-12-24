//! What the app shows of one record of the file.

use std::sync::LazyLock;

use indexmap::IndexSet;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{JsonlLine, stamp_origin};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, TranscriptBlock, TranscriptEntry, TranscriptQuestionAnswer, TranscriptSystemSubtype,
    TranscriptToolApproval, TranscriptTurnUsage,
};
use serde_json::Value;

use crate::Machine;
use crate::claude::pasted_content::unwrap_pasted_content;
use crate::claude::question_tool::CLAUDE_QUESTION_TOOL;
use crate::claude::thinking_signature::{UnrecognizedThinkingReport, is_narration_signature};
use crate::json::{self, Record};

/// Reads the lines of one conversation.
pub(super) struct EntryReader<'reader> {
    pub machine: &'reader Machine,
    pub thinking_report: &'reader UnrecognizedThinkingReport,
    pub conversation_id: &'reader str,
    /// The messages whose usage an entry already carries.
    pub usage_attributed_message_ids: &'reader mut IndexSet<String>,
}

impl EntryReader<'_> {
    pub(super) fn read(&mut self, lines: &[JsonlLine<'_>], entries: &mut Vec<TranscriptEntry>) {
        for line in lines {
            let first_new = entries.len();
            if let Some(record) = json::parse_record(line.text) {
                self.read_record(&record, entries);
            }
            stamp_origin(&mut entries[first_new..], self.conversation_id, line.byte);
        }
    }

    fn read_record(&mut self, record: &Record, entries: &mut Vec<TranscriptEntry>) {
        let uuid = json::text(record, "uuid").unwrap_or("");
        match json::text(record, "type") {
            Some("system") if json::text(record, "subtype") == Some("compact_boundary") => {
                let text = describe_compact_boundary(record);
                entries.push(self.system(record, uuid, TranscriptSystemSubtype::Compaction, text));
            }
            Some("user") => self.read_user(record, uuid, entries),
            Some("assistant") => entries.extend(self.read_assistant(record, uuid)),
            _ => {}
        }
    }

    /// The time of the record, or now when it has none.
    fn time_of(&self, record: &Record) -> Number {
        json::text(record, "timestamp")
            .and_then(|time| js::parse_date(time, &self.machine.zone))
            .unwrap_or_else(|| self.machine.clock.now_ms())
            .into()
    }

    fn system(
        &self,
        record: &Record,
        uuid: &str,
        subtype: TranscriptSystemSubtype,
        text: String,
    ) -> TranscriptEntry {
        TranscriptEntry::System {
            uuid: uuid.to_owned(),
            ts: self.time_of(record),
            ts_precision: None,
            subtype: subtype.into(),
            text,
            origin: None,
            earlier_history: None,
        }
    }

    fn user(&self, record: &Record, uuid: &str, text: String, is_interrupt: bool) -> TranscriptEntry {
        TranscriptEntry::User {
            uuid: uuid.to_owned(),
            ts: self.time_of(record),
            ts_precision: None,
            text,
            origin: None,
            interrupt: is_interrupt.then_some(true),
        }
    }

    fn read_user(&self, record: &Record, uuid: &str, entries: &mut Vec<TranscriptEntry>) {
        if json::is_true(record, "isMeta") {
            return;
        }
        let Some(message) = json::object(record, "message") else {
            return;
        };
        let user_text = match message.get("content") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(blocks)) => {
                entries.extend(self.read_tool_results(record, uuid, blocks));
                let texts = blocks
                    .iter()
                    .filter_map(Value::as_object)
                    .filter_map(text_of_block);
                texts.collect::<Vec<_>>().join("\n")
            }
            _ => String::new(),
        };
        if user_text.is_empty() {
            return;
        }
        if json::is_true(record, "isCompactSummary") {
            entries.push(self.system(record, uuid, TranscriptSystemSubtype::Compaction, user_text));
            return;
        }
        match command_of(&user_text) {
            Some(Command::Typed(label)) => entries.push(self.user(record, uuid, label, false)),
            Some(Command::Printed(output)) => {
                entries.push(self.system(record, uuid, TranscriptSystemSubtype::CommandOutput, output));
            }
            Some(Command::PrintedNothing) => {}
            None => {
                let unwrapped = unwrap_pasted_content(&strip_system_reminders(&user_text));
                let text = js::trim(&unwrapped);
                if !text.is_empty() {
                    let is_interrupt = is_interrupt_record(record, text);
                    entries.push(self.user(record, uuid, text.to_owned(), is_interrupt));
                }
            }
        }
    }

    fn read_tool_results(&self, record: &Record, uuid: &str, blocks: &[Value]) -> Vec<TranscriptEntry> {
        let results: Vec<&Record> = blocks
            .iter()
            .filter_map(Value::as_object)
            .filter(|block| json::text(block, "type") == Some("tool_result"))
            .collect();
        // The record says once who approved and what came back, so it is said only about a result that is alone.
        let is_alone = results.len() == 1;
        let approval = is_alone.then(|| tool_approval_of(record)).flatten();
        let returned = json::object(record, "toolUseResult").filter(|_| is_alone);
        let plan = returned.and_then(approved_plan_of);
        let answers = returned.and_then(question_answers_of);
        let entry = |result: &Record| TranscriptEntry::ToolResult {
            uuid: uuid.to_owned(),
            ts: self.time_of(record),
            ts_precision: None,
            tool_use_id: json::text(result, "tool_use_id").unwrap_or("").to_owned(),
            content: stringify_tool_result_content(result.get("content")),
            is_error: Some(json::is_true(result, "is_error")),
            approval: approval.map(Into::into),
            plan: plan.clone(),
            answers: answers.clone(),
            origin: None,
        };
        results.into_iter().map(entry).collect()
    }

    fn read_assistant(&mut self, record: &Record, uuid: &str) -> Option<TranscriptEntry> {
        let message = json::object(record, "message")?;
        let blocks: Vec<TranscriptBlock> = json::list(message, "content")?
            .iter()
            .filter_map(|block| self.read_block(block.as_object()?))
            .collect();
        if blocks.is_empty() {
            return None;
        }
        // Claude writes one line for each block, and the usage of the whole message on every one.
        let message_id = json::filled_text(message, "id");
        let is_attributed = message_id.is_some_and(|id| self.usage_attributed_message_ids.contains(id));
        let usage = (!is_attributed).then(|| turn_usage_of(message)).flatten();
        if let (Some(_), Some(message_id)) = (&usage, message_id) {
            self.usage_attributed_message_ids.insert(message_id.to_owned());
        }
        Some(TranscriptEntry::Assistant {
            uuid: uuid.to_owned(),
            ts: self.time_of(record),
            ts_precision: None,
            model: json::text(message, "model").map(str::to_owned),
            agent_name: None,
            usage,
            blocks,
            origin: None,
        })
    }

    fn read_block(&self, block: &Record) -> Option<TranscriptBlock> {
        match json::text(block, "type")? {
            "text" => Some(TranscriptBlock::Text {
                text: json::text(block, "text")?.to_owned(),
            }),
            "thinking" => {
                let text = json::filled_text(block, "thinking")?.to_owned();
                if js::trim(&text).is_empty() {
                    return Some(TranscriptBlock::Thinking { text });
                }
                let signature = block.get("signature");
                if is_narration_signature(signature) {
                    return Some(TranscriptBlock::Text { text });
                }
                self.thinking_report.report(signature);
                Some(TranscriptBlock::Thinking { text })
            }
            "tool_use" => {
                let name = json::text(block, "name");
                Some(TranscriptBlock::ToolUse {
                    id: json::text(block, "id").unwrap_or("").to_owned(),
                    name: name.unwrap_or("tool").to_owned(),
                    // Claude writes an input on every call. One without it would have no such key in the original.
                    input: block
                        .get("input")
                        .map_or(Value::Null, json::as_javascript_holds_it),
                    asks_user: (name == Some(CLAUDE_QUESTION_TOOL)).then_some(true),
                })
            }
            _ => None,
        }
    }
}

fn text_of_block(block: &Record) -> Option<&str> {
    (json::text(block, "type") == Some("text")).then(|| json::text(block, "text"))?
}

/// The line Claude writes when the owner stops it.
const INTERRUPT_LINE_PREFIX: &str = "[Request interrupted by user";

fn is_interrupt_record(record: &Record, text: &str) -> bool {
    json::text(record, "interruptedMessageId").is_some()
        || (text.starts_with(INTERRUPT_LINE_PREFIX) && text.ends_with(']') && !text.contains('\n'))
}

fn tool_approval_of(record: &Record) -> Option<TranscriptToolApproval> {
    let decision = json::object(record, "permissionDecision")?;
    if json::text(decision, "decision") != Some("accept") {
        return None;
    }
    match json::text(decision, "source")? {
        "hook" => Some(TranscriptToolApproval::Automatic),
        source => source.starts_with("user").then_some(TranscriptToolApproval::User),
    }
}

fn approved_plan_of(returned: &Record) -> Option<String> {
    let plan = json::text(returned, "plan")?;
    (!js::trim(plan).is_empty()).then(|| plan.to_owned())
}

/// What the owner picked in a question box, with each question as it was shown.
fn question_answers_of(returned: &Record) -> Option<Vec<TranscriptQuestionAnswer>> {
    let questions = json::list(returned, "questions")?;
    let given = json::object(returned, "answers")?;
    let annotations = json::object(returned, "annotations");
    let answer_to = |asked: &Value| {
        let asked = asked.as_object()?;
        let question = json::text(asked, "question")?;
        let answer = json::text(given, question)?;
        let mut shown = vec![json::text(asked, "header"), Some(question)];
        for option in json::list(asked, "options").into_iter().flatten() {
            if let Some(option) = option.as_object() {
                shown.extend([json::text(option, "label"), json::text(option, "description")]);
            }
        }
        let note = annotations
            .and_then(|annotations| json::object(annotations, question))
            .and_then(|annotation| json::text(annotation, "notes"))
            .map_or("", js::trim);
        Some(TranscriptQuestionAnswer {
            question: shown.into_iter().flatten().collect::<Vec<_>>().join("\n"),
            answer: if note.is_empty() {
                answer.to_owned()
            } else {
                format!("{answer}\n{note}")
            },
        })
    };
    let answers: Vec<_> = questions.iter().filter_map(answer_to).collect();
    (!answers.is_empty()).then_some(answers)
}

fn turn_usage_of(message: &Record) -> Option<TranscriptTurnUsage> {
    let usage = json::object(message, "usage")?;
    Some(TranscriptTurnUsage {
        input_tokens: json::number_or_zero(usage, "input_tokens"),
        output_tokens: json::number_or_zero(usage, "output_tokens"),
        cache_creation_input_tokens: json::number_or_zero(usage, "cache_creation_input_tokens"),
        cache_read_input_tokens: json::number_or_zero(usage, "cache_read_input_tokens"),
    })
}

/// A user record that stands for a slash command.
enum Command {
    Typed(String),
    Printed(String),
    PrintedNothing,
}

fn command_of(text: &str) -> Option<Command> {
    static NAME: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<command-name>([\s\S]*?)<\/command-name>", ""));
    static ARGUMENTS: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<command-args>([\s\S]*?)<\/command-args>", ""));
    // The original matches the closing tag with `\1`.
    static BLOCKS: LazyLock<JsRegex> = LazyLock::new(|| {
        let source = concat!(
            r"<command-name>[\s\S]*?<\/command-name>",
            r"|<command-message>[\s\S]*?<\/command-message>",
            r"|<command-args>[\s\S]*?<\/command-args>",
        );
        JsRegex::new(source, "")
    });
    let trimmed = js::trim(text);
    if let Some(name) = NAME.group(trimmed, 1)
        && js::trim(&BLOCKS.replace_all(trimmed, "")).is_empty()
    {
        let name = js::trim(name);
        let arguments = ARGUMENTS.group(trimmed, 1).map_or("", js::trim);
        return Some(Command::Typed(if arguments.is_empty() {
            name.to_owned()
        } else {
            format!("{name} {arguments}")
        }));
    }
    let output = js::trim(
        trimmed
            .strip_prefix("<local-command-stdout>")?
            .strip_suffix("</local-command-stdout>")?,
    );
    Some(if output.is_empty() {
        Command::PrintedNothing
    } else {
        Command::Printed(output.to_owned())
    })
}

fn strip_system_reminders(text: &str) -> String {
    static REMINDER: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<system-reminder>[\s\S]*?<\/system-reminder>", ""));
    js::trim(&REMINDER.replace_all(text, "")).to_owned()
}

fn describe_compact_boundary(record: &Record) -> String {
    let content = json::filled_text(record, "content").unwrap_or("Conversation compacted");
    let Some(details) = json::object(record, "compactMetadata") else {
        return content.to_owned();
    };
    let trigger = json::filled_text(details, "trigger").map(str::to_owned);
    let tokens = details.get("preTokens").and_then(Value::as_f64);
    let tokens = tokens.map(|tokens| format!("{} tokens before compaction", Number::new(tokens)));
    let annotations: Vec<String> = trigger.into_iter().chain(tokens).collect();
    if annotations.is_empty() {
        content.to_owned()
    } else {
        format!("{content} ({})", annotations.join(", "))
    }
}

fn stringify_tool_result_content(content: Option<&Value>) -> String {
    let part = |block: &Value| {
        if let Value::String(text) = block {
            return Some(text.clone());
        }
        let block = block.as_object()?;
        match json::text(block, "type")? {
            "text" => json::text(block, "text").map(str::to_owned),
            "image" => Some("[image]".to_owned()),
            "tool_reference" => Some(format!("[tool_reference: {}]", json::text(block, "tool_name")?)),
            _ => None,
        }
    };
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks.iter().filter_map(part).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}
