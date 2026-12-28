//! Cuts a transcript into the pieces that are searched (`transcript-chunker.ts`).
//!
//! Lengths are in UTF-16 units. A cut through an emoji leaves half of it on each side, and each half becomes U+FFFD, as
//! it does where the original writes its text into the database.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_retrieval_index::query_text::estimate_tokens;
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_escapes;
use kangentic_shared_types::{Number, TranscriptBlock, TranscriptEntry};
use regex::Regex;
use serde_json::Value;

use crate::sha1_hex;

/// Goes up when the same transcript would give other pieces, so that the stored ones are made again.
pub const CHUNKER_VERSION: u32 = 1;

const TARGET_TOKENS: usize = 400;
const MAX_TOKENS: usize = 480;
const MIN_TOKENS: usize = 60;
const MAX_UNITS: usize = MAX_TOKENS * 4;
const OVERLAP_UNITS: usize = 200;
const TOOL_INPUT_SUMMARY_UNITS: usize = 200;
const TOOL_RESULT_UNITS: usize = 400;

/// One thing that was said, or a part of it.
struct Fragment<'entry> {
    text: String,
    role: &'static str,
    at: Number,
    uuid: &'entry str,
}

/// `text.slice(0, units)`
fn first_units(text: &str, units: usize) -> String {
    // No text has more units than bytes.
    if text.len() <= units {
        return text.to_owned();
    }
    let kept: Vec<u16> = text.encode_utf16().take(units).collect();
    String::from_utf16_lossy(&kept)
}

fn summarize_tool_input(input: &Value) -> String {
    let raw = match input {
        Value::String(text) => text.clone(),
        input => js::stringify(input),
    };
    let mut collapsed = String::with_capacity(raw.len());
    for word in raw.split(js::is_space).filter(|word| !word.is_empty()) {
        if !collapsed.is_empty() {
            collapsed.push(' ');
        }
        collapsed.push_str(word);
    }
    if js::length(&collapsed) > TOOL_INPUT_SUMMARY_UNITS {
        format!(
            "{}\u{2026}",
            first_units(&collapsed, TOOL_INPUT_SUMMARY_UNITS)
        )
    } else {
        collapsed
    }
}

fn render_entry(entry: &TranscriptEntry) -> Vec<Fragment<'_>> {
    let mut fragments = Vec::new();
    let mut push = |label: &str, body: &str, role: &'static str, at: Number, uuid| {
        let clean = strip_ansi_escapes(body);
        let clean = js::trim(&clean);
        if !clean.is_empty() {
            fragments.push(Fragment {
                text: format!("{label}: {clean}"),
                role,
                at,
                uuid,
            });
        }
    };
    match entry {
        TranscriptEntry::User { uuid, ts, text, .. } => push("User", text, "user", *ts, uuid),
        TranscriptEntry::Assistant {
            uuid, ts, blocks, ..
        } => {
            for block in blocks {
                match block {
                    TranscriptBlock::Text { text } => {
                        push("Assistant", text, "assistant", *ts, uuid)
                    }
                    TranscriptBlock::Thinking { text } => {
                        push("Assistant (thinking)", text, "assistant", *ts, uuid);
                    }
                    TranscriptBlock::ToolUse { name, input, .. } => {
                        let summary = summarize_tool_input(input);
                        if summary.is_empty() {
                            push("Tool", name, "assistant", *ts, uuid);
                        } else {
                            push("Tool", &format!("{name} {summary}"), "assistant", *ts, uuid);
                        }
                    }
                    TranscriptBlock::Unknown(_) => {}
                }
            }
        }
        TranscriptEntry::ToolResult {
            uuid,
            ts,
            content,
            is_error,
            ..
        } => {
            let label = if *is_error == Some(true) {
                "Tool error"
            } else {
                "Tool result"
            };
            push(
                label,
                &first_units(content, TOOL_RESULT_UNITS),
                "tool_result",
                *ts,
                uuid,
            );
        }
        TranscriptEntry::System {
            uuid,
            ts,
            subtype,
            text,
            ..
        } => push(&format!("[{subtype}]"), text, "system", *ts, uuid),
        TranscriptEntry::Unknown(_) => {}
    }
    fragments
}

/// `paragraph.split(/(?<=[.!?])\s+/)`
fn sentences(paragraph: &str) -> Vec<&str> {
    let mut sentences = Vec::new();
    let mut start = 0;
    let mut ended = false;
    let mut characters = paragraph.char_indices().peekable();
    while let Some((at, character)) = characters.next() {
        if ended && js::is_space(character) {
            while characters
                .next_if(|(_, next)| js::is_space(*next))
                .is_some()
            {}
            sentences.push(&paragraph[start..at]);
            start = characters.peek().map_or(paragraph.len(), |(next, _)| *next);
        }
        ended = matches!(character, '.' | '!' | '?');
    }
    sentences.push(&paragraph[start..]);
    sentences
}

/// Adds the text whole, or in parts of the most units, each of which starts with the end of the last.
fn add_by_limit(segment: &str, pieces: &mut Vec<String>) {
    let units: Vec<u16> = segment.encode_utf16().collect();
    if units.len() <= MAX_UNITS {
        if !js::trim(segment).is_empty() {
            pieces.push(segment.to_owned());
        }
        return;
    }
    let mut cursor = 0;
    loop {
        let end = units.len().min(cursor + MAX_UNITS);
        pieces.push(String::from_utf16_lossy(&units[cursor..end]));
        if end >= units.len() {
            return;
        }
        cursor = end - OVERLAP_UNITS;
    }
}

