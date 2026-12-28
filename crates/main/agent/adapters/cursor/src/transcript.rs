//! Cursor's file of a conversation, as the app shows it. Grok's agent host writes the same shape, so its adapter uses
//! the functions for a message.
//!
//! No line has a time of its own. The text of a message of the user's starts with a clock, to the minute, and what
//! follows it has that time too.

use std::cell::OnceCell;
use std::sync::LazyLock;

use jiff::civil::{Date, date};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{
    JsonlHistory, JsonlLine, JsonlWindowOptions, TranscriptPageRead, TranscriptPageReadRequest,
    jsonl_earlier_history, prepend_truncation_marker, read_jsonl_history_page, read_jsonl_window,
    split_jsonl_lines, stamp_origin,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, TranscriptBlock, TranscriptEntry, TranscriptTimestampPrecision,
};
use serde_json::{Value, json};

use crate::json::{as_javascript_holds_it, filled_text, object, parse_record, text};
use crate::{Machine, ParsedTranscript};

/// An entry is named by the number of its line, so lines are counted.
const UUIDS_NUMBER_LINES: bool = true;
/// How far back the clock before a page is looked for.
const CLOCK_LOOKBACK_BYTES: u64 = 256 * 1024;

/// `parseCursorTranscript(agentSessionId, filePath)`: the end of the conversation, `parse_window_bytes` of it. There
/// is no source path for an empty file or none.
#[must_use]
pub fn parse_cursor_transcript(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    parse_window_bytes: u64,
) -> ParsedTranscript {
    let disk = &*machine.disk;
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes: parse_window_bytes,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(disk, path, options);
    if window.total_bytes == 0 {
        return ParsedTranscript::default();
    }
    let first_line = i64::try_from(window.omitted_line_count).ok();
    let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
    let entries = parse_cursor_lines(disk, path, agent_session_id, &lines, window.start_byte);
    let history = jsonl_earlier_history(agent_session_id, &window, UUIDS_NUMBER_LINES);
    ParsedTranscript {
        entries: prepend_truncation_marker(
            entries,
            window.omitted_bytes,
            window.total_bytes,
            Some(&history),
        ),
        source_path: Some(path.to_owned()),
    }
}

/// `readCursorTranscriptPage(agentSessionId, filePath, request)`
#[must_use]
pub fn read_cursor_transcript_page(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    request: &TranscriptPageReadRequest,
) -> TranscriptPageRead {
    let disk = &*machine.disk;
    let history = JsonlHistory {
        disk,
        path,
        now_ms: &|| machine.clock.now_ms(),
        count_lines: UUIDS_NUMBER_LINES,
    };
    let mut parse_lines = |lines: &[JsonlLine<'_>]| {
        let start = lines.first().map_or(0, |line| line.byte);
        parse_cursor_lines(disk, path, agent_session_id, lines, start)
    };
    read_jsonl_history_page(&history, request, &mut parse_lines)
}

/// `cursorDisplayedUserText(text)`: what the user typed, out of all that Cursor sent with it. `None` for a text the
/// user did not write.
#[must_use]
pub fn cursor_displayed_user_text(text: &str) -> Option<String> {
    static CLOCK: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^\s*<timestamp>[\s\S]*?</timestamp>\s*", ""));
    static QUERY: LazyLock<JsRegex> = LazyLock::new(|| whole_tag("user_query"));
    static TASK: LazyLock<JsRegex> = LazyLock::new(|| whole_tag("task"));
    let without_clock = CLOCK.replace(&strip_leading_wrappers(text), "");
    let displayed = match QUERY.group(&without_clock, 1) {
        Some(query) => js::trim(TASK.group(query, 1).unwrap_or(query)),
        None => Some(js::trim(&without_clock)).filter(|plain| !plain.starts_with('<'))?,
    };
    (!displayed.is_empty()).then(|| displayed.to_owned())
}

/// What is in a tag that the text is nothing but.
fn whole_tag(tag: &str) -> JsRegex {
    JsRegex::new(
        &format!(r"^\s*<{tag}>\r?\n?([\s\S]*?)\r?\n?</{tag}>\s*$"),
        "",
    )
}

