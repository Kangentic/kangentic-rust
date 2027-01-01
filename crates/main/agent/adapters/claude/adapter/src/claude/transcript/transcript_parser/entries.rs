//! What the app shows of one record of the file.

use std::sync::LazyLock;

use indexmap::IndexSet;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{JsonlLine, stamp_origin};
use kangentic_shared_domain::js;
use kangentic_shared_domain::json_view::{JsonView, RecordView, read_record};
use kangentic_shared_types::{
    Number, TranscriptBlock, TranscriptEntry, TranscriptQuestionAnswer, TranscriptSystemSubtype,
    TranscriptToolApproval, TranscriptTurnUsage,
};

use crate::Machine;
use crate::claude::plan::question_tool::CLAUDE_QUESTION_TOOL;
use crate::claude::transcript::pasted_content::unwrap_pasted_content;
use crate::claude::transcript::thinking_signature::{UnrecognizedThinkingReport, is_narration};
use crate::json;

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
            read_record(line.text, |record| self.read_record(record, entries));
            stamp_origin(&mut entries[first_new..], self.conversation_id, line.byte);
        }
    }

    fn read_record(&mut self, record: &RecordView<'_>, entries: &mut Vec<TranscriptEntry>) {
        let uuid = record.text("uuid").unwrap_or("");
        // Once for the line, so all its entries have one time.
        let ts = self.time_of(record);
        match record.text("type") {
            Some("system") if record.text("subtype") == Some("compact_boundary") => {
                let text = describe_compact_boundary(record);
                entries.push(system(uuid, ts, TranscriptSystemSubtype::Compaction, text));
            }
            Some("user") => read_user(record, uuid, ts, entries),
            Some("assistant") => entries.extend(self.read_assistant(record, uuid, ts)),
            _ => {}
        }
    }

    /// The time of the record, or now when it has none.
    fn time_of(&self, record: &RecordView<'_>) -> Number {
        record
            .text("timestamp")
            .and_then(|time| js::parse_date(time, &self.machine.zone))
            .unwrap_or_else(|| self.machine.clock.now_ms())
            .into()
    }

    fn read_assistant(
        &mut self,
        record: &RecordView<'_>,
        uuid: &str,
        ts: Number,
    ) -> Option<TranscriptEntry> {
        let message = record.object("message")?;
        let blocks: Vec<TranscriptBlock> = message
            .list("content")?
            .iter()
            .filter_map(|block| self.read_block(block.as_object()?))
            .collect();
        if blocks.is_empty() {
            return None;
        }
        // Claude writes one line for each block, and the usage of the whole message on every one.
        let message_id = message.filled_text("id");
        let is_attributed =
            message_id.is_some_and(|id| self.usage_attributed_message_ids.contains(id));
        let usage = (!is_attributed).then(|| turn_usage_of(message)).flatten();
        if let (Some(_), Some(message_id)) = (&usage, message_id) {
            self.usage_attributed_message_ids
                .insert(message_id.to_owned());
        }
        Some(TranscriptEntry::Assistant {
            uuid: uuid.to_owned(),
            ts,
            ts_precision: None,
            model: message.text("model").map(str::to_owned),
            agent_name: None,
            usage,
            blocks,
            origin: None,
        })
    }

    fn read_block(&self, block: &RecordView<'_>) -> Option<TranscriptBlock> {
        match block.text("type")? {
            "text" => Some(TranscriptBlock::Text {
                text: block.text("text")?.to_owned(),
            }),
            "thinking" => {
                let text = block.filled_text("thinking")?.to_owned();
                if js::trim(&text).is_empty() {
                    return Some(TranscriptBlock::Thinking { text });
                }
                let signature = block.text("signature");
                if is_narration(signature) {
                    return Some(TranscriptBlock::Text { text });
                }
                self.thinking_report.report(signature);
                Some(TranscriptBlock::Thinking { text })
            }
            "tool_use" => {
                let name = block.text("name");
                Some(TranscriptBlock::ToolUse {
                    id: block.text("id").unwrap_or("").to_owned(),
                    name: name.unwrap_or("tool").to_owned(),
                    // Claude writes an input on every call. One without it would have no such key in the original.
                    input: block
                        .get("input")
                        .map_or(serde_json::Value::Null, json::as_javascript_holds_it),
                    asks_user: (name == Some(CLAUDE_QUESTION_TOOL)).then_some(true),
                })
            }
            _ => None,
        }
    }
}