/// Cuts between paragraphs, then between sentences, and only then anywhere.
fn split_oversize_text(text: String) -> Vec<String> {
    #[expect(clippy::expect_used, reason = "a constant pattern")]
    static BLANK_LINES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\n{2,}").expect("a valid pattern"));

    if js::length(&text) <= MAX_UNITS {
        return vec![text];
    }
    let mut pieces = Vec::new();
    for paragraph in BLANK_LINES.split(&text) {
        if js::trim(paragraph).is_empty() {
            continue;
        }
        if js::length(paragraph) <= MAX_UNITS {
            pieces.push(paragraph.to_owned());
            continue;
        }
        let mut buffer = String::new();
        for sentence in sentences(paragraph) {
            // Kept from the original: the space between the two is not counted.
            if !buffer.is_empty() && estimate_tokens(&format!("{buffer}{sentence}")) > MAX_TOKENS {
                add_by_limit(&buffer, &mut pieces);
                buffer.clear();
            }
            if !buffer.is_empty() {
                buffer.push(' ');
            }
            buffer.push_str(sentence);
        }
        if !buffer.is_empty() {
            add_by_limit(&buffer, &mut pieces);
        }
    }
    if pieces.is_empty() {
        pieces.push(first_units(&text, MAX_UNITS));
    }
    pieces
}

/// The role most of them have. `mixed` when two have as many.
fn dominant_role(roles: &[&str]) -> String {
    let mut counts: IndexMap<&str, usize> = IndexMap::new();
    for role in roles {
        *counts.entry(role).or_default() += 1;
    }
    let most = counts.values().copied().max().unwrap_or_default();
    let mut leading = counts.iter().filter(|(_, count)| **count == most);
    match (leading.next(), leading.next()) {
        (Some((role, _)), None) => (*role).to_owned(),
        _ => "mixed".to_owned(),
    }
}

/// The piece that is being filled.
struct OpenChunk<'entry> {
    fragments: Vec<Fragment<'entry>>,
    tokens: usize,
}

fn as_count(tokens: usize) -> i64 {
    i64::try_from(tokens).unwrap_or(i64::MAX)
}

fn close(open: &OpenChunk<'_>, seq: usize) -> Option<ChunkInput> {
    let (first, last) = (open.fragments.first()?, open.fragments.last()?);
    let texts: Vec<&str> = open
        .fragments
        .iter()
        .map(|fragment| fragment.text.as_str())
        .collect();
    let roles: Vec<&str> = open
        .fragments
        .iter()
        .map(|fragment| fragment.role)
        .collect();
    let text = texts.join("\n");
    Some(ChunkInput {
        seq: as_count(seq),
        content_hash: sha1_hex([&text]),
        token_estimate: as_count(estimate_tokens(&text)),
        role: dominant_role(&roles),
        ts_start: Some(first.at),
        ts_end: Some(last.at),
        turn_uuid_start: Some(first.uuid.to_owned()),
        turn_uuid_end: Some(last.uuid.to_owned()),
        text,
    })
}

/// The pieces of a transcript, in order.
#[must_use]
pub fn chunk_transcript(entries: &[TranscriptEntry]) -> Vec<ChunkInput> {
    let fragments = entries.iter().flat_map(render_entry).flat_map(|fragment| {
        let texts = if estimate_tokens(&fragment.text) > MAX_TOKENS {
            split_oversize_text(fragment.text)
        } else {
            vec![fragment.text]
        };
        texts
            .into_iter()
            .map(move |text| Fragment { text, ..fragment })
    });

    let mut chunks = Vec::new();
    let mut open = OpenChunk {
        fragments: Vec::new(),
        tokens: 0,
    };
    let flush = |open: &mut OpenChunk<'_>, chunks: &mut Vec<ChunkInput>| {
        chunks.extend(close(open, chunks.len()));
        open.fragments.clear();
        open.tokens = 0;
    };
    for fragment in fragments {
        let tokens = estimate_tokens(&fragment.text);
        if open.tokens + tokens > MAX_TOKENS && open.tokens >= MIN_TOKENS {
            flush(&mut open, &mut chunks);
        }
        open.fragments.push(fragment);
        open.tokens += tokens;
        if open.tokens >= TARGET_TOKENS {
            flush(&mut open, &mut chunks);
        }
    }
    flush(&mut open, &mut chunks);
    join_short_end(&mut chunks);
    chunks
}

/// Joins a last piece that is short to the one before it, when both fit into one.
fn join_short_end(chunks: &mut Vec<ChunkInput>) {
    let [.., previous, last] = chunks.as_mut_slice() else {
        return;
    };
    let joined = previous.token_estimate + last.token_estimate;
    if last.token_estimate >= as_count(MIN_TOKENS) || joined > as_count(MAX_TOKENS) {
        return;
    }
    previous.text.push('\n');
    previous.text.push_str(&last.text);
    previous.content_hash = sha1_hex([&previous.text]);
    previous.token_estimate = as_count(estimate_tokens(&previous.text));
    previous.role = dominant_role(&[&previous.role, &last.role]);
    previous.ts_end = last.ts_end;
    previous.turn_uuid_end = last.turn_uuid_end.take();
    chunks.pop();
}