fn strip_leading_wrappers(text: &str) -> String {
    static WRAPPERS: LazyLock<[JsRegex; 2]> = LazyLock::new(|| {
        ["manually_attached_skills", "cursor_commands"]
            .map(|tag| JsRegex::new(&format!(r"^\s*<{tag}>[\s\S]*?</{tag}>\s*"), ""))
    });
    let mut remaining = text.to_owned();
    while let Some(wrapper) = WRAPPERS.iter().find(|wrapper| wrapper.is_match(&remaining)) {
        remaining = wrapper.replace(&remaining, "");
    }
    remaining
}

/// `parseCursorClock(raw)`, in milliseconds: `Sunday, Nov 1, 2026, 9:05 AM (UTC+1)`. The original answers 0 for
/// `None`.
#[must_use]
pub fn parse_cursor_clock(raw: &str) -> Option<i64> {
    static CURSOR_CLOCK: LazyLock<JsRegex> = LazyLock::new(|| {
        let source = r"^[A-Za-z]+, ([A-Za-z]+) (\d{1,2}), (\d{4}), (\d{1,2}):(\d{2}) (AM|PM) \(UTC([+-])(\d{1,2})(?::(\d{2}))?\)$";
        JsRegex::new(source, "")
    });
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const MINUTE_MS: i64 = 60_000;
    const EPOCH: Date = date(1970, 1, 1);

    let found = CURSOR_CLOCK.captures(js::trim(raw))?;
    let part = |index| found.get(index).map(|part| part.as_str());
    let number = |index| part(index)?.parse::<i16>().ok();
    let month = MONTHS
        .iter()
        .zip(1_i8..)
        .find(|(name, _)| part(1) == Some(name))?
        .1;
    let (day, year) = (i8::try_from(number(2)?).ok()?, number(3)?);
    let (hour, minute, offset_hours) = (number(4)?, number(5)?, number(8)?);
    let offset_minutes = number(9).unwrap_or(0);
    if !(1..=12).contains(&hour) || minute > 59 || offset_hours > 14 || offset_minutes > 59 {
        return None;
    }
    // `Date.UTC` takes a year below 100 for one after 1900.
    let year = if year < 100 { year + 1900 } else { year };
    let days = Date::new(year, month, day)
        .ok()?
        .duration_since(EPOCH)
        .as_hours()
        / 24;
    let hour = hour % 12 + if part(6) == Some("PM") { 12 } else { 0 };
    let offset = i64::from(offset_hours * 60 + offset_minutes);
    let offset = if part(7) == Some("-") {
        -offset
    } else {
        offset
    };
    let minutes = days * 24 * 60 + i64::from(hour * 60 + minute) - offset;
    Some(minutes * MINUTE_MS)
}

/// `cursorUserTimestampMs(text)`: the clock in a message of the user's. The original answers 0 for `None`.
#[must_use]
pub fn cursor_user_timestamp_ms(text: &str) -> Option<i64> {
    static CLOCK: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<timestamp>\s*([\s\S]*?)\s*</timestamp>", ""));
    parse_cursor_clock(CLOCK.group(text, 1)?)
}

/// The clock of a message, when it is one the app can show.
fn shown_clock(stored: &str) -> Option<i64> {
    cursor_user_timestamp_ms(stored).filter(|clock| *clock > 0)
}

/// `cursorTimestampBefore(filePath, beforeByte)`: the last clock of the user's before a place in the file. The
/// original answers 0 for `None`.
#[must_use]
pub fn cursor_timestamp_before(disk: &dyn Disk, path: &str, before_byte: u64) -> Option<i64> {
    if before_byte == 0 {
        return None;
    }
    // One byte more, which tells whether a line starts just where the look back does.
    let start = before_byte.saturating_sub(CLOCK_LOOKBACK_BYTES + 1);
    let length = usize::try_from(before_byte - start).ok()?;
    let bytes = disk.open(path).ok()?.read_at(start, length).ok()?;
    let stored = String::from_utf8_lossy(&bytes);
    let whole = match start {
        0 => &*stored,
        _ => stored.split_once('\n')?.1,
    };
    whole.rsplit('\n').find_map(|line| {
        let line = Some(line).filter(|line| line.contains("\"user\""))?;
        let record = parse_record(line)?;
        let message =
            object(&record, "message").filter(|_| text(&record, "role") == Some("user"))?;
        let stored = text_of(message.get("content")?);
        cursor_displayed_user_text(&stored)?;
        shown_clock(&stored)
    })
}