fn system(
    uuid: &str,
    ts: Number,
    subtype: TranscriptSystemSubtype,
    text: String,
) -> TranscriptEntry {
    TranscriptEntry::System {
        uuid: uuid.to_owned(),
        ts,
        ts_precision: None,
        subtype: subtype.into(),
        text,
        origin: None,
        earlier_history: None,
    }
}

fn user(uuid: &str, ts: Number, text: String, is_interrupt: bool) -> TranscriptEntry {
    TranscriptEntry::User {
        uuid: uuid.to_owned(),
        ts,
        ts_precision: None,
        text,
        origin: None,
        interrupt: is_interrupt.then_some(true),
    }
}

fn read_user(record: &RecordView<'_>, uuid: &str, ts: Number, entries: &mut Vec<TranscriptEntry>) {
    if record.is_true("isMeta") {
        return;
    }
    let Some(message) = record.object("message") else {
        return;
    };
    let user_text = match message.get("content") {
        Some(JsonView::Text(text)) => text.clone().into_owned(),
        Some(JsonView::List(blocks)) => {
            entries.extend(read_tool_results(record, uuid, ts, blocks));
            let texts = blocks
                .iter()
                .filter_map(JsonView::as_object)
                .filter_map(text_of_block);
            texts.collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    };
    if user_text.is_empty() {
        return;
    }
    if record.is_true("isCompactSummary") {
        entries.push(system(
            uuid,
            ts,
            TranscriptSystemSubtype::Compaction,
            user_text,
        ));
        return;
    }
    match command_of(&user_text) {
        Some(Command::Typed(label)) => entries.push(user(uuid, ts, label, false)),
        Some(Command::Printed(output)) => {
            entries.push(system(
                uuid,
                ts,
                TranscriptSystemSubtype::CommandOutput,
                output,
            ));
        }
        Some(Command::PrintedNothing) => {}
        None => {
            let unwrapped = unwrap_pasted_content(&strip_system_reminders(&user_text));
            let text = js::trim(&unwrapped);
            if !text.is_empty() {
                let is_interrupt = is_interrupt_record(record, text);
                entries.push(user(uuid, ts, text.to_owned(), is_interrupt));
            }
        }
    }
}

fn read_tool_results(
    record: &RecordView<'_>,
    uuid: &str,
    ts: Number,
    blocks: &[JsonView<'_>],
) -> Vec<TranscriptEntry> {
    let results: Vec<&RecordView<'_>> = blocks
        .iter()
        .filter_map(JsonView::as_object)
        .filter(|block| block.text("type") == Some("tool_result"))
        .collect();
    // The record says once who approved and what came back, so it is said only about a result that is alone.
    let is_alone = results.len() == 1;
    let approval = is_alone.then(|| tool_approval_of(record)).flatten();
    let returned = record.object("toolUseResult").filter(|_| is_alone);
    let plan = returned.and_then(approved_plan_of);
    let answers = returned.and_then(question_answers_of);
    let entry = |result: &RecordView<'_>| TranscriptEntry::ToolResult {
        uuid: uuid.to_owned(),
        ts,
        ts_precision: None,
        tool_use_id: result.text("tool_use_id").unwrap_or("").to_owned(),
        content: stringify_tool_result_content(result.get("content")),
        is_error: Some(result.is_true("is_error")),
        approval: approval.map(Into::into),
        plan: plan.clone(),
        answers: answers.clone(),
        origin: None,
    };
    results.into_iter().map(entry).collect()
}

fn text_of_block<'block>(block: &'block RecordView<'_>) -> Option<&'block str> {
    (block.text("type") == Some("text")).then(|| block.text("text"))?
}

/// The line Claude writes when the owner stops it.
const INTERRUPT_LINE_PREFIX: &str = "[Request interrupted by user";

fn is_interrupt_record(record: &RecordView<'_>, text: &str) -> bool {
    record.text("interruptedMessageId").is_some()
        || (text.starts_with(INTERRUPT_LINE_PREFIX) && text.ends_with(']') && !text.contains('\n'))
}

fn tool_approval_of(record: &RecordView<'_>) -> Option<TranscriptToolApproval> {
    let decision = record.object("permissionDecision")?;
    if decision.text("decision") != Some("accept") {
        return None;
    }
    match decision.text("source")? {
        "hook" => Some(TranscriptToolApproval::Automatic),
        source => source
            .starts_with("user")
            .then_some(TranscriptToolApproval::User),
    }
}

fn approved_plan_of(returned: &RecordView<'_>) -> Option<String> {
    let plan = returned.text("plan")?;
    (!js::trim(plan).is_empty()).then(|| plan.to_owned())
}

/// What the owner picked in a question box, with each question as it was shown.
fn question_answers_of(returned: &RecordView<'_>) -> Option<Vec<TranscriptQuestionAnswer>> {
    let questions = returned.list("questions")?;
    let given = returned.object("answers")?;
    let annotations = returned.object("annotations");
    let answer_to = |asked: &JsonView<'_>| {
        let asked = asked.as_object()?;
        let question = asked.text("question")?;
        let answer = given.text(question)?;
        let mut shown = vec![asked.text("header"), Some(question)];
        for option in asked.list("options").into_iter().flatten() {
            if let Some(option) = option.as_object() {
                shown.extend([option.text("label"), option.text("description")]);
            }
        }
        let note = annotations
            .and_then(|annotations| annotations.object(question))
            .and_then(|annotation| annotation.text("notes"))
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

fn turn_usage_of(message: &RecordView<'_>) -> Option<TranscriptTurnUsage> {
    let usage = message.object("usage")?;
    let tokens = |key| Number::new(usage.number(key).unwrap_or(0.0));
    Some(TranscriptTurnUsage {
        input_tokens: tokens("input_tokens"),
        output_tokens: tokens("output_tokens"),
        cache_creation_input_tokens: tokens("cache_creation_input_tokens"),
        cache_read_input_tokens: tokens("cache_read_input_tokens"),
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
    // The pattern would look at every character for this.
    if trimmed.contains("<command-name>")
        && let Some(name) = NAME.group(trimmed, 1)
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
    if !text.contains("<system-reminder>") {
        return js::trim(text).to_owned();
    }
    js::trim(&REMINDER.replace_all(text, "")).to_owned()
}

fn describe_compact_boundary(record: &RecordView<'_>) -> String {
    let content = record
        .filled_text("content")
        .unwrap_or("Conversation compacted");
    let Some(details) = record.object("compactMetadata") else {
        return content.to_owned();
    };
    let trigger = details.filled_text("trigger").map(str::to_owned);
    let tokens = details.get("preTokens").and_then(JsonView::as_f64);
    let tokens = tokens.map(|tokens| format!("{} tokens before compaction", Number::new(tokens)));
    let annotations: Vec<String> = trigger.into_iter().chain(tokens).collect();
    if annotations.is_empty() {
        content.to_owned()
    } else {
        format!("{content} ({})", annotations.join(", "))
    }
}

fn stringify_tool_result_content(content: Option<&JsonView<'_>>) -> String {
    let part = |block: &JsonView<'_>| {
        if let JsonView::Text(text) = block {
            return Some(text.clone().into_owned());
        }
        let block = block.as_object()?;
        match block.text("type")? {
            "text" => block.text("text").map(str::to_owned),
            "image" => Some("[image]".to_owned()),
            "tool_reference" => Some(format!("[tool_reference: {}]", block.text("tool_name")?)),
            _ => None,
        }
    };
    match content {
        Some(JsonView::Text(text)) => text.clone().into_owned(),
        Some(JsonView::List(blocks)) => blocks
            .iter()
            .filter_map(part)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}