/// `cursorMinuteMark(ts)`: a time that is known is only known to the minute.
#[must_use]
pub fn cursor_minute_mark(ts: Number) -> Option<TranscriptTimestampPrecision> {
    (ts.get() > 0.0).then_some(TranscriptTimestampPrecision::Minute)
}

fn parse_cursor_lines(
    disk: &dyn Disk,
    path: &str,
    agent_session_id: &str,
    lines: &[JsonlLine<'_>],
    start_byte: u64,
) -> Vec<TranscriptEntry> {
    tracing::trace_span!("transcript:parse-cursor").in_scope(|| {
        // Looked for only when a line needs it.
        let earlier = OnceCell::new();
        let mut last = None;
        let mut entries = Vec::new();
        for line in lines {
            let carried = || {
                let before = || cursor_timestamp_before(disk, path, start_byte);
                last.or_else(|| *earlier.get_or_init(before)).unwrap_or(0)
            };
            let uuid = format!("{agent_session_id}:{}", line.line.unwrap_or(0));
            let Some((mut entry, own_clock)) = parse_cursor_record(uuid, line.text, carried) else {
                continue;
            };
            last = own_clock.or(last);
            stamp_origin(
                std::slice::from_mut(&mut entry),
                agent_session_id,
                line.byte,
            );
            entries.push(entry);
        }
        entries
    })
}

/// The entry of a line, and the clock in it.
fn parse_cursor_record(
    uuid: String,
    line: &str,
    carried_clock: impl Fn() -> i64,
) -> Option<(TranscriptEntry, Option<i64>)> {
    let record = parse_record(line)?;
    let message = object(&record, "message")?;
    match text(&record, "role")? {
        "user" => {
            let stored = text_of(message.get("content")?);
            let text = cursor_displayed_user_text(&stored)?;
            let own_clock = shown_clock(&stored);
            let ts = Number::new(own_clock.unwrap_or_else(carried_clock) as f64);
            let entry = TranscriptEntry::User {
                uuid,
                ts,
                ts_precision: cursor_minute_mark(ts),
                text,
                origin: None,
                interrupt: None,
            };
            Some((entry, own_clock))
        }
        "assistant" => {
            let blocks = cursor_assistant_blocks(message.get("content")?, &uuid);
            if blocks.is_empty() {
                return None;
            }
            let ts = Number::new(carried_clock() as f64);
            let entry = TranscriptEntry::Assistant {
                uuid,
                ts,
                ts_precision: cursor_minute_mark(ts),
                model: None,
                agent_name: None,
                usage: None,
                blocks,
                origin: None,
            };
            Some((entry, None))
        }
        _ => None,
    }
}

/// `cursorAssistantBlocks(content, uuid)`
#[must_use]
pub fn cursor_assistant_blocks(content: &Value, uuid: &str) -> Vec<TranscriptBlock> {
    let Some(content) = content.as_array() else {
        let text = js::trim(content.as_str().unwrap_or_default()).to_owned();
        let said = (!text.is_empty()).then_some(TranscriptBlock::Text { text });
        return said.into_iter().collect();
    };
    let mut tool_index = 0..;
    let blocks = content.iter().filter_map(|block| {
        let block = block.as_object()?;
        match text(block, "type")? {
            "text" => {
                let text = text(block, "text").filter(|text| !js::trim(text).is_empty())?;
                Some(TranscriptBlock::Text {
                    text: text.to_owned(),
                })
            }
            "tool_use" => {
                let name = filled_text(block, "name")?.to_owned();
                let index: u32 = tool_index.next()?;
                let id = filled_text(block, "id").map(str::to_owned);
                let input = block.get("input").filter(|input| !input.is_null());
                Some(TranscriptBlock::ToolUse {
                    id: id.unwrap_or_else(|| format!("{uuid}:tool:{index}")),
                    name,
                    input: input.map_or_else(|| json!({}), as_javascript_holds_it),
                    asks_user: None,
                })
            }
            _ => None,
        }
    });
    blocks.collect()
}

/// `extractText(content)`
fn text_of(content: &Value) -> String {
    let Some(blocks) = content.as_array() else {
        return content.as_str().unwrap_or_default().to_owned();
    };
    let texts = blocks.iter().filter_map(|block| {
        let block = block.as_object()?;
        text(block, "text").filter(|_| text(block, "type") == Some("text"))
    });
    texts.collect::<Vec<_>>().join("\n")
}
